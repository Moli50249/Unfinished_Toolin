mod api_check;
mod ipc;
mod phone;
mod provider;
mod server;

use std::{
    io::{BufRead, IsTerminal, Write},
    net::Ipv4Addr,
    path::PathBuf,
    process::ExitCode,
};
use toolin_protocol::DEFAULT_PORT;

const HELP: &str = "Usage: toolin-bridge serve --workspace ABSOLUTE_PATH [--bind PRIVATE_IPV4] [--port PORT] [--codex-exe ABSOLUTE_CODEX_EXE]\n       toolin-bridge probe-codex ABSOLUTE_CODEX_EXE";

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    let result = match mode.as_deref().and_then(|mode| mode.to_str()) {
        Some("--version") => {
            println!("toolin-bridge {} protocol 1", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help") => {
            println!("{HELP}");
            Ok(())
        }
        Some("probe-codex") => {
            if let Some(exe) = args.next().filter(|_| args.next().is_none()) {
                ipc::probe(PathBuf::from(exe))
                    .await
                    .map(|()| println!("Codex App Server stdio handshake OK"))
            } else {
                Err(HELP.into())
            }
        }
        Some("serve") if std::io::stdout().is_terminal() => serve(args, false).await,
        Some("serve-managed")
            if !std::io::stdin().is_terminal() && !std::io::stdout().is_terminal() =>
        {
            serve(args, true).await
        }
        Some("serve") => Err(
            "Pairing credentials must be displayed in a local terminal, not a redirected stream."
                .into(),
        ),
        _ => Err(HELP.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn serve(
    mut args: impl Iterator<Item = std::ffi::OsString>,
    managed: bool,
) -> Result<(), String> {
    let mut root = None;
    let mut ip = Ipv4Addr::LOCALHOST;
    let mut port = DEFAULT_PORT;
    let mut codex = None;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(HELP)?;
        match flag.to_str() {
            Some("--workspace") => root = Some(PathBuf::from(value)),
            Some("--bind") => ip = value.to_str().ok_or(HELP)?.parse().map_err(|_| HELP)?,
            Some("--port") => port = value.to_str().ok_or(HELP)?.parse().map_err(|_| HELP)?,
            Some("--codex-exe") => codex = Some(PathBuf::from(value)),
            _ => return Err(HELP.into()),
        }
    }
    let root = root.filter(|path| path.is_absolute()).ok_or(HELP)?;
    let bridge = server::Bridge::prepare(ip, port, &root, codex).await?;
    let handle = axum_server::Handle::new();
    if managed {
        let control = bridge.control();
        let host = handle.clone();
        std::thread::spawn(move || {
            let mut stdout = std::io::stdout().lock();
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else {
                    break;
                };
                let value = match line.as_str() {
                    "status" => serde_json::json!({"ok": true, "address": control.address()}),
                    "pair" => match control.issue() {
                        Some(code) => serde_json::json!({"ok": true, "code": code}),
                        None => serde_json::json!({"ok": false, "error": "Pairing unavailable"}),
                    },
                    "stop" => break,
                    _ => serde_json::json!({"ok": false, "error": "Unknown control request"}),
                };
                if writeln!(stdout, "{value}")
                    .and_then(|()| stdout.flush())
                    .is_err()
                {
                    break;
                }
            }
            host.shutdown(); // Parent closes the control pipe when the desktop exits.
        });
    } else if let Some(code) = bridge.code() {
        println!("Copy this one-time pairing code into Toolin. It expires in 5 minutes.");
        println!(
            "{}",
            serde_json::to_string(&code).map_err(|_| "Could not render pairing code")?
        );
    }
    let signal = handle.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal.shutdown();
        }
    });
    bridge.run(handle).await
}
