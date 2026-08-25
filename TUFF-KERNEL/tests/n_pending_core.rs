#![cfg(not(target_os = "uefi"))]

extern crate alloc;

#[path = "../src/storage/n_state.rs"]
mod n_state;

use n_state::{NAppendOutcome, NCrPolicy, NFactor, NState, NWriteAdmission, PendingMax};

fn policy(max: u8) -> NCrPolicy {
    NCrPolicy {
        factor: NFactor::N1,
        pending_max: PendingMax::new(max).unwrap(),
    }
}

#[test]
fn pending_max_accepts_one_and_five() {
    assert_eq!(PendingMax::new(1).unwrap().get(), 1);
    assert_eq!(PendingMax::new(5).unwrap().get(), 5);
}

#[test]
fn pending_max_rejects_zero_and_six() {
    assert!(PendingMax::new(0).is_err());
    assert!(PendingMax::new(6).is_err());
}

#[test]
fn n_factors_are_constructible() {
    let _ = [NFactor::N1, NFactor::N2, NFactor::N3];
}

#[test]
fn new_state_keeps_committed_old_separate_from_pending() {
    let state = NState::new(42_u8);

    assert_eq!(state.committed(), &42);
    assert_eq!(state.pending_count(), 0);
    assert!(state.pending().is_empty());
}

#[test]
fn maxn_five_allows_p1_through_p5_then_requires_cr() {
    let mut state = NState::new(99_u8);
    let policy = policy(5);

    for candidate in 1..=5 {
        assert_eq!(
            state.append_verified_pending(candidate, policy),
            Ok(NAppendOutcome::Appended)
        );
    }
    assert_eq!(state.pending(), &[1, 2, 3, 4, 5]);
    assert_eq!(state.pending_count(), 5);
    assert_eq!(state.committed(), &99);
    assert_eq!(
        state.write_admission(policy),
        Ok(NWriteAdmission::CrRequired)
    );

    let before = state.clone();
    assert_eq!(
        state.append_verified_pending(6, policy),
        Ok(NAppendOutcome::CrRequired)
    );
    assert_eq!(state, before);
}

#[test]
fn maxn_three_requires_cr_after_p3() {
    let mut state = NState::new(7_u8);
    let policy = policy(3);

    for candidate in 1..=3 {
        assert_eq!(
            state.append_verified_pending(candidate, policy),
            Ok(NAppendOutcome::Appended)
        );
    }
    assert_eq!(
        state.write_admission(policy),
        Ok(NWriteAdmission::CrRequired)
    );
}

#[test]
fn resource_states_are_independent() {
    let mut resource_a = NState::new(10_u8);
    let mut resource_b = NState::new(20_u8);
    let policy = policy(5);

    for candidate in 1..=5 {
        assert_eq!(
            resource_a.append_verified_pending(candidate, policy),
            Ok(NAppendOutcome::Appended)
        );
    }
    assert_eq!(
        resource_a.write_admission(policy),
        Ok(NWriteAdmission::CrRequired)
    );
    assert_eq!(
        resource_b.append_verified_pending(1, policy),
        Ok(NAppendOutcome::Appended)
    );
    assert_eq!(resource_b.pending(), &[1]);
    assert_eq!(resource_a.pending_count(), 5);
}
