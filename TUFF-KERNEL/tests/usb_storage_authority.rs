#![cfg(not(target_os = "uefi"))]

pub mod security {
    pub mod storage_authority {
        include!("../src/security/storage_authority.rs");
    }
}

use security::storage_authority::{
    AuthorityState, CseStorageAuthorityGate, StorageAuthorityError,
    REQUIRED_ARMED_AUTHENTICATION_FLAGS, TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED,
    TUFF_HANDOFF_FLAG_KEY_TRIPLET_VERIFIED, TUFF_HANDOFF_FLAG_TUFFKEY_LOADED,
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
