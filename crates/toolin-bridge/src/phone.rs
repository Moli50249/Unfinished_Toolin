use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::watch,
    time::timeout,
};
use toolin_core::{ApprovalMode, ErrorCode};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::ipc::HistoryReader;
use crate::provider::Provider;

const MAX_JOBS: usize = 32;

#[derive(Deserialize)]
pub struct SendRequest {
    pub workspace_id: String,
    pub request_id: Uuid,
    pub prompt: String,
    #[serde(default)]
    pub session_id: String,
    pub fork_from: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Value>,
    #[serde(default)]
    pub api_key: Option<String>,
    pub mode: ApprovalMode,
}

#[derive(Deserialize)]
pub struct JobRequest {
    pub workspace_id: String,
    pub run_id: Uuid,
}

struct Job {
    owner: String,
    session: Option<String>,
    status: &'static str,
    progress: Option<&'static str>,
    failure: Option<&'static str>,
    messages: Vec<Value>,
    cancel: watch::Sender<bool>,
}

impl Job {
    fn active(&self) -> bool {
        matches!(self.status, "queued" | "running")
    }
    fn snapshot(&self, id: Uuid) -> Value {
        json!({"run_id":id, "session_id":self.session, "status":self.status, "progress":self.progress, "failure":self.failure, "messages":self.messages})
    }
}

#[derive(Default)]
struct Jobs {
    rows: HashMap<Uuid, Job>,
    order: VecDeque<Uuid>,
    owned: HashMap<String, String>,
}

pub struct PhoneRunner {
    exe: PathBuf,
    root: PathBuf,
    jobs: Mutex<Jobs>,
    provider: Provider,
    #[cfg(test)]
    ephemeral_probe: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    fixture_probe: std::sync::atomic::AtomicBool,
}

impl PhoneRunner {
    pub fn new(exe: PathBuf, root: &Path) -> Option<Self> {
        if !exe.is_absolute() || !exe.is_file() || !root.is_absolute() || !phone_workspace(root) {
            return None;
        }
        Some(Self {
            exe,
            root: root.into(),
            jobs: Mutex::new(Jobs::default()),
            provider: Provider::load()?,
            #[cfg(test)]
            ephemeral_probe: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            fixture_probe: std::sync::atomic::AtomicBool::new(false),
        })
    }

    pub fn provider(&self) -> &Provider {
        &self.provider
    }

