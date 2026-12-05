use super::common::*;

const TIMEOUT: Duration = Duration::from_secs(20);

fn wait_for_strategy(
    harness: &mut PtyHarness,
    content: &ContentController,
    config: &std::path::Path,
    expected: &str,
) {
    let result = harness.wait_until("typed compaction write", TIMEOUT, |_| {
        std::fs::read_to_string(config)
            .unwrap_or_default()
            .contains(&format!("strategy = \"{expected}\""))
    });
    if let Err(error) = result {
        let saved = std::fs::read_to_string(config).unwrap_or_default();
        let log = std::fs::read_to_string(unified_log_path(content)).unwrap_or_default();
        panic!("typed comparison copy failed: {error:?}\nconfig:\n{saved}\nlog:\n{log}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "PTY e2e; requires a rebuilt pager binary"]
async fn options_panel_copies_from_named_profile_and_mode() {
    let content = ContentController::start().await.expect("mock server");
    let config = content.home().join(".grok").join("config.toml");
    std::fs::create_dir_all(config.parent().expect("config parent")).expect("config directory");
    std::fs::write(
        &config,
        r#"
default_profile = "release"
default_mode = "review"
orchestration = "ask"
[compaction]
strategy = "summary"
[profiles.release]
compaction = "handoff"
[modes.review]
compaction = "evict"
"#,
    )
    .expect("profile-layer config");

    let binary = pager_binary().expect("pager binary");
    let mut harness = PtyHarness::spawn_with_content_env(
        &binary,
        DEFAULT_ROWS,
        DEFAULT_COLS,
        &content,
        &["--no-leader"],
        &[],
    )
    .expect("start pager");
    harness
        .wait_for_text(WELCOME_SCREEN_SENTINEL, WELCOME_TIMEOUT)
        .expect("welcome");
    harness.inject_keys(b"/options\r").expect("open options");
    harness
        .wait_for_text("² options:", TIMEOUT)
        .expect("options shown");
    harness.inject_keys(b"/").expect("search options");
    harness
        .inject_keys(b"compaction strategy")
        .expect("find compaction strategy");
    harness
        .wait_for_text("Compaction strategy", TIMEOUT)
        .expect("strategy row visible");
    harness.inject_keys(keys::ENTER).expect("finish search");

    harness.inject_keys(b"\x1b[17~").expect("compare defaults");
    harness
        .wait_for_text("user ↔ default", TIMEOUT)
        .expect("default comparison");
    harness
        .inject_keys(b"\x1b[17~")
        .expect("compare release profile");
    harness
        .wait_for_text("profile:release", TIMEOUT)
        .expect("named profile comparison");
    harness
        .inject_keys(b"\x1b[15~")
        .expect("copy profile strategy");
    wait_for_strategy(&mut harness, &content, &config, "handoff");

    for _ in 0..3 {
        harness
            .inject_keys(b"\x1b[17~")
            .expect("advance to review mode");
    }
    harness
        .wait_for_text("mode:review", TIMEOUT)
        .expect("named mode comparison");
    harness
        .inject_keys(b"\x1b[15~")
        .expect("copy mode strategy");
    wait_for_strategy(&mut harness, &content, &config, "evict");
    harness.quit().expect("clean quit");
}
