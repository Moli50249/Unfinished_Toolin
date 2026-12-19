use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::ipc::HistoryReader;
use crate::phone::{JobRequest, PhoneRunner, SendRequest};
use axum::{
    body::Body,
    extract::{
        ws::{Message, WebSocket},
        State, WebSocketUpgrade,
    },
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use axum_server::tls_rustls::RustlsConfig;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::{sync::Semaphore, time::timeout};
use toolin_core::ErrorCode;
use toolin_crypto::{
    nonce, random_bytes, sign, Direction, PairingWindow, ReplayWindow, SessionCredential,
};
use toolin_protocol::{
    negotiate, CapabilityReport, Envelope, Failure, Kind, PairAccept, PairRequest, PairingCode,
    Versions, MAX_FILE_BYTES, MAX_FRAME_BYTES,
};
use toolin_sync::{sha256, Workspace};
use uuid::Uuid;
use zeroize::Zeroizing;

const CONTROL: &str = "/v1/control";
const DOWNLOAD: &str = "/v1/file";
const DOWNLOAD_LIMIT: usize = 32;
const HISTORY_FEATURE: &str = "codex.history";
const HISTORY_STREAM_FEATURE: &str = "codex.history_stream";
const HISTORY_REFRESH: Duration = Duration::from_secs(2);
const STREAM_HEARTBEAT: Duration = Duration::from_secs(10);
const PHONE_FEATURE: &str = "codex.compose";
const API_CHECK_FEATURE: &str = "codex.api_key_check";

pub struct Bridge {
    listener: TcpListener,
    tls: RustlsConfig,
    state: Arc<Shared>,
    cert_pin: String,
    #[cfg(test)]
    cert: Vec<u8>,
}

pub struct BridgeControl {
    state: Arc<Shared>,
    cert_pin: String,
}

struct Shared {
    address: SocketAddr,
    device: Uuid,
    workspace: Arc<Workspace>,
    history: Option<HistoryReader>,
    phone: Option<Arc<PhoneRunner>>,
    memory: Mutex<Memory>,
    connections: Arc<Semaphore>,
    history_streams: Semaphore,
    downloads: Arc<Semaphore>,
    api_checks: Arc<Semaphore>,
}

struct Memory {
    pairing: PairingWindow,
    session: Option<(SessionCredential, ReplayWindow)>,
    tickets: HashMap<String, Ticket>,
}

struct Ticket {
    path: String,
    hash: String,
    expires: Instant,
}

impl Bridge {
    pub async fn prepare(
        ip: Ipv4Addr,
        port: u16,
        root: &Path,
        codex: Option<PathBuf>,
    ) -> Result<Self, String> {
        if (!ip.is_loopback() && !allowed_lan(ip) && !tailscale(ip)) || port == 0 {
            return Err("Bind to one explicit loopback, LAN or Tailscale IPv4 address.".into());
        }
        let workspace =
            Arc::new(Workspace::open(Uuid::new_v4().to_string(), root).map_err(|e| e.to_string())?);
        let listener = listener(ip, port).map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        let identity = rcgen::generate_simple_self_signed(vec![ip.to_string()])
            .map_err(|_| "TLS identity generation failed")?;
        let cert = identity.cert.der().to_vec();
        let cert_pin = sha256(&cert);
        let tls = RustlsConfig::from_der(vec![cert.clone()], identity.signing_key.serialize_der())
            .await
            .map_err(|_| "TLS configuration failed")?;
        let pairing = PairingWindow::issue(now_ms().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let state = Arc::new(Shared {
            address,
            workspace,
            history: codex
                .as_ref()
                .and_then(|exe| HistoryReader::new(exe.clone(), root)),
            phone: codex
                .and_then(|exe| PhoneRunner::new(exe, root))
                .map(Arc::new),
            device: Uuid::new_v4(),
            memory: Mutex::new(Memory {
                pairing,
                session: None,
                tickets: HashMap::new(),
            }),
            connections: Arc::new(Semaphore::new(8)),
            history_streams: Semaphore::new(1),
            downloads: Arc::new(Semaphore::new(4)),
            api_checks: Arc::new(Semaphore::new(1)),
        });
        Ok(Self {
            listener,
            tls,
            state,
            cert_pin,
            #[cfg(test)]
            cert,
        })
    }

    pub fn control(&self) -> BridgeControl {
        BridgeControl {
            state: self.state.clone(),
            cert_pin: self.cert_pin.clone(),
        }
    }

    pub fn code(&self) -> Option<PairingCode> {
        self.control().make_code(false)
    }

    pub async fn run(self, handle: axum_server::Handle<SocketAddr>) -> Result<(), String> {
        let router = Router::new()
            .route(CONTROL, get(upgrade))
            .route(DOWNLOAD, get(download))
            .with_state(self.state);
        axum_server::from_tcp_rustls(self.listener, self.tls)
            .map_err(|_| "TLS listener setup failed")?
            .handle(handle)
            .serve(router.into_make_service())
            .await
            .map_err(|_| "Bridge listener stopped unexpectedly".into())
    }
}

impl BridgeControl {
    pub fn address(&self) -> String {
        self.state.address.to_string()
    }

    pub fn issue(&self) -> Option<PairingCode> {
        self.make_code(true)
    }

    fn make_code(&self, renew: bool) -> Option<PairingCode> {
        let mut memory = self.state.memory.lock().ok()?;
        if renew {
            memory.pairing = PairingWindow::issue(now_ms().ok()?).ok()?;
        }
        let (token, secret) = memory.pairing.credentials()?;
        let mut name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into());
        name.retain(|c| !c.is_control());
        let address = self.state.address;
        let std::net::IpAddr::V4(ip) = address.ip() else {
            return None;
        };
        Some(PairingCode {
            device_id: self.state.device,
            device_name: name.chars().take(60).collect(),
            lan_addr: allowed_lan(ip).then(|| address.to_string()),
            tailscale_addr: tailscale(ip).then(|| address.to_string()),
            port: address.port(),
            pairing_token: token,
            secret_b32: secret,
            expires_at: memory.pairing.expires_at(),
            tls_cert_sha256: Some(self.cert_pin.clone()),
        })
    }
}

fn listener(ip: Ipv4Addr, port: u16) -> std::io::Result<TcpListener> {
    let mut last = None;
    for candidate in port..=port.saturating_add(15) {
        match TcpListener::bind((ip, candidate)) {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => last = Some(e),
            result => return result,
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("No port available")))
}

fn allowed_lan(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}
fn tailscale(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

async fn upgrade(
    State(state): State<Arc<Shared>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = state.connections.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            serve_socket(state, socket).await;
        })
}