    #[cfg(test)]
    pub fn use_ephemeral_probe(&self) {
        self.ephemeral_probe
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(test)]
    pub fn use_fixture_probe(&self) {
        self.fixture_probe
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn owns(&self, owner: &str, id: &str) -> bool {
        self.jobs
            .lock()
            .ok()
            .and_then(|book| book.owned.get(id).map(|v| v == owner))
            .unwrap_or(false)
    }

    pub fn status(&self, owner: &str, id: Uuid, cancel: bool) -> Result<Value, ErrorCode> {
        let book = self.jobs.lock().map_err(|_| ErrorCode::BridgeDegraded)?;
        let job = book
            .rows
            .get(&id)
            .filter(|j| j.owner == owner)
            .ok_or(ErrorCode::ExecUnavailable)?;
        if cancel && job.active() {
            let _ = job.cancel.send(true);
        }
        Ok(job.snapshot(id))
    }

    pub fn cancel_all(&self) {
        if let Ok(book) = self.jobs.lock() {
            for job in book.rows.values().filter(|j| j.active()) {
                let _ = job.cancel.send(true);
            }
        }
    }

    pub fn start(
        self: &Arc<Self>,
        owner: String,
        mut request: SendRequest,
    ) -> Result<Value, ErrorCode> {
        let api_key = request.api_key.take().map(Zeroizing::new);
        let id = request.request_id;
        let text = request.prompt.trim().to_owned();
        if id.get_version_num() != 4
            || text.is_empty()
            || text.len() > 8_000
            || text.contains('\0')
            || !request.attachments.is_empty()
            || api_key
                .as_ref()
                .map(|key| key.as_str())
                .is_some_and(|key| !valid_api_key(key))
            || request.mode != ApprovalMode::ConfirmEach
            || !phone_workspace(&self.root)
            || (!request.session_id.is_empty() && request.fork_from.is_some())
        {
            return Err(ErrorCode::ExecUnavailable);
        }
        let session = if request.session_id.is_empty() {
            None
        } else {
            Some(request.session_id)
        };
        let api_key = api_key.unwrap_or_else(|| Zeroizing::new(String::new()));
        if session
            .iter()
            .chain(request.fork_from.iter())
            .any(|v| !valid_thread(v))
        {
            return Err(ErrorCode::WorkspaceOutOfBounds);
        }
        let mut book = self.jobs.lock().map_err(|_| ErrorCode::BridgeDegraded)?;
        if let Some(job) = book.rows.get(&id) {
            return if job.owner == owner {
                Ok(job.snapshot(id))
            } else {
                Err(ErrorCode::ExecUnavailable)
            };
        }
        if book.rows.values().any(Job::active) {
            return Err(ErrorCode::RateLimited);
        }
        while book.order.len() >= MAX_JOBS {
            if let Some(old) = book.order.pop_front() {
                book.rows.remove(&old);
            }
        }
        let (sender, receiver) = watch::channel(false);
        let job = Job {
            owner,
            session: session.clone(),
            status: "queued",
            progress: Some("starting"),
            failure: None,
            messages: vec![],
            cancel: sender,
        };
        let response = job.snapshot(id);
        book.rows.insert(id, job);
        book.order.push_back(id);
        drop(book);
        let runner = self.clone();
        let fork = request.fork_from;
        tokio::spawn(async move {
            runner.run(id, receiver, session, fork, text, api_key).await;
        });
        Ok(response)
    }

    async fn run(
        &self,
        id: Uuid,
        mut cancel: watch::Receiver<bool>,
        session: Option<String>,
        fork: Option<String>,
        text: String,
        api_key: Zeroizing<String>,
    ) {
        let stopped = async {
            if !*cancel.borrow() {
                let _ = cancel.wait_for(|v| *v).await;
            }
        };
        let state = tokio::select! {
            biased;
            () = stopped => "cancelled",
            result = timeout(Duration::from_secs(180), self.read_codex(id, session, fork, text, api_key)) => {
                match result {
                    Ok(Ok(())) => "success",
                    Ok(Err(_)) => { self.update(id, |job| { if job.failure.is_none() { job.failure = Some("cli_failed"); } }); "failed" },
                    Err(_) => { self.update(id, |job| job.failure = Some("timeout")); "failed" }
                }
            }
        };
        self.update(id, |job| {
            job.status = state;
            job.progress = None;
        });
    }

    async fn read_codex(
        &self,
        id: Uuid,
        session: Option<String>,
        fork: Option<String>,
        text: String,
        api_key: Zeroizing<String>,
    ) -> Result<(), ErrorCode> {
        if let Some(target) = fork.as_ref().or(session.as_ref()) {
            let reader = HistoryReader::new(self.exe.clone(), &self.root)
                .ok_or(ErrorCode::ExecUnavailable)?;
            if let Err(e) = reader.verify_scope(target).await {
                self.update(id, |job| job.failure = Some("session_unavailable"));
                return Err(e);
            }
        }
        let mut command = Command::new(&self.exe);
        command.current_dir(&self.root).args([
            "exec",
            "--json",
            "--ignore-user-config",
            "--skip-git-repo-check",
            "-s",
            "read-only",
            "--disable",
            "shell_tool",
            "--disable",
            "code_mode",
            "--disable",
            "code_mode_host",
            "--disable",
            "plugins",
            "--disable",
            "apps",
            "--disable",
            "hooks",
            "--disable",
            "multi_agent",
            "--disable",
            "request_permissions_tool",
            "-c",
            "approval_policy=\"never\"",
            "-c",
            "approvals_reviewer=\"user\"",
            "-c",
            "web_search=\"disabled\"",
        ]);
        self.provider.configure(&mut command, api_key.as_str());
        if session.is_none() {
            command.args(["--thread-source", "cli"]);
        }
        #[cfg(test)]
        if self
            .ephemeral_probe
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            command.arg("--ephemeral");
        }
        if let Some(target) = fork.as_ref() {
            command.args(["fork", target]);
        }
        if let Some(target) = session.as_ref() {
            command.args(["resume", target]);
        }
        command.arg("-");
        #[cfg(test)]
        if self
            .fixture_probe
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            command =
                Command::new(std::env::current_exe().map_err(|_| ErrorCode::ExecUnavailable)?);
            command
                .args([
                    "--exact",
                    "phone::tests::codex_child_fixture",
                    "--nocapture",
                ])
                .env("TOOLIN_CHILD_FIXTURE", "1");
            command.env("CODEX_API_KEY", api_key.as_str());
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut process = command.spawn().map_err(|_| ErrorCode::ExecUnavailable)?;
        drop(command);
        drop(api_key);
        let mut input = process.stdin.take().ok_or(ErrorCode::ExecUnavailable)?;
        input
            .write_all(text.as_bytes())
            .await
            .map_err(|_| ErrorCode::ExecUnavailable)?;
        input
            .shutdown()
            .await
            .map_err(|_| ErrorCode::ExecUnavailable)?;
        drop(input);
        let mut output = BufReader::new(process.stdout.take().ok_or(ErrorCode::ExecUnavailable)?);
        let mut line = Vec::new();
        let mut completed = false;
        loop {
            line.clear();
            let len = (&mut output)
                .take(4 * 1024 * 1024)
                .read_until(b'\n', &mut line)
                .await
                .map_err(|_| ErrorCode::ExecUnavailable)?;
            if len == 0 {
                break;
            }
            if line.last() != Some(&b'\n') {
                return Err(ErrorCode::ExecUnavailable);
            }
            let Ok(event) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            #[cfg(test)]
            if self
                .ephemeral_probe
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                eprintln!(
                    "Codex smoke event: {}",
                    event["type"].as_str().unwrap_or("unknown")
                );
                if event["type"] == "error" {
                    let message = event["message"].as_str().unwrap_or_default();
                    eprintln!(
                        "Codex smoke reconnect: {}",
                        message.contains("Reconnecting")
                    );
                }
            }
            match event["type"].as_str() {
                Some("thread.started") => {
                    let thread = event["thread_id"]
                        .as_str()
                        .filter(|v| valid_thread(v))
                        .ok_or(ErrorCode::ExecUnavailable)?;
                    if session.as_deref().is_some_and(|v| v != thread)
                        || fork.as_deref() == Some(thread)
                    {
                        return Err(ErrorCode::ExecUnavailable);
                    }
                    let mut book = self.jobs.lock().map_err(|_| ErrorCode::BridgeDegraded)?;
                    let owner = {
                        let job = book.rows.get_mut(&id).ok_or(ErrorCode::ExecUnavailable)?;
                        job.session = Some(thread.into());
                        job.owner.clone()
                    };
                    if session.is_none() && book.owned.len() < 128 {
                        book.owned.insert(thread.into(), owner);
                    }
                }
                Some("turn.started") => self.update(id, |job| {
                    job.status = "running";
                    job.progress = Some("thinking");
                }),
                Some("turn.completed") => {
                    completed = true;
                    break;
                }
                Some("error") => {
                    if let Some(kind) = failure_kind(event["message"].as_str().unwrap_or_default())
                    {
                        self.update(id, |job| job.failure = Some(kind));
                    }
                }
                Some("turn.failed") => {
                    if let Some(kind) =
                        failure_kind(event["error"]["message"].as_str().unwrap_or_default())
                    {
                        self.update(id, |job| job.failure = Some(kind));
                    }
                    return Err(ErrorCode::ExecUnavailable);
                }
                Some("item.started" | "item.updated" | "item.completed") => {
                    if let Some(progress) = progress_for_item(&event) {
                        self.update(id, |job| job.progress = Some(progress));
                    }
                    if let Some(item) = agent_message(&event["item"]) {
                        self.update(id, |job| {
                            if let Some(previous) =
                                job.messages.iter_mut().find(|v| v["id"] == item["id"])
                            {
                                *previous = item;
                            } else {
                                if job.messages.len() >= 6 {
                                    job.messages.remove(0);
                                }
                                job.messages.push(item);
                            }
                        });
                    }
                }
                _ => (),
            }
        }
        if !completed {
            return Err(ErrorCode::ExecUnavailable);
        }
        // A terminal event should not leave the phone waiting for CLI teardown.
        drop(output);
        let _ = timeout(Duration::from_secs(2), process.wait()).await;
        Ok(())
    }

    fn update(&self, id: Uuid, action: impl FnOnce(&mut Job)) {
        if let Ok(mut book) = self.jobs.lock() {
            if let Some(job) = book.rows.get_mut(&id) {
                action(job);
            }
        }
    }
}

