// Real PTY coverage for splash skip and input preservation.
use super::common::*;

fn expect_splash(harness: &mut PtyHarness, content: &ContentController) {
    if let Err(error) = harness.wait_for_text("loading continues", WELCOME_TIMEOUT) {
        let log = std::fs::read_to_string(unified_log_path(content))
            .unwrap_or_else(|read_error| format!("unified log unavailable: {read_error}"));
        panic!("splash did not paint: {error:?}\n{log}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn start_splash_any_key_skip_preserves_typeahead() {
    let content = ContentController::start().await.expect("start content");
    content.set_response(format!("{MOCK_RESPONSE_SENTINEL} splash stayed concurrent"));
    let grok_home = content.home().join(".grok");
    std::fs::create_dir_all(&grok_home).expect("create config dir");
    std::fs::write(grok_home.join("config.toml"), "splash = 'always'\n").expect("enable splash");

    let binary = pager_binary().expect("resolve pager binary");
    let mut harness = PtyHarness::spawn_with_content_env(
        &binary,
        DEFAULT_ROWS,
        DEFAULT_COLS,
        &content,
        &[],
        &[
            ("COLORTERM", "truecolor"),
            ("GROK_TEST_SPLASH_DURATION_MS", "10000"),
        ],
    )
    .expect("spawn pager with a held splash");
    expect_splash(&mut harness, &content);

    const TYPEAHEAD: &str = "SPLASH_TYPEAHEAD";
    harness
        .inject_keys(TYPEAHEAD.as_bytes())
        .expect("type over splash");
    harness
        .wait_for_text(TYPEAHEAD, Duration::from_secs(5))
        .expect("the skip key and remaining typeahead reach the prompt");
    assert!(
        !harness.contains_text("loading continues"),
        "the first key dismisses the splash\n{}",
        harness.screen_contents()
    );
    harness
        .inject_keys(b"\r")
        .expect("submit preserved typeahead");
    harness
        .wait_for_text(MOCK_RESPONSE_SENTINEL, Duration::from_secs(30))
        .expect("startup work completed concurrently with the splash");
    harness.quit().expect("clean quit");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn start_splash_non_text_key_skips_without_swallowing_following_keys() {
    let content = ContentController::start().await.expect("start content");
    let grok_home = content.home().join(".grok");
    std::fs::create_dir_all(&grok_home).expect("create config dir");
    std::fs::write(grok_home.join("config.toml"), "splash = 'always'\n").expect("enable splash");

    let binary = pager_binary().expect("resolve pager binary");
    let mut harness = PtyHarness::spawn_with_content_env(
        &binary,
        DEFAULT_ROWS,
        DEFAULT_COLS,
        &content,
        &[],
        &[
            ("COLORTERM", "truecolor"),
            ("GROK_TEST_SPLASH_DURATION_MS", "10000"),
        ],
    )
    .expect("spawn pager with a held splash");
    expect_splash(&mut harness, &content);
    harness.inject_keys(b"\x1b[D").expect("left-arrow skips");
    harness
        .inject_keys(b"PTY_AFTER_SKIP")
        .expect("following input");
    harness
        .wait_for_text("PTY_AFTER_SKIP", Duration::from_secs(5))
        .expect("following keys reach the prompt");
    harness.quit().expect("clean quit");
}