async fn serve_socket(state: Arc<Shared>, mut socket: WebSocket) {
    while let Ok(Some(Ok(message))) = timeout(Duration::from_secs(45), socket.recv()).await {
        match message {
            Message::Text(text) => {
                let reply = match Envelope::decode(&text) {
                    Ok(request) if request.kind == Kind::SessionSubscribe => {
                        stream_history(&state, &mut socket, request).await;
                        return;
                    }
                    Ok(request) => handle(&state, request).await,
                    Err(toolin_protocol::WireError::Version) => make_reply(
                        &state,
                        Uuid::new_v4(),
                        Kind::Error,
                        failure(ErrorCode::VersionUnsupported),
                        None,
                    ),
                    Err(_) => None,
                };
                if !send_envelope(&mut socket, reply).await {
                    break;
                }
            }
            Message::Ping(_) | Message::Pong(_) => (),
            _ => break,
        }
    }
}

async fn send_envelope(socket: &mut WebSocket, reply: Option<Envelope>) -> bool {
    let Some(text) = reply.and_then(|e| e.encode().ok()) else {
        return false;
    };
    matches!(
        timeout(
            Duration::from_secs(5),
            socket.send(Message::Text(text.into()))
        )
        .await,
        Ok(Ok(()))
    )
}

fn authenticate(state: &Shared, frame: &Envelope) -> Result<String, ErrorCode> {
    let mut memory = state.memory.lock().map_err(|_| ErrorCode::BridgeDegraded)?;
    let (credential, replay) = memory.session.as_mut().ok_or(ErrorCode::AuthInvalidToken)?;
    replay.verify(credential, state.device, frame, now_ms()?, Instant::now())?;
    Ok(sha256(credential.token().as_bytes()))
}

async fn stream_history(state: &Shared, socket: &mut WebSocket, frame: Envelope) {
    let id = frame.id;
    let owner = match authenticate(state, &frame) {
        Ok(owner) => owner,
        Err(error) => {
            send_envelope(
                socket,
                make_reply(state, id, Kind::Error, failure(error), None),
            )
            .await;
            return;
        }
    };
    if let Err(error) = push_history(state, socket, id, &owner, frame.payload).await {
        let reply = make_reply(state, id, Kind::Error, failure(error), Some(&owner));
        send_envelope(socket, reply).await;
    }
}

async fn push_history(
    state: &Shared,
    socket: &mut WebSocket,
    id: Uuid,
    owner: &str,
    payload: Value,
) -> Result<(), ErrorCode> {
    let req: HistoryRequest =
        serde_json::from_value(payload).map_err(|_| ErrorCode::WorkspaceOutOfBounds)?;
    if req.workspace_id != state.workspace.id() || req.cursor.is_some() {
        return Err(ErrorCode::WorkspaceOutOfBounds);
    }
    let history = state.history.as_ref().ok_or(ErrorCode::ExecUnavailable)?;
    let _permit = state
        .history_streams
        .try_acquire()
        .map_err(|_| ErrorCode::RateLimited)?;
    let mut previous = None;
    let mut last_sent = Instant::now();
    let mut next_read = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(next_read) => {
                if !owns_session(state, owner) { return Ok(()); }
                let page = history.history(&req.workspace_id, &req.session_id, None).await?;
                let update = if previous.as_ref() != Some(&page) {
                    let reply = make_reply(state, id, Kind::SessionHistoryRes, page.clone(), Some(owner));
                    previous = Some(page);
                    Some(reply)
                } else if last_sent.elapsed() >= STREAM_HEARTBEAT {
                    Some(make_reply(state, id, Kind::Heartbeat, json!({}), Some(owner)))
                } else {
                    None
                };
                if let Some(reply) = update {
                    if !send_envelope(socket, reply).await { return Ok(()); }
                    last_sent = Instant::now();
                }
                next_read = tokio::time::Instant::now() + HISTORY_REFRESH;
            }
            incoming = socket.recv() => {
                if !matches!(incoming, Some(Ok(Message::Ping(_) | Message::Pong(_)))) {
                    return Ok(());
                }
            }
        }
    }
}