fn valid_thread(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| id.hyphenated().to_string() == value)
}

fn valid_api_key(value: &str) -> bool {
    value.len() <= 1024 && value.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

fn failure_kind(message: &str) -> Option<&'static str> {
    let lower = message.to_ascii_lowercase();
    if lower.contains("401")
        || lower.contains("invalid_api_key")
        || lower.contains("authentication")
    {
        Some("api_auth")
    } else if lower.contains("429") || lower.contains("quota") || lower.contains("rate limit") {
        Some("api_quota")
    } else if lower.contains("403") || lower.contains("permission") {
        Some("api_access")
    } else if lower.contains("model_not_found") || lower.contains("unsupported model") {
        Some("api_model")
    } else if lower.contains("reconnect")
        || lower.contains("connection")
        || lower.contains("timed out")
        || lower.contains("network")
    {
        Some("network")
    } else {
        None
    }
}

fn progress_for_item(event: &Value) -> Option<&'static str> {
    match event["item"]["type"].as_str()? {
        "agent_message" => Some("replying"),
        "command_execution" if event["type"] == "item.completed" => Some("thinking"),
        "command_execution" => Some("running_command"),
        "file_change" if event["type"] == "item.completed" => Some("thinking"),
        "file_change" => Some("changing_files"),
        "mcp_tool_call" | "web_search" | "tool_call" if event["type"] == "item.completed" => {
            Some("thinking")
        }
        "mcp_tool_call" | "web_search" | "tool_call" => Some("running_tool"),
        _ => None,
    }
}

