//! Real-binary curl e2e (OIR-192): start the daemon via a normal `-p`
//! run, then drive its loopback HTTP+SSE API with the system `curl`:
//! no token -> 401, bearer token -> 200 sessions JSON, and the global
//! SSE stream replays at least one event, resumable via Last-Event-ID.
use super::support::{MockMode, daemon_info, run_ok, setup};
use serde_json::Value;
use std::process::{Command, Output};
use std::time::Duration;
fn curl(args: &[String]) -> Output {
    Command::new("curl")
        .args(args)
        .output()
        .expect("curl must be on PATH for the curl e2e")
}
fn auth(token: &str) -> String {
    format!("Authorization: Bearer {token}")
}
fn curl_status_code(url: &str, token: Option<&str>) -> String {
    let mut args = vec![
        "-sS".to_owned(),
        "-o".to_owned(),
        "/dev/null".to_owned(),
        "-w".to_owned(),
        "%{http_code}".to_owned(),
    ];
    if let Some(t) = token {
        args.push("-H".to_owned());
        args.push(auth(t));
    }
    args.push(url.to_owned());
    let out = curl(&args);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "curl status request failed: {} {}",
        text,
        String::from_utf8_lossy(&out.stderr)
    );
    text.trim().to_owned()
}
fn curl_body(url: &str, token: &str) -> String {
    let out = curl(&[
        "-sS".to_owned(),
        "-H".to_owned(),
        auth(token),
        url.to_owned(),
    ]);
    assert!(
        out.status.success(),
        "curl body request failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}
/// Follows the SSE stream with curl until `--max-time` cuts it off
/// (curl exit 28 is expected for a still-open stream).
fn curl_sse(url: &str, token: &str, last_event_id: &str, max_secs: u64) -> String {
    let args = [
        "-sS".to_owned(),
        "-N".to_owned(),
        "--max-time".to_owned(),
        max_secs.to_string(),
        "-H".to_owned(),
        auth(token),
        "-H".to_owned(),
        format!("Last-Event-ID: {last_event_id}"),
        url.to_owned(),
    ];
    let out = curl(&args);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    text
}
fn last_sse_id(text: &str) -> Option<i64> {
    text.lines()
        .filter_map(|l| l.trim_end_matches('\r').strip_prefix("id:"))
        .filter_map(|v| v.trim().parse::<i64>().ok())
        .max()
}
#[test]
fn daemon_http_api_via_curl_sessions_and_sse() {
    let (tree, _mock) = setup("curl", MockMode::Normal(Duration::from_millis(0)));
    run_ok(&tree, &["-p", "hi"]);
    let (port, token) = daemon_info(&tree);
    let base = format!("http://127.0.0.1:{port}");
    let sessions_url = format!("{base}/api/sessions");
    assert_eq!(curl_status_code(&sessions_url, None), "401");
    assert_eq!(curl_status_code(&sessions_url, Some("wrong-token")), "401");
    assert_eq!(curl_status_code(&sessions_url, Some(&token)), "200");
    let body = curl_body(&sessions_url, &token);
    let v: Value = serde_json::from_str(&body).expect("sessions json");
    let __c1 = v["sessions"][0]["id"].as_str().expect("session id");
    let sid = __c1.to_owned();
    assert_eq!(v["count"].as_u64(), Some(1));
    let events_url = format!("{base}/api/sessions/{sid}/events?since_seq=0&limit=2");
    let body = curl_body(&events_url, &token);
    let v: Value = serde_json::from_str(&body).expect("events json");
    assert!(v["events"].as_array().is_some_and(|a| !a.is_empty()), "{v}");
    assert_eq!(v["session_id"], sid);
    // SSE: replay from the start yields at least one event frame.
    let stream_url = format!("{base}/api/stream");
    let first = curl_sse(&stream_url, &token, "0", 3);
    assert!(first.contains("data:"), "no SSE event received: {first}");
    let last_id = last_sse_id(&first).expect("SSE frame must carry a global id");
    // Resuming after the last seen id does not replay it.
    let resumed = curl_sse(&stream_url, &token, &last_id.to_string(), 2);
    let __a = last_sse_id(&resumed).is_none_or(|id| id > last_id);
    assert!(__a, "resumed stream replayed an old event: {resumed}");
}

fn curl_sse_stdout(url: &str, token: &str, last_event_id: &str, max_secs: u64) -> String {
    let args = [
        "-sS".to_owned(),
        "-N".to_owned(),
        "--max-time".to_owned(),
        max_secs.to_string(),
        "-H".to_owned(),
        auth(token),
        "-H".to_owned(),
        format!("Last-Event-ID: {last_event_id}"),
        url.to_owned(),
    ];
    let out = curl(&args);
    String::from_utf8_lossy(&out.stdout).into_owned()
}
fn sse_ids(text: &str) -> Vec<i64> {
    text.lines()
        .filter_map(|l| l.trim_end_matches('\r').strip_prefix("id:"))
        .filter_map(|v| v.trim().parse::<i64>().ok())
        .collect()
}
#[test]
fn daemon_sse_resume_after_disconnect_e2e() {
    let (tree, _mock) = setup("sse-resume", MockMode::Normal(Duration::from_millis(0)));
    run_ok(&tree, &["-p", "first"]);
    let (port, token) = daemon_info(&tree);
    let stream_url = format!("http://127.0.0.1:{port}/api/stream");
    // First connection is cut by curl --max-time (disconnect); record its max id.
    let first = curl_sse_stdout(&stream_url, &token, "0", 3);
    let first_ids = sse_ids(&first);
    assert!(
        !first_ids.is_empty(),
        "first SSE page had no frames: {first}"
    );
    let last_id = first_ids.iter().copied().max().expect("first page max id");
    assert!(last_id > 0, "first page ids: {first_ids:?}");
    // A second turn appends NEW events after the disconnect.
    run_ok(&tree, &["-p", "second"]);
    let resumed = curl_sse_stdout(&stream_url, &token, &last_id.to_string(), 3);
    let ids = sse_ids(&resumed);
    assert!(
        !ids.is_empty(),
        "resumed SSE page had no new events: {resumed}"
    );
    assert!(
        ids.iter().all(|id| *id > last_id),
        "resumed page replayed old ids (last_id {last_id}): {ids:?}"
    );
    for pair in ids.windows(2) {
        assert!(
            pair[1] > pair[0],
            "resumed ids not strictly increasing: {ids:?}"
        );
    }
}