fn owns_session(state: &Shared, owner: &str) -> bool {
    state.memory.lock().is_ok_and(|memory| {
        memory
            .session
            .as_ref()
            .is_some_and(|(credential, _)| sha256(credential.token().as_bytes()) == owner)
    })
}

async fn handle(state: &Shared, frame: Envelope) -> Option<Envelope> {
    let id = frame.id;
    if frame.kind == Kind::PairRequest {
        return Some(match pair(state, frame) {
            Ok(reply) => reply,
            Err(error) => make_reply(state, id, Kind::PairReject, failure(error), None)?,
        });
    }
    let owner = match authenticate(state, &frame) {
        Ok(owner) => owner,
        Err(error) => return make_reply(state, id, Kind::Error, failure(error), None),
    };
    let (kind, payload) = match dispatch(state, &owner, frame.kind, frame.payload).await {
        Ok(value) => value,
        Err(error) => (Kind::Error, failure(error)),
    };
    make_reply(state, id, kind, payload, Some(&owner))
}

fn pair(state: &Shared, frame: Envelope) -> Result<Envelope, ErrorCode> {
    let now = now_ms()?;
    if frame.device_id != state.device
        || frame.session_token.is_some()
        || now.abs_diff(frame.ts) > 60_000
    {
        return Err(ErrorCode::AuthInvalidToken);
    }
    let request: PairRequest =
        serde_json::from_value(frame.payload).map_err(|_| ErrorCode::AuthTotpFailed)?;
    negotiate(request.versions, Versions::default())?;
    if !request.client_pub_info.is_object() {
        return Err(ErrorCode::AuthTotpFailed);
    }
    let mut memory = state.memory.lock().map_err(|_| ErrorCode::BridgeDegraded)?;
    let credential = memory
        .pairing
        .exchange(&request.pairing_token, &request.totp_code, now)?;
    let accept = PairAccept {
        session_token: credential.token().into(),
        device_id: state.device,
        versions: Versions::default(),
        capabilities: capabilities(state),
    };
    let payload = serde_json::to_value(accept).map_err(|_| ErrorCode::BridgeDegraded)?;
    let mut reply = Envelope::new(Kind::PairAccept, now, state.device, nonce()?, payload);
    reply.id = frame.id;
    sign(credential.signer(), Direction::Server, &mut reply)?;
    if let Some(phone) = &state.phone {
        phone.cancel_all();
    }
    memory.tickets.clear();
    memory.session = Some((credential, ReplayWindow::default()));
    Ok(reply)
}

fn capabilities(state: &Shared) -> CapabilityReport {
    let std::net::IpAddr::V4(ip) = state.address.ip() else {
        unreachable!("IPv4 listener")
    };
    let mut features = vec!["workspace.readonly".into(), "file.download".into()];
    if state.history.is_some() {
        features.push(HISTORY_FEATURE.into());
        features.push(HISTORY_STREAM_FEATURE.into());
    }
    if state.phone.is_some() {
        features.push(PHONE_FEATURE.into());
        features.push(API_CHECK_FEATURE.into());
    }
    CapabilityReport {
        versions: Versions::default(),
        workspace_readonly: true,
        write_requires_authorization: true,
        max_file_size: MAX_FILE_BYTES,
        confirm_mode_supported: false,
        tailscale_available: tailscale(ip),
        lan_available: allowed_lan(ip),
        features,
    }
}

fn make_reply(
    state: &Shared,
    id: Uuid,
    kind: Kind,
    payload: Value,
    owner: Option<&str>,
) -> Option<Envelope> {
    let mut reply = Envelope::new(kind, now_ms().ok()?, state.device, nonce().ok()?, payload);
    reply.id = id;
    if let Some(owner) = owner {
        let memory = state.memory.lock().ok()?;
        let (credential, _) = memory.session.as_ref()?;
        if sha256(credential.token().as_bytes()) != owner {
            return None;
        }
        sign(credential.signer(), Direction::Server, &mut reply).ok()?;
    }
    Some(reply)
}

fn now_ms() -> Result<u64, ErrorCode> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|v| u64::try_from(v.as_millis()).ok())
        .ok_or(ErrorCode::BridgeDegraded)
}

fn failure(code: ErrorCode) -> Value {
    json!(Failure::from(code))
}

#[derive(Deserialize)]
struct FileRequest {
    workspace_id: String,
    path: String,
}

