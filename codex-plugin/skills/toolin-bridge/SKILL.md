---
name: toolin-bridge
description: Help the local user start, pair, and diagnose the Toolin read-only workspace bridge.
---

# Toolin Bridge

This package contains the Windows bridge and two launchers. For global availability, register the current user's supervisor with `launcher/Global-Toolin.ps1 -Mode Install -Workspace <absolute-workspace> -Bind <private-ip>`. It follows the Codex desktop process without any per-chat invocation. `-Mode Status`, `-Mode Pair`, and `-Mode Remove` manage the supervisor. Default binding is `127.0.0.1`, which is suitable for local diagnostics but not a separate phone. The manual launcher is `launcher/Start-Toolin.ps1`.

Only the locally selected workspace is visible to the paired device. Have the user enter the expiring code directly on their phone; never ask them to paste the pairing code or API key into a Codex conversation. For the manual launcher, stop the bridge with Ctrl+C. The bridge exposes read-only files, saved Codex messages and mobile text turns using a short-lived Codex CLI process. Configure the API key in Android settings; mobile requests use the local paired TLS connection and the CLI's per-execution CODEX_API_KEY environment variable. Saved threads can be resumed; live desktop control and approval forwarding are not verified.
