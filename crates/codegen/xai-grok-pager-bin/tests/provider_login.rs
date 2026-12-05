use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::process::{Command, Stdio};

fn validation_server(status: u16) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = [0_u8; 8192];
        let size = stream.read(&mut bytes).unwrap();
        let request = String::from_utf8_lossy(&bytes[..size]).into_owned();
        let body = if status == 200 {
            "{\"data\":[]}"
        } else {
            "invalid key"
        };
        write!(
            stream,
            "HTTP/1.1 {status} {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            if status == 200 { "OK" } else { "Unauthorized" },
            body.len()
        )
        .unwrap();
        request
    });
    (url, handle)
}

fn run_login(home: &std::path::Path, url: &str, key: &str) -> std::process::Output {
    run_login_with(home, url, key, &[])
}

fn run_login_with(
    home: &std::path::Path,
    url: &str,
    key: &str,
    extra_args: &[&str],
) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_gz"))
        .args(extra_args)
        .args([
            "login",
            "--provider",
            "openai",
            "--base-url",
            url,
            "--api-key-stdin",
        ])
        .env("GROK_HOME", home)
        .env("NO_COLOR", "1")
        .env("GROK_DISABLE_AUTOUPDATER", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(key.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn stdin_login_validates_stores_securely_and_never_writes_key_to_toml() {
    let home = tempfile::tempdir().unwrap();
    let (url, server) = validation_server(200);
    let output = run_login(home.path(), &url, "integration-secret");
    assert!(
        output.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(request.contains("authorization: bearer integration-secret"));
    let auth = std::fs::read_to_string(home.path().join("auth.json")).unwrap();
    assert!(auth.contains("provider_api_key::openai"));
    assert!(auth.contains("integration-secret"));
    let config = std::fs::read_to_string(home.path().join("config.toml")).unwrap();
    assert!(!config.contains("integration-secret"));
    assert!(config.contains("credential_provider = \"openai\""));
    assert!(config.contains("primary = \"gpt-5.2-codex\""));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("integration-secret"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("integration-secret"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(home.path().join("auth.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn rejected_key_stores_no_credential_or_config() {
    let home = tempfile::tempdir().unwrap();
    let (url, server) = validation_server(401);
    let output = run_login(home.path(), &url, "rejected-secret");
    server.join().unwrap();
    assert!(!output.status.success());
    assert!(!home.path().join("auth.json").exists());
    assert!(!home.path().join("config.toml").exists());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid key"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("rejected-secret"));
}

#[test]
fn offline_login_does_not_attempt_validation_or_store() {
    let home = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let output = run_login_with(home.path(), &url, "offline-secret", &["--offline"]);
    assert!(!output.status.success());
    assert!(listener.accept().is_err(), "offline mode sent a request");
    assert!(!home.path().join("auth.json").exists());
    assert!(String::from_utf8_lossy(&output.stderr).contains("offline mode"));
}

#[test]
fn headless_without_credentials_prints_both_login_choices() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_gz"))
        .args(["--offline", "-p", "hello"])
        .env("GROK_HOME", home.path())
        .env("GROK_DISABLE_AUTOUPDATER", "1")
        .env_remove("XAI_API_KEY")
        .env_remove("GROK_CODE_XAI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("MOONSHOT_API_KEY")
        .env_remove("GEMINI_API_KEY")
        .env_remove("DEEPSEEK_API_KEY")
        .env_remove("H2O_API_KEY")
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("No model has usable credentials"), "{error}");
    assert!(error.contains("gz login --provider <id> --api-key-stdin"));
}

#[cfg(unix)]
#[test]
fn interactive_provider_picker_masks_key_and_never_echoes_secret() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let home = tempfile::tempdir().unwrap();
    let (url, server) = validation_server(200);
    let pty = portable_pty::native_pty_system()
        .openpty(portable_pty::PtySize::default())
        .unwrap();
    let mut command = portable_pty::CommandBuilder::new(env!("CARGO_BIN_EXE_gz"));
    command.arg("login");
    command.env("GROK_HOME", home.path());
    command.env("NO_COLOR", "1");
    command.env("GROK_DISABLE_AUTOUPDATER", "1");
    let mut child = pty.slave.spawn_command(command).unwrap();
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader().unwrap();
    let mut writer = pty.master.take_writer().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = [0_u8; 4096];
        while let Ok(size) = reader.read(&mut bytes) {
            if size == 0 || tx.send(bytes[..size].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut transcript = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !String::from_utf8_lossy(&transcript).contains("Use an API key") {
        assert!(Instant::now() < deadline, "provider menu timed out");
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
            transcript.extend(chunk);
        }
    }
    writer
        .write_all(format!("2\r3\r{url}\r\r").as_bytes())
        .unwrap();
    writer.flush().unwrap();
    while !String::from_utf8_lossy(&transcript).contains("API key for OpenAI") {
        assert!(Instant::now() < deadline, "masked prompt timed out");
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
            transcript.extend(chunk);
        }
    }
    writer.write_all(b"picker-pty-secret\r").unwrap();
    writer.flush().unwrap();
    while child.try_wait().unwrap().is_none() {
        assert!(
            Instant::now() < deadline,
            "picker login timed out: {}",
            String::from_utf8_lossy(&transcript)
        );
        while let Ok(chunk) = rx.try_recv() {
            transcript.extend(chunk);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    while let Ok(chunk) = rx.try_recv() {
        transcript.extend(chunk);
    }
    let transcript = String::from_utf8_lossy(&transcript);
    assert!(child.wait().unwrap().success(), "{transcript}");
    server.join().unwrap();
    assert!(transcript.contains("Sign in with xAI"), "{transcript}");
    assert!(transcript.contains("API key provider:"), "{transcript}");
    assert!(transcript.contains("API key for OpenAI"), "{transcript}");
    assert!(!transcript.contains("picker-pty-secret"), "{transcript}");
    assert!(transcript.contains("ending in cret"), "{transcript}");
    let auth = std::fs::read_to_string(home.path().join("auth.json")).unwrap();
    assert!(auth.contains("picker-pty-secret"));
}

#[cfg(unix)]
#[test]
fn interactive_pty_masks_the_api_key() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let home = tempfile::tempdir().unwrap();
    let (url, server) = validation_server(200);
    let pty = portable_pty::native_pty_system()
        .openpty(portable_pty::PtySize::default())
        .unwrap();
    let mut command = portable_pty::CommandBuilder::new(env!("CARGO_BIN_EXE_gz"));
    command.args(["login", "--provider", "openai", "--base-url", &url]);
    command.env("GROK_HOME", home.path());
    command.env("NO_COLOR", "1");
    command.env("GROK_DISABLE_AUTOUPDATER", "1");
    let mut child = pty.slave.spawn_command(command).unwrap();
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader().unwrap();
    let mut writer = pty.master.take_writer().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = [0_u8; 4096];
        while let Ok(size) = reader.read(&mut bytes) {
            if size == 0 || tx.send(bytes[..size].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut transcript = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !String::from_utf8_lossy(&transcript).contains("Default model") {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("default-model prompt timed out");
        }
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
            transcript.extend(chunk);
        }
    }
    writer.write_all(b"\r").unwrap();
    writer.flush().unwrap();
    while !String::from_utf8_lossy(&transcript).contains("API key for OpenAI") {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!(
                "masked prompt timed out: {}",
                String::from_utf8_lossy(&transcript)
            );
        }
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(100)) {
            transcript.extend(chunk);
        }
    }
    writer.write_all(b"pty-secret\r").unwrap();
    writer.flush().unwrap();
    while !child.try_wait().unwrap().is_some() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!(
                "PTY login timed out: {}",
                String::from_utf8_lossy(&transcript)
            );
        }
        while let Ok(chunk) = rx.try_recv() {
            transcript.extend(chunk);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    while let Ok(chunk) = rx.try_recv() {
        transcript.extend(chunk);
    }
    server.join().unwrap();
    let transcript = String::from_utf8_lossy(&transcript);
    assert!(
        !transcript.contains("pty-secret"),
        "key was echoed: {transcript}"
    );
    assert!(
        transcript.contains("API key for OpenAI"),
        "masked prompt missing: {transcript}"
    );
    assert!(home.path().join("auth.json").exists());
}