#[derive(Deserialize)]
struct ListRequest {
    workspace_id: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct HistoryRequest {
    workspace_id: String,
    session_id: String,
    cursor: Option<String>,
}

async fn dispatch(
    state: &Shared,
    owner: &str,
    kind: Kind,
    payload: Value,
) -> Result<(Kind, Value), ErrorCode> {
    match kind {
        Kind::Heartbeat => Ok((kind, json!({}))),
        Kind::AuthVerify if payload["purpose"] == "api_key_check" => {
            if payload["workspace_id"].as_str() != Some(state.workspace.id())
                || state.phone.is_none()
            {
                return Err(ErrorCode::ExecUnavailable);
            }
            let _permit = state
                .api_checks
                .try_acquire()
                .map_err(|_| ErrorCode::RateLimited)?;
            let Value::Object(mut fields) = payload else {
                return Err(ErrorCode::ExecUnavailable);
            };
            let Some(Value::String(key)) = fields.remove("api_key") else {
                return Err(ErrorCode::ExecUnavailable);
            };
            let phone = state.phone.as_ref().ok_or(ErrorCode::ExecUnavailable)?;
            Ok((
                Kind::AuthVerify,
                crate::api_check::check(Zeroizing::new(key), phone.provider()).await,
            ))
        }
        Kind::CapabilityReport => Ok((kind, json!(capabilities(state)))),
        Kind::DeviceStatus => Ok((
            kind,
            json!({"status":"online", "workspace_id":state.workspace.id(), "features":capabilities(state).features, "api_provider":state.phone.as_ref().map(|phone| phone.provider().host())}),
        )),
        Kind::SessionListReq => {
            if payload["workspace_id"].as_str() != Some(state.workspace.id()) {
                return Err(ErrorCode::WorkspaceOutOfBounds);
            }
            let history = state.history.as_ref().ok_or(ErrorCode::ExecUnavailable)?;
            let mut data = history.list(state.workspace.id()).await?;
            if let (Some(phone), Some(sessions)) = (&state.phone, data["sessions"].as_array_mut()) {
                for row in sessions {
                    let owned = row["session_id"]
                        .as_str()
                        .is_some_and(|id| phone.owns(owner, id));
                    row["phone_owned"] = json!(owned);
                }
            }
            Ok((Kind::SessionListRes, data))
        }
        Kind::SessionHistoryReq => {
            let req: HistoryRequest =
                serde_json::from_value(payload).map_err(|_| ErrorCode::WorkspaceOutOfBounds)?;
            if req.workspace_id != state.workspace.id() {
                return Err(ErrorCode::WorkspaceOutOfBounds);
            }
            let history = state.history.as_ref().ok_or(ErrorCode::ExecUnavailable)?;
            let data = history
                .history(state.workspace.id(), &req.session_id, req.cursor.as_deref())
                .await?;
            Ok((Kind::SessionHistoryRes, data))
        }
        Kind::ExecRequest => {
            let req: SendRequest =
                serde_json::from_value(payload).map_err(|_| ErrorCode::ExecUnavailable)?;
            if req.workspace_id != state.workspace.id() {
                return Err(ErrorCode::WorkspaceOutOfBounds);
            }
            let phone = state.phone.as_ref().ok_or(ErrorCode::ExecUnavailable)?;
            // Serialize enrollment with pairing rotation before scheduling work.
            let memory = state.memory.lock().map_err(|_| ErrorCode::BridgeDegraded)?;
            let (credential, _) = memory.session.as_ref().ok_or(ErrorCode::AuthInvalidToken)?;
            if sha256(credential.token().as_bytes()) != owner {
                return Err(ErrorCode::AuthInvalidToken);
            }
            Ok((Kind::ExecAccepted, phone.start(owner.into(), req)?))
        }
        Kind::ExecStatus | Kind::ExecCancel => {
            let req: JobRequest =
                serde_json::from_value(payload).map_err(|_| ErrorCode::ExecUnavailable)?;
            if req.workspace_id != state.workspace.id() {
                return Err(ErrorCode::WorkspaceOutOfBounds);
            }
            let phone = state.phone.as_ref().ok_or(ErrorCode::ExecUnavailable)?;
            Ok((
                Kind::ExecStatus,
                phone.status(owner, req.run_id, kind == Kind::ExecCancel)?,
            ))
        }
        Kind::ConfirmResponse => Err(ErrorCode::ConfirmExpired),
        Kind::FileWriteAuthorize
        | Kind::FileUploadInit
        | Kind::FileUploadChunk
        | Kind::FileUploadComplete => Err(ErrorCode::WriteNotAuthorized),
        Kind::FileListReq => {
            let req: ListRequest =
                serde_json::from_value(payload).map_err(|_| ErrorCode::WorkspaceOutOfBounds)?;
            if req.workspace_id != state.workspace.id() {
                return Err(ErrorCode::WorkspaceOutOfBounds);
            }
            let ws = state.workspace.clone();
            let page = tokio::task::spawn_blocking(move || {
                ws.list(&req.path, req.offset, req.limit.unwrap_or(50))
            })
            .await
            .map_err(|_| ErrorCode::BridgeDegraded)??;
            Ok((Kind::FileListRes, json!(page)))
        }
        Kind::FileMetaReq | Kind::FileDownloadInit => {
            let req: FileRequest =
                serde_json::from_value(payload).map_err(|_| ErrorCode::WorkspaceOutOfBounds)?;
            if req.workspace_id != state.workspace.id() {
                return Err(ErrorCode::WorkspaceOutOfBounds);
            }
            let ws = state.workspace.clone();
            let meta = tokio::task::spawn_blocking(move || ws.metadata(&req.path))
                .await
                .map_err(|_| ErrorCode::BridgeDegraded)??;
            if kind == Kind::FileMetaReq {
                return Ok((Kind::FileMetaRes, json!(meta)));
            }
            let hash = meta.sha256.ok_or(ErrorCode::FileTooLarge)?;
            let ticket = URL_SAFE_NO_PAD.encode(random_bytes::<32>()?);
            let mut memory = state.memory.lock().map_err(|_| ErrorCode::BridgeDegraded)?;
            memory
                .tickets
                .retain(|_, ticket| ticket.expires > Instant::now());
            if memory.tickets.len() >= DOWNLOAD_LIMIT {
                return Err(ErrorCode::RateLimited);
            }
            memory.tickets.insert(
                ticket.clone(),
                Ticket {
                    path: meta.path,
                    hash: hash.clone(),
                    expires: Instant::now() + Duration::from_secs(30),
                },
            );
            Ok((
                Kind::FileDownloadInit,
                json!({"download_id":Uuid::new_v4(),"url":DOWNLOAD,"download_token":ticket,"sha256":hash,"size":meta.size}),
            ))
        }
        _ => Err(ErrorCode::BridgeDegraded),
    }
}

async fn download(State(state): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(_permit) = state.downloads.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let Some(token) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let ticket = state
        .memory
        .lock()
        .ok()
        .and_then(|mut memory| memory.tickets.remove(token));
    let Some(ticket) = ticket.filter(|ticket| ticket.expires > Instant::now()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(result) =
        tokio::task::spawn_blocking(move || state.workspace.read(&ticket.path, &ticket.hash)).await
    else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let bytes = match result {
        Ok(bytes) => bytes,
        Err(ErrorCode::FileConflict) => return StatusCode::CONFLICT.into_response(),
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let size = bytes.len();
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store");
    let body = if let Some(range) = headers.get(header::RANGE) {
        let Some((start, end)) = range
            .to_str()
            .ok()
            .and_then(|range| byte_range(range, size))
        else {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{size}"))],
            )
                .into_response();
        };
        response = response
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
        bytes[start..=end].to_vec()
    } else {
        bytes
    };
    response
        .header(header::CONTENT_LENGTH, body.len())
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn byte_range(range: &str, size: usize) -> Option<(usize, usize)> {
    let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    let last = size.checked_sub(1)?;
    if start.is_empty() {
        let suffix = end.parse::<usize>().ok()?.min(size);
        return (suffix > 0).then_some((size - suffix, last));
    }
    let start = start.parse::<usize>().ok()?;
    let end = if end.is_empty() {
        last
    } else {
        end.parse::<usize>().ok()?.min(last)
    };
    (start <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::{
        connect_async_tls_with_config, tungstenite::Message as WsMessage, Connector,
    };
    use toolin_crypto::{derive_key_from_base32, totp, verify_signature};

    #[tokio::test]
    #[ignore = "requires local Codex authentication and makes a single ephemeral text request"]
    async fn paired_phone_send_returns_a_real_codex_reply() {
        let exe =
            PathBuf::from(std::env::var_os("TOOLIN_TEST_CODEX").expect("set TOOLIN_TEST_CODEX"));
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .canonicalize()
            .unwrap();
        let temp = tempfile::tempdir_in(target).unwrap();
        let bridge = Bridge::prepare(Ipv4Addr::LOCALHOST, 24945, temp.path(), Some(exe))
            .await
            .unwrap();
        bridge.state.phone.as_ref().unwrap().use_ephemeral_probe();
        let code = bridge.code().unwrap();
        let now = now_ms().unwrap();
        let pair = Envelope::new(
            Kind::PairRequest,
            now,
            code.device_id,
            nonce().unwrap(),
            json!({
                "pairing_token":code.pairing_token,"totp_code":totp(&code.secret_b32, now).unwrap(),
                "client_pub_info":{},"protocol_version":1,"min_supported":1
            }),
        );
        let accepted = handle(&bridge.state, pair).await.unwrap();
        assert_eq!(accepted.kind, Kind::PairAccept);
        let token = accepted.payload["session_token"].as_str().unwrap();
        let key = derive_key_from_base32(&code.secret_b32, token).unwrap();
        let frame = |kind, payload| {
            let mut msg = Envelope::new(
                kind,
                now_ms().unwrap(),
                code.device_id,
                nonce().unwrap(),
                payload,
            );
            msg.session_token = Some(token.into());
            sign(&key, Direction::Client, &mut msg).unwrap();
            msg
        };
        let run = Uuid::new_v4();
        let workspace_id = bridge.state.workspace.id();
        let input = json!({"workspace_id":workspace_id,"request_id":run,"mode":"confirm_each","prompt":"Reply exactly TOOLIN_MOBILE_E2E_OK. Do not use tools."});
        for _ in 0..2 {
            let reply = handle(&bridge.state, frame(Kind::ExecRequest, input.clone()))
                .await
                .unwrap();
            assert_eq!(reply.kind, Kind::ExecAccepted);
            assert_eq!(reply.payload["run_id"], run.to_string());
            verify_signature(&key, Direction::Server, &reply).unwrap();
        }
        timeout(Duration::from_secs(95), async {
            let mut observed = String::new();
            loop {
                let reply = handle(
                    &bridge.state,
                    frame(
                        Kind::ExecStatus,
                        json!({"workspace_id":workspace_id,"run_id":run}),
                    ),
                )
                .await
                .unwrap();
                verify_signature(&key, Direction::Server, &reply).unwrap();
                assert_eq!(reply.kind, Kind::ExecStatus);
                let status = reply.payload["status"].as_str().unwrap();
                if status != observed {
                    eprintln!("Phone smoke state: {status}");
                    observed = status.to_owned();
                }
                match status {
                    "queued" | "running" => tokio::time::sleep(Duration::from_millis(300)).await,
                    "success" => {
                        assert!(reply.payload["messages"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|v| v["text"] == "TOOLIN_MOBILE_E2E_OK"));
                        break;
                    }
                    state => panic!("phone request ended with {state}"),
                }
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn paired_phone_fixture_receives_reply_without_echoing_key() {
        let exe = std::env::current_exe().unwrap();
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .canonicalize()
            .unwrap();
        let temp = tempfile::tempdir_in(target).unwrap();
        let bridge = Bridge::prepare(Ipv4Addr::LOCALHOST, 24946, temp.path(), Some(exe))
            .await
            .unwrap();
        bridge.state.phone.as_ref().unwrap().use_fixture_probe();
        let code = bridge.code().unwrap();
        let now = now_ms().unwrap();
        let pair = Envelope::new(
            Kind::PairRequest,
            now,
            code.device_id,
            nonce().unwrap(),
            json!({
                "pairing_token":code.pairing_token,"totp_code":totp(&code.secret_b32, now).unwrap(),
                "client_pub_info":{},"protocol_version":1,"min_supported":1
            }),
        );
        let accepted = handle(&bridge.state, pair).await.unwrap();
        assert_eq!(accepted.kind, Kind::PairAccept);
        let token = accepted.payload["session_token"].as_str().unwrap();
        let key = derive_key_from_base32(&code.secret_b32, token).unwrap();
        let frame = |kind, payload| {
            let mut msg = Envelope::new(
                kind,
                now_ms().unwrap(),
                code.device_id,
                nonce().unwrap(),
                payload,
            );
            msg.session_token = Some(token.into());
            sign(&key, Direction::Client, &mut msg).unwrap();
            msg
        };
        let run = Uuid::new_v4();
        let workspace_id = bridge.state.workspace.id();
        let api_key = "sk-tool-in-test-fixture";
        let input = json!({"workspace_id":workspace_id,"request_id":run,"mode":"confirm_each","prompt":"fixture message","api_key":api_key});
        for _ in 0..2 {
            let reply = handle(&bridge.state, frame(Kind::ExecRequest, input.clone()))
                .await
                .unwrap();
            assert_eq!(reply.kind, Kind::ExecAccepted);
            verify_signature(&key, Direction::Server, &reply).unwrap();
            assert!(!reply.encode().unwrap().contains(api_key));
        }
        timeout(Duration::from_secs(10), async {
            loop {
                let reply = handle(
                    &bridge.state,
                    frame(
                        Kind::ExecStatus,
                        json!({"workspace_id":workspace_id,"run_id":run}),
                    ),
                )
                .await
                .unwrap();
                verify_signature(&key, Direction::Server, &reply).unwrap();
                assert!(!reply.encode().unwrap().contains(api_key));
                match reply.payload["status"].as_str().unwrap() {
                    "queued" | "running" => tokio::time::sleep(Duration::from_millis(30)).await,
                    "success" => {
                        assert_eq!(
                            reply.payload["session_id"],
                            "9ff9e378-ae43-4de2-a6f9-98fbe37c6c01"
                        );
                        assert_eq!(reply.payload["messages"][0]["text"], "fixture reply");
                        assert_eq!(reply.payload["messages"].as_array().unwrap().len(), 1);
                        break;
                    }
                    _ => panic!("fixture run did not succeed"),
                }
            }
        })
        .await
        .unwrap();
    }

    #[test]
    fn file_range_stays_in_bounds() {
        assert_eq!(byte_range("bytes=0-9", 5), Some((0, 4)));
        assert_eq!(byte_range("bytes=-2", 5), Some((3, 4)));
        assert_eq!(byte_range("bytes=5-", 5), None);
        assert_eq!(byte_range("bytes=0-1,2-3", 5), None);
        assert_eq!(byte_range("bytes=0-", 0), None);
    }

    #[tokio::test]
    async fn paired_history_stream_pushes_changes_and_replays_latest_on_reconnect() {
        let root = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        let mut bridge = Bridge::prepare(Ipv4Addr::LOCALHOST, 23945, root.path(), Some(exe))
            .await
            .unwrap();
        let state = Arc::get_mut(&mut bridge.state).unwrap();
        state.history.as_mut().unwrap().fixture = true;
        let workspace_id = state.workspace.id().to_owned();
        let code = bridge.code().unwrap();
        let pair = |code: &PairingCode| {
            let now = now_ms().unwrap();
            Envelope::new(
                Kind::PairRequest,
                now,
                code.device_id,
                nonce().unwrap(),
                json!(PairRequest {
                    pairing_token: code.pairing_token.clone(),
                    totp_code: totp(&code.secret_b32, now).unwrap(),
                    client_pub_info: json!({}),
                    versions: Versions::default(),
                }),
            )
        };
        let accepted = handle(&bridge.state, pair(&code)).await.unwrap();
        let token = accepted.payload["session_token"].as_str().unwrap();
        let key = derive_key_from_base32(&code.secret_b32, token).unwrap();
        let address = bridge.state.address;
        let control = bridge.control();
        let tls = test_tls(&bridge);
        let server = axum_server::Handle::new();
        let task = tokio::spawn(bridge.run(server.clone()));
        timeout(Duration::from_secs(5), server.listening())
            .await
            .unwrap()
            .unwrap();
        let connect = || {
            connect_async_tls_with_config(
                format!("wss://{address}{CONTROL}"),
                None,
                false,
                Some(Connector::Rustls(tls.clone())),
            )
        };
        let subscribe = |session: &str, signed: bool| {
            let mut frame = Envelope::new(
                Kind::SessionSubscribe,
                now_ms().unwrap(),
                code.device_id,
                nonce().unwrap(),
                json!({"workspace_id":workspace_id,"session_id":session}),
            );
            if signed {
                frame.session_token = Some(token.into());
                sign(&key, Direction::Client, &mut frame).unwrap();
            }
            (frame.id, WsMessage::Text(frame.encode().unwrap().into()))
        };
        for (session, signed, expected) in [
            ("fixture", false, "AUTH_INVALID_TOKEN"),
            ("other", true, "WORKSPACE_OUT_OF_BOUNDS"),
        ] {
            let (mut conn, _) = connect().await.unwrap();
            let (id, msg) = subscribe(session, signed);
            conn.send(msg).await.unwrap();
            let raw = conn.next().await.unwrap().unwrap();
            let reply = Envelope::decode(raw.to_text().unwrap()).unwrap();
            assert_eq!(reply.id, id);
            assert_eq!(reply.kind, Kind::Error);
            assert_eq!(reply.payload["code"], expected);
        }
        let (mut conn, _) = connect().await.unwrap();
        let (id, msg) = subscribe("fixture", true);
        conn.send(msg).await.unwrap();
        for expected in [1, 2] {
            let raw = timeout(Duration::from_secs(5), conn.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let reply = Envelope::decode(raw.to_text().unwrap()).unwrap();
            verify_signature(&key, Direction::Server, &reply).unwrap();
            assert_eq!(reply.id, id);
            assert_eq!(reply.kind, Kind::SessionHistoryRes);
            assert_eq!(
                reply.payload["messages"].as_array().unwrap().len(),
                expected
            );
        }
        assert!(
            timeout(HISTORY_REFRESH + Duration::from_millis(200), conn.next())
                .await
                .is_err()
        );
        conn.close(None).await.unwrap();
        let _ = timeout(Duration::from_secs(3), conn.next()).await.unwrap();

        let (mut conn, _) = connect().await.unwrap();
        let (id, msg) = subscribe("fixture", true);
        conn.send(msg).await.unwrap();
        let raw = timeout(Duration::from_secs(5), conn.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let reply = Envelope::decode(raw.to_text().unwrap()).unwrap();
        verify_signature(&key, Direction::Server, &reply).unwrap();
        assert_eq!(reply.id, id);
        assert_eq!(reply.payload["messages"].as_array().unwrap().len(), 2);
        assert_eq!(reply.payload["messages"][1]["id"], "reply");

        let new_code = control.issue().unwrap();
        assert_eq!(
            handle(&control.state, pair(&new_code)).await.unwrap().kind,
            Kind::PairAccept
        );
        let closed = timeout(Duration::from_secs(4), conn.next()).await.unwrap();
        assert!(!matches!(closed, Some(Ok(WsMessage::Text(_)))));
        server.shutdown();
        task.await.unwrap().unwrap();
    }

    fn test_tls(bridge: &Bridge) -> Arc<rustls::ClientConfig> {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(rustls::pki_types::CertificateDer::from(bridge.cert.clone()))
            .unwrap();
        #[allow(deprecated)] // Match the Bridge's Ring-backed test listener.
        let provider = rustls::crypto::ring::default_provider();
        Arc::new(
            rustls::ClientConfig::builder_with_provider(Arc::new(provider))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    }

    #[tokio::test]
    async fn loopback_tls_pairing_signed_frames_and_readonly_boundary() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("test.txt"), b"toolin").unwrap();
        let bridge = Bridge::prepare(Ipv4Addr::LOCALHOST, 21945, temp.path(), None)
            .await
            .unwrap();
        let code = bridge.code().unwrap();
        let tls = test_tls(&bridge);
        let port = bridge.state.address.port();
        let ws_id = bridge.state.workspace.id().to_string();
        let handle = axum_server::Handle::new();
        let task = tokio::spawn(bridge.run(handle.clone()));
        timeout(Duration::from_secs(5), handle.listening())
            .await
            .unwrap()
            .unwrap();
        let (mut conn, _) = connect_async_tls_with_config(
            format!("wss://127.0.0.1:{port}{CONTROL}"),
            None,
            false,
            Some(Connector::Rustls(tls.clone())),
        )
        .await
        .unwrap();
        let now = now_ms().unwrap();
        let request = Envelope::new(
            Kind::PairRequest,
            now,
            code.device_id,
            nonce().unwrap(),
            json!(PairRequest {
                pairing_token: code.pairing_token,
                totp_code: totp(&code.secret_b32, now).unwrap(),
                client_pub_info: json!({}),
                versions: Versions::default(),
            }),
        );
        conn.send(WsMessage::Text(request.encode().unwrap().into()))
            .await
            .unwrap();
        let reply = conn.next().await.unwrap().unwrap();
        let reply = Envelope::decode(reply.to_text().unwrap()).unwrap();
        assert_eq!(reply.kind, Kind::PairAccept);
        let token = reply.payload["session_token"].as_str().unwrap();
        let key = derive_key_from_base32(&code.secret_b32, token).unwrap();
        verify_signature(&key, Direction::Server, &reply).unwrap();
        for (kind, path, expected) in [
            (Kind::FileMetaReq, "test.txt", Kind::FileMetaRes),
            (Kind::FileMetaReq, "../test.txt", Kind::Error),
            (Kind::FileWriteAuthorize, "test.txt", Kind::Error),
        ] {
            let mut frame = Envelope::new(
                kind,
                now_ms().unwrap(),
                code.device_id,
                nonce().unwrap(),
                json!({"workspace_id": ws_id,"path":path}),
            );
            frame.session_token = Some(token.into());
            sign(&key, Direction::Client, &mut frame).unwrap();
            let wire = frame.encode().unwrap();
            conn.send(WsMessage::Text(wire.clone().into()))
                .await
                .unwrap();
            let recv = conn.next().await.unwrap().unwrap();
            let response = Envelope::decode(recv.to_text().unwrap()).unwrap();
            assert_eq!(response.kind, expected);
            verify_signature(&key, Direction::Server, &response).unwrap();
            conn.send(WsMessage::Text(wire.into())).await.unwrap();
            let recv = conn.next().await.unwrap().unwrap();
            assert_eq!(
                Envelope::decode(recv.to_text().unwrap()).unwrap().payload["code"],
                "AUTH_REPLAY"
            );
        }
        let mut request = Envelope::new(
            Kind::FileDownloadInit,
            now_ms().unwrap(),
            code.device_id,
            nonce().unwrap(),
            json!({"workspace_id": ws_id, "path": "test.txt"}),
        );
        request.session_token = Some(token.into());
        sign(&key, Direction::Client, &mut request).unwrap();
        conn.send(WsMessage::Text(request.encode().unwrap().into()))
            .await
            .unwrap();
        let raw = conn.next().await.unwrap().unwrap();
        let grant = Envelope::decode(raw.to_text().unwrap()).unwrap();
        assert_eq!(grant.kind, Kind::FileDownloadInit);
        verify_signature(&key, Direction::Server, &grant).unwrap();
        let ticket = grant.payload["download_token"].as_str().unwrap();
        let http_request = format!("GET {DOWNLOAD} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {ticket}\r\nRange: bytes=1-3\r\nConnection: close\r\n\r\n");
        for expected in ["HTTP/1.1 206", "HTTP/1.1 401"] {
            let stream = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .unwrap();
            let hostname = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
            let mut conn = tokio_rustls::TlsConnector::from(tls.clone())
                .connect(hostname, stream)
                .await
                .unwrap();
            conn.write_all(http_request.as_bytes()).await.unwrap();
            let mut output = Vec::new();
            timeout(Duration::from_secs(5), conn.read_to_end(&mut output))
                .await
                .unwrap()
                .unwrap();
            let response = std::str::from_utf8(&output).unwrap();
            assert!(response.starts_with(expected), "{response}");
            if expected.ends_with("206") {
                assert!(response.ends_with("\r\n\r\nool"), "{response}");
            }
        }
        conn.close(None).await.unwrap();
        handle.shutdown();
        task.await.unwrap().unwrap();
    }
}
