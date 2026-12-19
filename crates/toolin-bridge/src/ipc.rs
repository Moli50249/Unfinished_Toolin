use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::Mutex,
    time::timeout,
};
use toolin_core::{ErrorCode, SessionStatus, SessionSummary};

const RPC_LINE_BYTES: u64 = 8 * 1024 * 1024;

struct Rpc {
    _process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Rpc {
    async fn open(exe: &Path, root: &Path) -> Result<Self, ErrorCode> {
        if !exe.is_absolute() || !exe.is_file() {
            return Err(ErrorCode::ExecUnavailable);
        }
        let mut command = Command::new(exe);
        command.args(["app-server", "--stdio"]);
        Self::start(command, root).await
    }

    async fn start(mut command: Command, root: &Path) -> Result<Self, ErrorCode> {
        command
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut process = command.spawn().map_err(|_| ErrorCode::ExecUnavailable)?;
        let input = process.stdin.take().ok_or(ErrorCode::ExecUnavailable)?;
        let output = BufReader::new(process.stdout.take().ok_or(ErrorCode::ExecUnavailable)?);
        let mut rpc = Self {
            _process: process,
            input,
            output,
            id: 0,
        };
        rpc.request("initialize", json!({"clientInfo":{"name":"toolin","title":"Toolin","version":env!("CARGO_PKG_VERSION")}})).await?;
        rpc.write(json!({"method":"initialized","params":{}}))
            .await?;
        Ok(rpc)
    }

    async fn write(&mut self, value: Value) -> Result<(), ErrorCode> {
        let mut bytes = serde_json::to_vec(&value).map_err(|_| ErrorCode::ExecUnavailable)?;
        bytes.push(b'\n');
        self.input
            .write_all(&bytes)
            .await
            .map_err(|_| ErrorCode::ExecUnavailable)
    }

    async fn request(&mut self, method: &'static str, params: Value) -> Result<Value, ErrorCode> {
        self.id += 1;
        self.write(json!({"id":self.id,"method":method,"params":params}))
            .await?;
        let mut line = Vec::new();
        for _ in 0..64 {
            line.clear();
            let len = (&mut self.output)
                .take(RPC_LINE_BYTES)
                .read_until(b'\n', &mut line)
                .await
                .map_err(|_| ErrorCode::ExecUnavailable)?;
            if len == 0 || line.last() != Some(&b'\n') {
                break;
            }
            let Ok(value) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if value.get("method").is_none() && value["id"].as_u64() == Some(self.id) {
                return value
                    .get("result")
                    .cloned()
                    .ok_or(ErrorCode::ExecUnavailable);
            }
        }
        Err(ErrorCode::ExecUnavailable)
    }
}

pub async fn probe(exe: PathBuf) -> Result<(), String> {
    let root = std::env::current_dir().map_err(|_| "Working directory unavailable")?;
    timeout(Duration::from_secs(10), Rpc::open(&exe, &root))
        .await
        .ok()
        .and_then(Result::ok)
        .map(|_| ())
        .ok_or_else(|| "Codex App Server did not complete its initialization handshake".into())
}

pub struct HistoryReader {
    exe: PathBuf,
    root: PathBuf,
    rpc: Mutex<Option<Rpc>>,
    #[cfg(test)]
    pub(crate) fixture: bool,
}

enum Query<'a> {
    List,
    Scope {
        id: &'a str,
    },
    History {
        id: &'a str,
        cursor: Option<&'a str>,
    },
}

impl HistoryReader {
    pub fn new(exe: PathBuf, root: &Path) -> Option<Self> {
        (exe.is_absolute() && exe.is_file() && root.is_absolute()).then(|| Self {
            exe,
            root: root.into(),
            rpc: Mutex::new(None),
            #[cfg(test)]
            fixture: false,
        })
    }

    pub async fn list(&self, workspace_id: &str) -> Result<Value, ErrorCode> {
        self.read(workspace_id, Query::List).await
    }

    pub async fn verify_scope(&self, id: &str) -> Result<(), ErrorCode> {
        if !valid_identifier(id) {
            return Err(ErrorCode::WorkspaceOutOfBounds);
        }
        self.read("", Query::Scope { id }).await.map(|_| ())
    }

    pub async fn history(
        &self,
        workspace_id: &str,
        id: &str,
        cursor: Option<&str>,
    ) -> Result<Value, ErrorCode> {
        if !valid_identifier(id)
            || cursor
                .is_some_and(|v| v.len() > 2048 || !v.is_ascii() || v.chars().any(char::is_control))
        {
            return Err(ErrorCode::WorkspaceOutOfBounds);
        }
        self.read(workspace_id, Query::History { id, cursor }).await
    }

