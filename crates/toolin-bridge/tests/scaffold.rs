use std::process::Command;
use std::{
    io::{BufRead, BufReader, Write},
    process::Stdio,
    time::{Duration, Instant},
};

#[test]
fn no_listener_is_started_without_an_explicit_command() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_toolin-bridge")).output()?;

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Usage:"));
    Ok(())
}

#[test]
fn managed_bridge_rotates_pairing_and_exits_when_parent_pipe_closes() {
    let workspace = tempfile::tempdir().unwrap();
    let mut bridge = Command::new(env!("CARGO_BIN_EXE_toolin-bridge"))
        .arg("serve-managed")
        .arg("--workspace")
        .arg(workspace.path())
        .args(["--bind", "127.0.0.1", "--port", "23945"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = bridge.stdin.take().unwrap();
    let mut output = BufReader::new(bridge.stdout.take().unwrap());
    let mut exchange = |command: &str| -> serde_json::Value {
        writeln!(input, "{command}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    assert!(exchange("status")["address"]
        .as_str()
        .unwrap()
        .starts_with("127.0.0.1:"));
    let first = exchange("pair");
    let second = exchange("pair");
    assert_eq!(first["ok"], true);
    assert_eq!(second["ok"], true);
    assert!(first["code"]["pairing_token"] != second["code"]["pairing_token"]);
    assert_eq!(
        first["code"]["tls_cert_sha256"],
        second["code"]["tls_cert_sha256"]
    );
    drop(input);
    let timeout = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = bridge.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if Instant::now() > timeout {
            bridge.kill().unwrap();
            let _ = bridge.wait();
            panic!("bridge survived closed supervisor pipe");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
