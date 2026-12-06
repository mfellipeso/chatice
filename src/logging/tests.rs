use super::capture;
use tracing::{info, info_span, warn};

#[test]
fn lines_are_flat_json_with_reserved_attributes() {
    let (_guard, logs) = capture::start();
    let span = info_span!("request", method = "GET", uri = "/api/x");
    let _enter = span.enter();
    info!(tool = "shopping_list", ms = 3, ok = true, "tool call");

    let line = &logs.lines()[0];
    assert_eq!(line["message"], "tool call");
    assert_eq!(line["level"], "INFO");
    assert_eq!(line["service"], "chatice");
    assert_eq!(line["env"], "test");
    assert_eq!(line["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(line["logger.name"], "chatice::logging::tests");
    assert!(line["timestamp"].as_str().unwrap().contains('T'));
    // Event fields keep their JSON types.
    assert_eq!(line["tool"], "shopping_list");
    assert_eq!(line["ms"], 3);
    assert_eq!(line["ok"], true);
    // Enclosing span fields are merged.
    assert_eq!(line["uri"], "/api/x");
    assert_eq!(line["method"], "GET");
}

#[test]
fn event_fields_win_over_span_fields_and_levels_are_named() {
    let (_guard, logs) = capture::start();
    let span = info_span!("outer", chat = "span-value");
    let _enter = span.enter();
    warn!(chat = "event-value", "careful");
    let line = &logs.lines()[0];
    assert_eq!(line["chat"], "event-value");
    assert_eq!(line["level"], "WARN");
}

#[test]
fn log_files_older_than_seven_days_are_pruned() {
    let dir = std::env::temp_dir().join(format!("chatice-logs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for day in 1..=10 {
        std::fs::write(dir.join(format!("chatice.2020-01-{day:02}.jsonl")), "{}\n").unwrap();
    }
    drop(super::appender(dir.to_str().unwrap()));
    let left = std::fs::read_dir(&dir).unwrap().count();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(left, 7, "a week of daily files is kept");
}