    async fn read(&self, workspace_id: &str, query: Query<'_>) -> Result<Value, ErrorCode> {
        timeout(Duration::from_secs(8), async {
            let mut lock = self.rpc.lock().await;
            // Drop the subprocess on a deadline or corrupt frame; never reuse a partial read.
            let mut rpc = match lock.take() {
                Some(rpc) => rpc,
                None => self.open().await?,
            };
            let result = self.call(&mut rpc, workspace_id, query).await;
            if result.is_ok() || matches!(result, Err(ErrorCode::WorkspaceOutOfBounds)) {
                *lock = Some(rpc);
            }
            result
        })
        .await
        .map_err(|_| ErrorCode::ExecUnavailable)?
    }

    async fn open(&self) -> Result<Rpc, ErrorCode> {
        #[cfg(test)]
        if self.fixture {
            let mut command = Command::new(&self.exe);
            command
                .args([
                    "--exact",
                    "ipc::tests::history_child_fixture",
                    "--nocapture",
                ])
                .env("TOOLIN_HISTORY_FIXTURE", "1");
            return Rpc::start(command, &self.root).await;
        }
        Rpc::open(&self.exe, &self.root).await
    }

    async fn call(
        &self,
        rpc: &mut Rpc,
        workspace_id: &str,
        query: Query<'_>,
    ) -> Result<Value, ErrorCode> {
        let root = self.root.to_str().ok_or(ErrorCode::WorkspaceOutOfBounds)?;
        match query {
            Query::List => {
                let result = rpc.request("thread/list", json!({
                    "cwd": root, "limit": 30, "sortKey": "updated_at", "useStateDbOnly": true,
                    "sourceKinds": ["cli","vscode","appServer","exec"],"modelProviders": []
                })).await?;
                let data = result["data"]
                    .as_array()
                    .ok_or(ErrorCode::ExecUnavailable)?;
                let sessions: Vec<_> = data
                    .iter()
                    .take(30)
                    .filter_map(|thread| summarize(root, workspace_id, thread))
                    .collect();
                Ok(json!({"sessions": sessions}))
            }
            Query::Scope { id } => {
                let data = rpc
                    .request("thread/read", json!({"threadId":id,"includeTurns":false}))
                    .await?;
                if summarize(root, workspace_id, &data["thread"])
                    .is_none_or(|thread| thread.session_id != id)
                {
                    return Err(ErrorCode::WorkspaceOutOfBounds);
                }
                Ok(json!({}))
            }
            Query::History { id, cursor } => {
                let thread = rpc
                    .request("thread/read", json!({"threadId":id,"includeTurns":false}))
                    .await?;
                if summarize(root, workspace_id, &thread["thread"])
                    .is_none_or(|t| t.session_id != id)
                {
                    return Err(ErrorCode::WorkspaceOutOfBounds);
                }
                let mut next = cursor.map(str::to_owned);
                let mut messages = Vec::new();
                for _ in 0..3 {
                    let page = rpc
                        .request(
                            "thread/items/list",
                            json!({"threadId":id,"cursor":next,"limit":36,"sortDirection":"desc"}),
                        )
                        .await?;
                    let rows = page["data"].as_array().ok_or(ErrorCode::ExecUnavailable)?;
                    messages.extend(rows.iter().take(36).filter_map(visible_message));
                    let cursor = page["nextCursor"]
                        .as_str()
                        .filter(|value| !value.is_empty() && value.len() <= 2048)
                        .map(str::to_owned);
                    next = if cursor == next { None } else { cursor };
                    if !messages.is_empty() || next.is_none() {
                        break;
                    }
                }
                fit_message_budget(&mut messages);
                messages.reverse();
                Ok(json!({"session_id":id,"messages":messages,"next_cursor":next}))
            }
        }
    }
}