fn phone_workspace(root: &Path) -> bool {
    root.ancestors()
        .all(|dir| !dir.join(".codex/config.toml").exists() && !dir.join(".mcp.json").exists())
}

fn agent_message(item: &Value) -> Option<Value> {
    if item["type"] != "agent_message" {
        return None;
    }
    let id = item["id"].as_str()?.to_owned();
    if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
        return None;
    }
    let (text, truncated) = crate::ipc::bounded_text(item["text"].as_str()?, 12 * 1024);
    (!text.is_empty()).then(|| json!({"id":id,"role":"codex","text":text,"truncated":truncated}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_serializes_reasoning_or_command_events_into_phone_messages() {
        assert!(agent_message(&json!({"id":"x","type":"reasoning","text":"private"})).is_none());
        assert!(
            agent_message(&json!({"id":"x","type":"command_execution","text":"hidden"})).is_none()
        );
        assert_eq!(
            agent_message(&json!({"id":"x","type":"agent_message","text":"actual"})).unwrap()
                ["text"],
            "actual"
        );
    }

    #[test]
    fn progress_reports_only_a_safe_stage_label() {
        assert_eq!(
            progress_for_item(
                &json!({"type":"item.started","item":{"type":"command_execution","command":"secret"}})
            ),
            Some("running_command")
        );
        assert_eq!(
            progress_for_item(
                &json!({"type":"item.completed","item":{"type":"command_execution","command":"secret"}})
            ),
            Some("thinking")
        );
        assert_eq!(
            progress_for_item(
                &json!({"type":"item.started","item":{"type":"reasoning","text":"private"}})
            ),
            None
        );
    }

    #[test]
    fn a_project_mcp_configuration_disables_the_phone_runner() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(".mcp.json"), b"{}").unwrap();
        assert!(!phone_workspace(root.path()));
    }

    #[test]
    fn api_key_validation_rejects_whitespace_controls_and_oversized_values() {
        assert!(valid_api_key(""));
        assert!(valid_api_key("sk-test-key"));
        assert!(!valid_api_key("sk test-key"));
        assert!(!valid_api_key("sk-test\nkey"));
        assert!(!valid_api_key(&"x".repeat(1025)));
    }

    #[test]
    fn explicit_key_is_only_in_the_child_environment() {
        let fixture = "sk-tool-in-test-fixture";
        let mut command = Command::new("codex");
        Provider::official_fixture().configure(&mut command, fixture);
        let env: HashMap<_, _> = command.as_std().get_envs().collect();
        assert_eq!(
            env[std::ffi::OsStr::new("CODEX_API_KEY")],
            Some(std::ffi::OsStr::new(fixture))
        );
        assert_eq!(env[std::ffi::OsStr::new("OPENAI_API_KEY")], None);
        assert_eq!(env[std::ffi::OsStr::new("CODEX_ACCESS_TOKEN")], None);
        assert!(command
            .as_std()
            .get_args()
            .all(|arg| !arg.to_string_lossy().contains(fixture)));
        let mut next = Command::new("codex");
        Provider::official_fixture().configure(&mut next, "");
        assert!(next.as_std().get_envs().all(|(_, v)| v.is_none()));
    }

    #[test]
    fn codex_child_fixture() {
        if std::env::var_os("TOOLIN_CHILD_FIXTURE").is_none() {
            return;
        }
        use std::io::Read;
        let mut prompt = String::new();
        std::io::stdin().read_to_string(&mut prompt).unwrap();
        if std::env::var("CODEX_API_KEY").as_deref() != Ok("sk-tool-in-test-fixture")
            || prompt != "fixture message"
        {
            println!("{}", json!({"type":"turn.failed"}));
            return;
        }
        println!(
            "{}",
            json!({"type":"thread.started","thread_id":"9ff9e378-ae43-4de2-a6f9-98fbe37c6c01"})
        );
        println!("{}", json!({"type":"turn.started"}));
        println!(
            "{}",
            json!({"type":"item.started","item":{"type":"reasoning","text":"private"}})
        );
        println!(
            "{}",
            json!({"type":"item.completed","item":{"type":"agent_message","id":"answer","text":"fixture reply"}})
        );
        println!("{}", json!({"type":"turn.completed"}));
    }
}
