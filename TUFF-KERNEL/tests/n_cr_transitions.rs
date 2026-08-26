#![cfg(not(target_os = "uefi"))]

extern crate alloc;

pub mod storage {
    pub mod n_state {
        include!("../src/storage/n_state.rs");
    }
    pub mod resource_glob {
        include!("../src/storage/resource_glob.rs");
    }
    pub mod n_cr {
        include!("../src/storage/n_cr.rs");
    }
}

use std::cell::Cell;

use storage::n_cr::{
    execute_single_resource_cr, resolve_cr_targets, NCrAuthorityResolver, NCrDecision,
    NCrExecutionError, NCrOperation, NCrTargetError, NCrTargetResolver,
};
use storage::n_state::{NCrPolicy, NFactor, NState, NStateBackend, PendingMax};
use storage::resource_glob::GlobPattern;

fn policy(max: u8) -> NCrPolicy {
    NCrPolicy {
        factor: NFactor::N1,
        pending_max: PendingMax::new(max).unwrap(),
    }
}

fn state_with_pending(committed: u32, pending: &[u32]) -> NState<u32> {
    let mut state = NState::new(committed);
    for value in pending {
        assert_eq!(
            state.append_verified_pending(*value, policy(5)),
            Ok(storage::n_state::NAppendOutcome::Appended)
        );
    }
    state
}

struct FakeSubject;

struct FakeAuthority {
    result: Result<bool, &'static str>,
    calls: Cell<usize>,
}

impl NCrAuthorityResolver<FakeSubject, u32> for FakeAuthority {
    type Error = &'static str;

    fn has_resource_admin_11(
        &self,
        _subject: &FakeSubject,
        _resource_key: &u32,
    ) -> Result<bool, Self::Error> {
        self.calls.set(self.calls.get() + 1);
        self.result
    }
}

struct FakeBackend {
    states: Vec<(u32, NState<u32>)>,
    load_calls: Cell<usize>,
    store_calls: usize,
    load_error: bool,
    store_error: bool,
}

impl FakeBackend {
    fn state(&self, key: u32) -> &NState<u32> {
        &self
            .states
            .iter()
            .find(|(stored_key, _)| *stored_key == key)
            .unwrap()
            .1
    }
}

impl NStateBackend<u32, u32> for FakeBackend {
    type Error = &'static str;

    fn load_state(&self, key: &u32) -> Result<NState<u32>, Self::Error> {
        self.load_calls.set(self.load_calls.get() + 1);
        if self.load_error {
            return Err("load");
        }
        Ok(self.state(*key).clone())
    }

    fn store_state(&mut self, key: &u32, state: &NState<u32>) -> Result<(), Self::Error> {
        self.store_calls += 1;
        if self.store_error {
            return Err("store");
        }
        self.states
            .iter_mut()
            .find(|(stored_key, _)| *stored_key == *key)
            .unwrap()
            .1 = state.clone();
        Ok(())
    }
}

struct FakeTargetResolver {
    visible: Vec<(&'static str, u32)>,
    calls: Cell<usize>,
}

impl NCrTargetResolver<FakeSubject, u32> for FakeTargetResolver {
    type Error = &'static str;

