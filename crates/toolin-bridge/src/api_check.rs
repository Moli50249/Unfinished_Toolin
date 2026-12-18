use std::{path::PathBuf, process::Stdio, time::Duration};

use serde_json::{json, Value};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use zeroize::Zeroizing;

pub async fn check(key: Zeroizing<String>, provider: &crate::provider::Provider) -> Value {
    if key.is_empty() || key.len() > 1024 || !key.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return json!({"status":"invalid"});
    }
    #[cfg(windows)]
    let curl = match std::env::var_os("SystemRoot") {
        Some(root) => PathBuf::from(root).join("System32/curl.exe"),
        None => return json!({"status":"unavailable"}),
    };
    #[cfg(not(windows))]
    let curl = PathBuf::from("/usr/bin/curl");
    let mut command = Command::new(curl);
    let endpoint = provider.models_url();
    command
        .args([
            "-q",
            "--silent",
            "--connect-timeout",
            "4",
            "--max-time",
            "7",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{http_code}",
            "--config",
            "-",
            "--proto",
            "=https",
            &endpoint,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let status = timeout(Duration::from_secs(8), async {
        let mut child = command.spawn().ok()?;
        let mut input = child.stdin.take()?;
        let config = Zeroizing::new(format!(
            "header = \"Authorization: Bearer {}\"\n",
            key.replace('\\', "\\\\").replace('"', "\\\"")
        ));
        input.write_all(config.as_bytes()).await.ok()?;
        input.shutdown().await.ok()?;
        drop(input);
        drop(config);
        drop(key);
        let output = child.wait_with_output().await.ok()?;
        if !output.status.success() {
            return None;
        }
        std::str::from_utf8(&output.stdout)
            .ok()?
            .parse::<u16>()
            .ok()
    })
    .await
    .ok()
    .flatten();
    json!({"status":classify(status)})
}

fn classify(code: Option<u16>) -> &'static str {
    match code {
        Some(200..=299) => "valid",
        Some(401) => "invalid",
        Some(403) => "access_limited",
        Some(429) => "rate_limited",
        _ => "unavailable",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_does_not_echo_the_response_body_or_key() {
        assert_eq!(classify(Some(200)), "valid");
        assert_eq!(classify(Some(401)), "invalid");
        assert_eq!(classify(Some(403)), "access_limited");
        assert_eq!(classify(Some(429)), "rate_limited");
        assert_eq!(classify(None), "unavailable");
    }
}