fn valid_identifier(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn same_scope(root: &str, cwd: &str) -> bool {
    #[cfg(windows)]
    {
        let norm = |s: &str| {
            s.strip_prefix(r"\\?\")
                .unwrap_or(s)
                .trim_end_matches(['\\', '/'])
                .replace('/', "\\")
        };
        let a = norm(root);
        let b = norm(cwd);
        a == b
            || (a.as_bytes().get(1) == Some(&b':')
                && b.as_bytes().get(1) == Some(&b':')
                && a.as_bytes()[0].eq_ignore_ascii_case(&b.as_bytes()[0])
                && a.as_bytes()[1..] == b.as_bytes()[1..])
    }
    #[cfg(not(windows))]
    {
        root.trim_end_matches('/') == cwd.trim_end_matches('/')
    }
}

fn summarize(root: &str, workspace_id: &str, thread: &Value) -> Option<SessionSummary> {
    if !same_scope(root, thread["cwd"].as_str()?) || thread["ephemeral"].as_bool() == Some(true) {
        return None;
    }
    let id = thread["id"].as_str()?.to_owned();
    if !valid_identifier(&id) {
        return None;
    }
    let title = thread["name"]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| thread["preview"].as_str().and_then(|s| s.lines().next()))
        .unwrap_or("");
    let title = bounded_text(title, 240).0;
    let status = &thread["status"];
    let status = match status["type"].as_str() {
        Some("active")
            if status["activeFlags"]
                .as_array()
                .is_some_and(|v| v.iter().any(|f| f == "waitingOnApproval")) =>
        {
            SessionStatus::WaitingConfirm
        }
        Some("active") => SessionStatus::Running,
        Some("systemError") => SessionStatus::Error,
        _ => SessionStatus::Idle,
    };
    Some(SessionSummary {
        session_id: id,
        title,
        workspace_id: workspace_id.into(),
        updated_at: thread["updatedAt"]
            .as_u64()
            .unwrap_or(0)
            .saturating_mul(1000)
            .min(9_007_199_254_740_991),
        status,
        unread: 0,
        cached: false,
    })
}

fn visible_message(row: &Value) -> Option<Value> {
    let item = &row["item"];
    let id = item["id"].as_str()?;
    if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
        return None;
    }
    let (role, text) = match item["type"].as_str()? {
        "agentMessage" => ("codex", item["text"].as_str()?.to_owned()),
        "userMessage" => (
            "user",
            item["content"]
                .as_array()?
                .iter()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .take(32)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => return None,
    };
    let (text, truncated) = bounded_text(&text, 16 * 1024);
    (!text.is_empty()).then(|| json!({"id":id,"role":role,"text":text,"truncated":truncated}))
}

fn fit_message_budget(messages: &mut [Value]) {
    let mut left = 96 * 1024;
    let count = messages.len();
    for (index, message) in messages.iter_mut().enumerate() {
        // Keep each message represented, prioritizing full text for newer replies.
        let max = 16_384.min(left / (count - index).min(4));
        let (text, trimmed) = bounded_text(message["text"].as_str().unwrap_or_default(), max);
        left = left.saturating_sub(text.len());
        if trimmed {
            message["text"] = Value::String(text);
            message["truncated"] = Value::Bool(true);
        }
    }
}

pub(crate) fn bounded_text(value: &str, max: usize) -> (String, bool) {
    let mut text = String::new();
    let mut truncated = false;
    for c in value
        .trim()
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
    {
        if text.len() + c.len_utf8() > max {
            truncated = true;
            break;
        }
        text.push(c);
    }
    (text, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_child_fixture() {
        use std::io::{BufRead, Write};
        if std::env::var("TOOLIN_HISTORY_FIXTURE").as_deref() != Ok("1") {
            return;
        }
        let mut reads = 0;
        let mut stdout = std::io::stdout().lock();
        for line in std::io::stdin().lock().lines() {
            let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
            let params = &request["params"];
            let result = match request["method"].as_str().unwrap() {
                "initialize" => json!({}),
                "initialized" => continue,
                "thread/read" => {
                    let id = params["threadId"].as_str().unwrap();
                    let root = std::env::current_dir().unwrap();
                    let cwd = if id == "fixture" {
                        root
                    } else {
                        root.join("other")
                    };
                    json!({"thread":{"id":id,"cwd":cwd}})
                }
                "thread/items/list" => {
                    assert_eq!(params["threadId"], "fixture");
                    reads += 1;
                    let prompt = json!({"item":{"id":"prompt","type":"userMessage","content":[{"type":"text","text":"hello"}]}});
                    let reply = json!({"item":{"id":"reply","type":"agentMessage","text":"world"}});
                    let rows = if reads == 1 {
                        vec![prompt]
                    } else {
                        vec![reply, prompt]
                    };
                    json!({"data":rows,"nextCursor":null})
                }
                _ => panic!("History should not load or modify a thread"),
            };
            writeln!(stdout, "{}", json!({"id":request["id"],"result":result})).unwrap();
            stdout.flush().unwrap();
        }
    }

    #[test]
    fn rejects_other_workspaces_and_ephemeral_threads() {
        let root = if cfg!(windows) { r"D:\repo" } else { "/repo" };
        let mut row = json!({"id":"t1","cwd":root,"name":"Local work","updatedAt":123,"status":{"type":"active"}});
        assert_eq!(summarize(root, "w", &row).unwrap().updated_at, 123_000);
        row["cwd"] = json!(format!("{root}-other"));
        assert!(summarize(root, "w", &row).is_none());
        row["cwd"] = json!(root);
        row["ephemeral"] = json!(true);
        assert!(summarize(root, "w", &row).is_none());
    }

    #[test]
    fn shows_only_visible_user_and_codex_text() {
        let user = json!({"item":{"id":"m1","type":"userMessage","content":[{"type":"text","text":"visible"},{"type":"image","url":"private"}]}});
        assert_eq!(visible_message(&user).unwrap()["text"], "visible");
        for category in ["reasoning", "commandExecution", "webSearch"] {
            assert!(
                visible_message(&json!({"item":{"id":"m2","type":category,"text":"private"}}))
                    .is_none()
            );
        }
        assert_eq!(
            bounded_text("\u{0000}\u{4e2d}\u{4e2d}", 4),
            ("\u{4e2d}".into(), true)
        );
    }
}