    fn resolve_visible_targets(
        &self,
        _subject: &FakeSubject,
        pattern: &GlobPattern,
    ) -> Result<Vec<u32>, Self::Error> {
        self.calls.set(self.calls.get() + 1);
        Ok(self
            .visible
            .iter()
            .filter(|(path, _)| pattern.matches(path))
            .map(|(_, key)| *key)
            .collect())
    }
}

fn backend_for(state: NState<u32>) -> FakeBackend {
    FakeBackend {
        states: vec![(1, state)],
        load_calls: Cell::new(0),
        store_calls: 0,
        load_error: false,
        store_error: false,
    }
}

#[test]
fn commit_promotes_latest_pending_and_returns_old_values() {
    let subject = FakeSubject;
    let authority = FakeAuthority {
        result: Ok(true),
        calls: Cell::new(0),
    };
    let mut backend = backend_for(state_with_pending(100, &[1, 2, 3]));

    let result = execute_single_resource_cr(
        &subject,
        &1,
        policy(5),
        NCrOperation::Commit,
        &authority,
        &mut backend,
    );

    assert_eq!(
        result,
        Ok(NCrDecision::Applied {
            reclaim_candidates: vec![1, 2, 100]
        })
    );
    assert_eq!(backend.state(1).committed(), &3);
    assert!(backend.state(1).pending().is_empty());
    assert_eq!(authority.calls.get(), 1);
    assert_eq!(backend.load_calls.get(), 1);
    assert_eq!(backend.store_calls, 1);
}

#[test]
fn reject_preserves_committed_and_returns_all_pending() {
    let subject = FakeSubject;
    let authority = FakeAuthority {
        result: Ok(true),
        calls: Cell::new(0),
    };
    let mut backend = backend_for(state_with_pending(100, &[1, 2, 3]));

    let result = execute_single_resource_cr(
        &subject,
        &1,
        policy(5),
        NCrOperation::Reject,
        &authority,
        &mut backend,
    );

    assert_eq!(
        result,
        Ok(NCrDecision::Applied {
            reclaim_candidates: vec![1, 2, 3]
        })
    );
    assert_eq!(backend.state(1).committed(), &100);
    assert!(backend.state(1).pending().is_empty());
    assert_eq!(authority.calls.get(), 1);
    assert_eq!(backend.store_calls, 1);
}

#[test]
fn no_pending_does_not_store_for_commit_or_reject() {
    for operation in [NCrOperation::Commit, NCrOperation::Reject] {
        let subject = FakeSubject;
        let authority = FakeAuthority {
            result: Ok(true),
            calls: Cell::new(0),
        };
        let mut backend = backend_for(NState::new(100));

        assert_eq!(
            execute_single_resource_cr(
                &subject,
                &1,
                policy(5),
                operation,
                &authority,
                &mut backend,
            ),
            Ok(NCrDecision::NoPending)
        );
        assert_eq!(backend.store_calls, 0);
    }
}

#[test]
fn authority_denial_and_error_do_not_load_or_store() {
    let subject = FakeSubject;
    for result in [Ok(false), Err("authority")] {
        let authority = FakeAuthority {
            result,
            calls: Cell::new(0),
        };
        let mut backend = backend_for(NState::new(100));
        let outcome = execute_single_resource_cr(
            &subject,
            &1,
            policy(5),
            NCrOperation::Commit,
            &authority,
            &mut backend,
        );
        if result == Ok(false) {
            assert_eq!(outcome, Ok(NCrDecision::NotAuthorized));
        } else {
            assert_eq!(outcome, Err(NCrExecutionError::Authority("authority")));
        }
        assert_eq!(backend.load_calls.get(), 0);
        assert_eq!(backend.store_calls, 0);
    }
}

#[test]
fn load_state_and_transition_fail_before_store() {
    let subject = FakeSubject;
    let authority = FakeAuthority {
        result: Ok(true),
        calls: Cell::new(0),
    };
    let mut load_backend = backend_for(state_with_pending(100, &[1]));
    load_backend.load_error = true;
    assert_eq!(
        execute_single_resource_cr(
            &subject,
            &1,
            policy(5),
            NCrOperation::Commit,
            &authority,
            &mut load_backend,
        ),
        Err(NCrExecutionError::Load("load"))
    );
    assert_eq!(load_backend.store_calls, 0);

    let mut corrupt_backend = backend_for(state_with_pending(100, &[1, 2]));
    assert_eq!(
        execute_single_resource_cr(
            &subject,
            &1,
            policy(1),
            NCrOperation::Commit,
            &authority,
            &mut corrupt_backend,
        ),
        Err(NCrExecutionError::State(
            storage::n_state::NStateError::StateCorrupt
        ))
    );
    assert_eq!(corrupt_backend.store_calls, 0);
}

#[test]
fn store_error_does_not_return_applied() {
    let subject = FakeSubject;
    let authority = FakeAuthority {
        result: Ok(true),
        calls: Cell::new(0),
    };
    let mut backend = backend_for(state_with_pending(100, &[1]));
    backend.store_error = true;

    assert_eq!(
        execute_single_resource_cr(
            &subject,
            &1,
            policy(5),
            NCrOperation::Reject,
            &authority,
            &mut backend,
        ),
        Err(NCrExecutionError::Store("store"))
    );
}

#[test]
fn resource_states_are_independent() {
    let subject = FakeSubject;
    let authority = FakeAuthority {
        result: Ok(true),
        calls: Cell::new(0),
    };
    let mut backend = FakeBackend {
        states: vec![
            (1, state_with_pending(10, &[11])),
            (2, state_with_pending(20, &[21])),
        ],
        load_calls: Cell::new(0),
        store_calls: 0,
        load_error: false,
        store_error: false,
    };

    assert!(matches!(
        execute_single_resource_cr(
            &subject,
            &1,
            policy(5),
            NCrOperation::Commit,
            &authority,
            &mut backend,
        ),
        Ok(NCrDecision::Applied { .. })
    ));
    assert_eq!(backend.state(1).committed(), &11);
    assert_eq!(backend.state(2).committed(), &20);
    assert_eq!(backend.state(2).pending(), &[21]);
}

#[test]
fn target_resolution_is_visible_and_separate_from_cr_execution() {
    let subject = FakeSubject;
    let resolver = FakeTargetResolver {
        visible: vec![
            ("/secure/a.txt", 1),
            ("/secure/b.txt", 2),
            ("/secure/sub/c.txt", 3),
            ("/project/result.txt", 4),
            ("/project/a/b/result.bin", 5),
        ],
        calls: Cell::new(0),
    };

    assert_eq!(
        resolve_cr_targets(&subject, "/secure/*", &resolver).unwrap(),
        vec![1, 2]
    );
    assert_eq!(
        resolve_cr_targets(&subject, "/project/**/result.*", &resolver).unwrap(),
        vec![4, 5]
    );
    assert_eq!(
        resolve_cr_targets(&subject, "/none/*", &resolver).unwrap(),
        Vec::<u32>::new()
    );
    assert_eq!(resolver.calls.get(), 3);
}

#[test]
fn invalid_glob_does_not_call_target_resolver() {
    let subject = FakeSubject;
    let resolver = FakeTargetResolver {
        visible: vec![("/secure/a.txt", 1)],
        calls: Cell::new(0),
    };

    assert_eq!(
        resolve_cr_targets(&subject, "/secure/[", &resolver),
        Err(NCrTargetError::Pattern(
            storage::resource_glob::GlobError::UnterminatedClass
        ))
    );
    assert_eq!(resolver.calls.get(), 0);
}
