#![cfg(not(target_os = "uefi"))]

pub mod security {
    pub mod storage_authority {
        include!("../src/security/storage_authority.rs");
    }
}

use security::storage_authority::{
    AuthenticatedStorageContext, AuthorityState, CseStorageAuthorityGate, StorageAuthorityError,
    TrustedBootHandoffToken, REQUIRED_ARMED_AUTHENTICATION_FLAGS,
    TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED, TUFF_HANDOFF_FLAG_TUFFKEY_LOADED,
};

#[test]
fn auth_case_01_zero_flags_fails_closed_inert() {
    let state = CseStorageAuthorityGate::evaluate_state(0);
    assert_eq!(state, AuthorityState::Inert);

    let auth = CseStorageAuthorityGate::authorize_cse_storage(0);
    assert_eq!(auth, Err(StorageAuthorityError::MissingUsbKey));
}

#[test]
fn auth_case_02_missing_key_bundle_match_fails_closed() {
    let flags = TUFF_HANDOFF_FLAG_TUFFKEY_LOADED;
    let state = CseStorageAuthorityGate::evaluate_state(flags);
    assert_eq!(state, AuthorityState::Inert);

    let auth = CseStorageAuthorityGate::authorize_cse_storage(flags);
    assert_eq!(auth, Err(StorageAuthorityError::KeyBundleMismatch));
}

#[test]
fn auth_case_03_missing_key_triplet_fails_closed() {
    let flags = TUFF_HANDOFF_FLAG_TUFFKEY_LOADED | TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED;
    let state = CseStorageAuthorityGate::evaluate_state(flags);
    assert_eq!(state, AuthorityState::Inert);

    let auth = CseStorageAuthorityGate::authorize_cse_storage(flags);
    assert_eq!(auth, Err(StorageAuthorityError::KeyTripletUnverified));
}

#[test]
fn auth_case_04_full_authenticated_flags_enters_armed_state() {
    let flags = REQUIRED_ARMED_AUTHENTICATION_FLAGS;
    let state = CseStorageAuthorityGate::evaluate_state(flags);
    assert_eq!(state, AuthorityState::Armed);

    let auth = CseStorageAuthorityGate::authorize_cse_storage(flags);
    assert_eq!(auth, Ok(()));
}

#[test]
fn auth_case_05_defect_d3_test_armed_context_restricted_and_works_in_tests() {
    let ctx = AuthenticatedStorageContext::test_armed();
    assert!(ctx.is_armed());
    assert_eq!(ctx.state(), AuthorityState::Armed);
    assert_eq!(ctx.verified_flags(), REQUIRED_ARMED_AUTHENTICATION_FLAGS);
}

#[test]
fn auth_case_06_defect_d4_trusted_token_required_for_handoff_context() {
    let token_inert = TrustedBootHandoffToken::for_test(0);
    let ctx_inert = AuthenticatedStorageContext::from_handoff_flags(token_inert);
    assert!(!ctx_inert.is_armed());
    assert_eq!(ctx_inert.state(), AuthorityState::Inert);

    let token_armed = TrustedBootHandoffToken::for_test(REQUIRED_ARMED_AUTHENTICATION_FLAGS);
    let ctx_armed = AuthenticatedStorageContext::from_handoff_flags(token_armed);
    assert!(ctx_armed.is_armed());
    assert_eq!(ctx_armed.state(), AuthorityState::Armed);
}
