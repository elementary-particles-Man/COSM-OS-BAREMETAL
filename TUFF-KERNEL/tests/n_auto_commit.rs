#![cfg(not(target_os = "uefi"))]

extern crate alloc;

pub mod storage {
    pub mod n_state {
        include!("../src/storage/n_state.rs");
    }
    pub mod n_auto_commit {
        include!("../src/storage/n_auto_commit.rs");
    }
}

use std::cell::Cell;

use storage::n_auto_commit::{
    execute_verified_auto_commit, NAutoCommitDecision, NAutoCommitExecutionError, NAutoCommitPolicy,
};
use storage::n_state::{NFactor, NState, NStateBackend};

struct FakeBackend {
    state: NState<u32>,
    load_calls: Cell<usize>,
    store_calls: Cell<usize>,
    load_error: bool,
    store_error: bool,
}

impl NStateBackend<u64, u32> for FakeBackend {
    type Error = &'static str;

    fn load_state(&self, _key: &u64) -> Result<NState<u32>, Self::Error> {
        self.load_calls.set(self.load_calls.get() + 1);
        if self.load_error {
            Err("load")
        } else {
            Ok(self.state.clone())
        }
    }

    fn store_state(&mut self, _key: &u64, state: &NState<u32>) -> Result<(), Self::Error> {
        self.store_calls.set(self.store_calls.get() + 1);
        if self.store_error {
            Err("store")
        } else {
            self.state = state.clone();
            Ok(())
        }
    }
}

fn backend(state: NState<u32>) -> FakeBackend {
    FakeBackend {
        state,
        load_calls: Cell::new(0),
        store_calls: Cell::new(0),
        load_error: false,
        store_error: false,
    }
}

fn policy(factor: NFactor) -> NAutoCommitPolicy {
    NAutoCommitPolicy { factor }
}

#[test]
fn success_auto_commits_verified_new_and_returns_old() {
    let mut backend = backend(NState::new(100));
    let prepare_calls = Cell::new(0);

    let result = execute_verified_auto_commit(&42, policy(NFactor::N1), &mut backend, |given| {
        assert_eq!(given.factor, NFactor::N1);
        prepare_calls.set(prepare_calls.get() + 1);
        Ok::<u32, &'static str>(200)
    });

    assert_eq!(
        result,
        Ok(NAutoCommitDecision::Committed { reclaim_old: 100 })
    );
    assert_eq!(backend.state.committed(), &200);
    assert!(backend.state.pending().is_empty());
    assert_eq!(backend.load_calls.get(), 1);
    assert_eq!(prepare_calls.get(), 1);
    assert_eq!(backend.store_calls.get(), 1);
}

#[test]
fn successive_auto_commits_never_accumulate_pending() {
    let mut backend = backend(NState::new(100));

    assert_eq!(
        execute_verified_auto_commit(&42, policy(NFactor::N2), &mut backend, |_| {
            Ok::<u32, &'static str>(200)
        }),
        Ok(NAutoCommitDecision::Committed { reclaim_old: 100 })
    );
    assert_eq!(backend.state.pending_count(), 0);
    assert_eq!(
        execute_verified_auto_commit(&42, policy(NFactor::N3), &mut backend, |_| {
            Ok::<u32, &'static str>(300)
        }),
        Ok(NAutoCommitDecision::Committed { reclaim_old: 200 })
    );
    assert_eq!(backend.state.committed(), &300);
    assert_eq!(backend.state.pending_count(), 0);
}

#[test]
fn load_failure_does_not_prepare_or_store() {
    let mut backend = backend(NState::new(100));
    backend.load_error = true;
    let prepare_calls = Cell::new(0);

    assert_eq!(
        execute_verified_auto_commit(&42, policy(NFactor::N1), &mut backend, |_| {
            prepare_calls.set(prepare_calls.get() + 1);
            Ok::<u32, &'static str>(200)
        }),
        Err(NAutoCommitExecutionError::Load("load"))
    );
    assert_eq!(prepare_calls.get(), 0);
    assert_eq!(backend.store_calls.get(), 0);
}

#[test]
fn pending_state_conflict_fails_closed_before_prepare() {
    let mut state = NState::new(100);
    state
        .append_verified_pending(
            150,
            storage::n_state::NCrPolicy {
                factor: NFactor::N1,
                pending_max: storage::n_state::PendingMax::new(5).unwrap(),
            },
        )
        .unwrap();
    let mut backend = backend(state.clone());
    let prepare_calls = Cell::new(0);

    assert_eq!(
        execute_verified_auto_commit(&42, policy(NFactor::N1), &mut backend, |_| {
            prepare_calls.set(prepare_calls.get() + 1);
            Ok::<u32, &'static str>(200)
        }),
        Err(NAutoCommitExecutionError::State(
            storage::n_state::NStateError::StateCorrupt
        ))
    );
    assert_eq!(prepare_calls.get(), 0);
    assert_eq!(backend.store_calls.get(), 0);
    assert_eq!(backend.state, state);
}

#[test]
fn prepare_failure_preserves_old() {
    let mut backend = backend(NState::new(100));

    assert_eq!(
        execute_verified_auto_commit(&42, policy(NFactor::N1), &mut backend, |_| {
            Err::<u32, &'static str>("prepare")
        }),
        Err(NAutoCommitExecutionError::Prepare("prepare"))
    );
    assert_eq!(backend.state.committed(), &100);
    assert!(backend.state.pending().is_empty());
    assert_eq!(backend.store_calls.get(), 0);
}

#[test]
fn store_failure_preserves_persistent_old_and_returns_new_candidate() {
    let mut backend = backend(NState::new(100));
    backend.store_error = true;

    assert_eq!(
        execute_verified_auto_commit(&42, policy(NFactor::N1), &mut backend, |_| {
            Ok::<u32, &'static str>(200)
        }),
        Err(NAutoCommitExecutionError::Store {
            error: "store",
            candidate: 200,
        })
    );
    assert_eq!(backend.state.committed(), &100);
    assert!(backend.state.pending().is_empty());
    assert_eq!(backend.store_calls.get(), 1);
}

#[test]
fn policy_factor_is_forwarded_unchanged_to_prepare() {
    let mut backend = backend(NState::new(100));
    for factor in [NFactor::N1, NFactor::N2, NFactor::N3] {
        let observed = Cell::new(None);
        assert!(
            execute_verified_auto_commit(&42, policy(factor), &mut backend, |given| {
                observed.set(Some(given.factor));
                Ok::<u32, &'static str>(given.factor as u32 + 200)
            })
            .is_ok()
        );
        assert_eq!(observed.get(), Some(factor));
        assert_eq!(backend.state.pending_count(), 0);
    }
}
