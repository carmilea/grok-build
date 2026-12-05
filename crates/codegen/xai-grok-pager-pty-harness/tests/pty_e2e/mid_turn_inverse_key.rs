#[allow(unused_imports)]
use super::common::*;

/// With the preserved Queue default, the inverse key steers into the current turn without cancelling it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn inverse_key_queue_default_steers_without_cancel() {
    let content = ContentController::start().await.expect("start content");
    let mut turn_one = content.expect_agent_turn_blocked(
        "running turn before inverse-key steer",
        slow_turn_text("STEPONE"),
    );
    let _turn_two = content.expect_agent_turn(
        "inverse-key steering continuation",
        "STEPTWO inverse-key steer acknowledged.",
    );
    let binary = pager_binary().expect("resolve pager binary");
    let mut harness =
        PtyHarness::spawn_with_content(&binary, DEFAULT_ROWS, DEFAULT_COLS, &content, &[])
            .expect("spawn pager");
    harness
        .wait_for_text(WELCOME_SCREEN_SENTINEL, WELCOME_TIMEOUT)
        .expect("welcome text");
    harness
        .inject_keys(format!("{PROMPT}\r").as_bytes())
        .expect("submit prompt");
    harness
        .wait_for_text("STEPONE", Duration::from_secs(30))
        .expect("turn streaming");
    tokio::time::timeout(Duration::from_secs(10), turn_one.wait_blocked())
        .await
        .expect("turn completion gated");

    harness
        .inject_keys(b"inverse steer payload")
        .expect("type steering text");
    harness.inject_keys(CTRL_ENTER).expect("inverse-key steer");
    harness
        .wait_for_text("Interjection sent", Duration::from_secs(10))
        .expect("steering toast");
    turn_one.release();
    harness
        .wait_for_text("STEPTWO", Duration::from_secs(45))
        .expect("steering continuation");
    assert!(
        !harness.contains_text("Turn cancelled by user"),
        "inverse-key steer must not cancel:\n{}",
        harness.screen_contents()
    );
    let users = all_user_message_blobs(&content);
    let steered = users
        .iter()
        .find(|text| text.contains("inverse steer payload"))
        .unwrap_or_else(|| panic!("steering text never reached the wire: {users:#?}"));
    assert!(steered.contains(INTERJECTION_WIRE_PREFIX), "{steered}");
    harness.quit().expect("clean quit");
}

/// With Steer configured, the same key forces a normal follow-up that runs after the current turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn inverse_key_steer_default_queues_follow_up() {
    let content = ContentController::start().await.expect("start content");
    seed_ui_config(&content, "follow_up_behavior = \"steer\"");
    let mut turn_one = content.expect_agent_turn_blocked(
        "running turn before inverse-key follow-up",
        slow_turn_text("STEPONE"),
    );
    let _turn_two = content.expect_agent_turn(
        "inverse-key queued follow-up",
        "STEPTWO queued follow-up acknowledged.",
    );
    let binary = pager_binary().expect("resolve pager binary");
    let mut harness =
        PtyHarness::spawn_with_content(&binary, DEFAULT_ROWS, DEFAULT_COLS, &content, &[])
            .expect("spawn pager");
    harness
        .wait_for_text(WELCOME_SCREEN_SENTINEL, WELCOME_TIMEOUT)
        .expect("welcome text");
    harness
        .inject_keys(format!("{PROMPT}\r").as_bytes())
        .expect("submit prompt");
    harness
        .wait_for_text("STEPONE", Duration::from_secs(30))
        .expect("turn streaming");
    tokio::time::timeout(Duration::from_secs(10), turn_one.wait_blocked())
        .await
        .expect("turn completion gated");
    harness
        .inject_keys(b"inverse follow-up payload")
        .expect("type follow-up");
    harness
        .inject_keys(CTRL_ENTER)
        .expect("inverse-key follow-up");
    harness
        .wait_for_text("inverse follow-up payload", Duration::from_secs(10))
        .expect("queued row visible");
    turn_one.release();
    harness
        .wait_for_text("STEPTWO", Duration::from_secs(45))
        .expect("follow-up runs after turn one");
    let users = all_user_message_blobs(&content);
    let queued = users
        .iter()
        .find(|text| text.contains("inverse follow-up payload"))
        .unwrap_or_else(|| panic!("follow-up never reached the wire: {users:#?}"));
    assert!(!queued.contains(INTERJECTION_WIRE_PREFIX), "{queued}");
    harness.quit().expect("clean quit");
}
