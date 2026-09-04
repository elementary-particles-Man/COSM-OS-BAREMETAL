#[path = "../src/task/timer_policy.rs"]
mod timer_policy;

use timer_policy::{deadline_from, is_due};

#[test]
fn deadline_rejects_zero_delta() {
    assert_eq!(deadline_from(10, 0), Err("sleep duration must be non-zero"));
}

#[test]
fn deadline_adds_delta() {
    assert_eq!(deadline_from(10, 5), Ok(15));
}

#[test]
fn deadline_rejects_u64_overflow() {
    assert_eq!(deadline_from(u64::MAX, 1), Err("sleep deadline overflow"));
}

#[test]
fn is_due_is_false_before_deadline() {
    assert!(!is_due(14, 15));
}

#[test]
fn is_due_is_true_at_deadline() {
    assert!(is_due(15, 15));
}

#[test]
fn is_due_is_true_after_deadline() {
    assert!(is_due(16, 15));
}
