use super::CronError;
use super::Schedule;

fn is_match(
  expression: &str,
  unix_seconds: u64,
) -> bool {
  Schedule::parse(expression).unwrap().matches(unix_seconds)
}

#[test]
fn every_minute_matches() {
  assert!(is_match("* * * * *", 0));
  assert!(is_match("* * * * *", 1_709_210_096));
}

#[test]
fn steps() {
  for minute in [0, 15, 30, 45] {
    assert!(is_match("*/15 * * * *", minute * 60));
  }
  assert!(!is_match("*/15 * * * *", 7 * 60));

  for minute in [1, 3, 5] {
    assert!(is_match("1-5/2 * * * *", minute * 60));
  }
  assert!(!is_match("1-5/2 * * * *", 2 * 60));
  assert!(!is_match("1-5/2 * * * *", 6 * 60));
}

#[test]
fn lists() {
  assert!(is_match("1,10 * * * *", 60));
  assert!(is_match("1,10 * * * *", 600));
  assert!(!is_match("1,10 * * * *", 300));
}

#[test]
fn calendar() {
  let seconds = 1_709_210_096;
  assert!(is_match("34 12 29 2 *", seconds));
  assert!(is_match("34 12 * * THU", seconds));
  assert!(is_match("34 12 * * thu", seconds));
  assert!(is_match("34 12 * FEB *", seconds));
  assert!(!is_match("35 12 29 2 *", seconds));
  assert!(!is_match("34 12 29 2 *", seconds + 60));
}

#[test]
fn sunday_as_seven() {
  assert!(is_match("0 0 * * 7", 259_200));
  assert!(is_match("0 0 * * 0", 259_200));
}

#[test]
fn day_of_month_or_day_of_week() {
  let seconds = 1_709_210_096;
  assert!(is_match("34 12 1 * THU", seconds));
  assert!(!is_match("34 12 1 * *", seconds));
  assert!(!is_match("34 12 1 * FRI", seconds));
}

#[test]
fn field_count() {
  assert!(std::matches!(
    Schedule::parse("* * * *"),
    Err(CronError::FieldCount(4))
  ));
}

#[test]
fn invalid_fields() {
  for expression in [
    "60 * * * *",
    "*/0 * * * *",
    "5-1 * * * *",
    "* * * * FUN",
    "* * * JAN-FOO *",
    "1,,2 * * * *",
    "* * 0 * *",
    "5/2 * * * *",
    "MON * * * *",
  ] {
    assert!(
      std::matches!(
        Schedule::parse(expression),
        Err(CronError::InvalidField { .. })
      ),
      "{expression}"
    );
  }
}
