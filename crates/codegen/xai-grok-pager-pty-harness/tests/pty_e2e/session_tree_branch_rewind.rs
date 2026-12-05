#[allow(unused_imports)]
use super::common::*;
use xai_grok_pager_pty_harness::inference_request_count;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn branch_rewind_and_tree_keep_source_transcripts_immutable() {
    let content = ContentController::start().await.expect("start content");
    content.set_response(long_response("BRANCH_BASE", 2));
    let binary = pager_binary().expect("resolve pager binary");
    let mut harness =
        PtyHarness::spawn_with_content_env(&binary, DEFAULT_ROWS, DEFAULT_COLS, &content, &[], &[])
            .expect("spawn pager");
    harness
        .wait_for_text(WELCOME_SCREEN_SENTINEL, WELCOME_TIMEOUT)
        .expect("welcome");
    harness.inject_keys(b"base\r").expect("submit base turn");
    harness
        .wait_for_text("BRANCH_BASE", Duration::from_secs(30))
        .expect("base response");
    harness
        .wait_for_turn_idle(Duration::from_secs(15))
        .expect("idle");

    let root_dir = session_dir(&content, &mut harness);
    let root_transcript = std::fs::read(root_dir.join("updates.jsonl")).expect("root transcript");
    let requests_before = inference_request_count(&content);
    harness
        .inject_keys(b"/branch side investigation\r")
        .expect("branch");
    harness
        .wait_until("branch loaded", Duration::from_secs(30), |h| {
            h.contains_text("forked from")
        })
        .expect("branch marker");
    assert_eq!(
        inference_request_count(&content),
        requests_before,
        "branch must not call a model"
    );
    assert_eq!(
        std::fs::read(root_dir.join("updates.jsonl")).unwrap(),
        root_transcript
    );

    harness
        .wait_for_turn_idle(Duration::from_secs(30))
        .expect("branch session finished loading");
    let side_dir = session_dir(&content, &mut harness);
    assert_ne!(side_dir, root_dir);
    let side_transcript = std::fs::read(side_dir.join("updates.jsonl")).expect("side transcript");
    harness
        .inject_keys(b"/rewind 0\r")
        .expect("rewind to point zero");
    harness
        .wait_until("rewind branch loaded", Duration::from_secs(30), |h| {
            h.contains_text("Created rewind branch")
        })
        .expect("rewind marker");
    let after = std::fs::read(side_dir.join("updates.jsonl")).unwrap();
    assert!(
        after.starts_with(&side_transcript),
        "rewind changed existing side-branch JSONL records"
    );
    let root_after = std::fs::read(root_dir.join("updates.jsonl")).unwrap();
    assert!(
        root_after.starts_with(&root_transcript),
        "rewind changed existing root JSONL records"
    );

    harness.inject_keys(b"/tree\r").expect("show tree");
    harness
        .wait_for_text("Session tree", Duration::from_secs(15))
        .expect("tree output");
    harness
        .wait_for_text("side investigation", Duration::from_secs(15))
        .expect("branch label");
    harness.quit().expect("clean quit");
}
