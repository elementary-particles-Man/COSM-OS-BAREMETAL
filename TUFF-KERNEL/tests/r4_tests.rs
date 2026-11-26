#![cfg(not(target_os = "uefi"))]

#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {};
}

#[path = "../src/security/storage_authority.rs"]
mod storage_authority;

#[path = "../src/boot/boot_info.rs"]
mod boot_info;

#[path = "../src/memory/region_allocator.rs"]
mod region_allocator;

#[cfg(test)]
mod tests {
    use super::storage_authority::{
        AuthorityState, AuthenticatedStorageContext, CseStorageAuthorityGate,
        StorageAuthorityError, TrustedBootHandoffToken,
        REQUIRED_ARMED_AUTHENTICATION_FLAGS, TUFF_HANDOFF_FLAG_TUFFKEY_LOADED,
        TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED, TUFF_HANDOFF_FLAG_KEY_TRIPLET_VERIFIED,
    };
    use super::boot_info::{
        BootInfo, BOOT_HANDOFF_REQUIRED_FLAGS, BOOT_HANDOFF_FLAG_EXIT_BOOT_SERVICES,
        BOOT_HANDOFF_FLAG_MEMORY_MAP_CAPTURED,
    };
    use super::region_allocator::{RegionAllocator, PAGE_SIZE};

    #[test]
    fn test_structural_bootinfo_flags_do_not_establish_armed_authority() {
        // Structural flags (EBS + Memory Map Captured) must evaluate to INERT authority
        let token = TrustedBootHandoffToken::for_test(BOOT_HANDOFF_REQUIRED_FLAGS);
        let ctx = AuthenticatedStorageContext::from_handoff_flags(token);
        assert_eq!(ctx.state(), AuthorityState::Inert);
        assert!(!ctx.is_armed());

        // Attempting to authorize CSE storage with structural flags must fail closed
        let res = CseStorageAuthorityGate::authorize_cse_storage(BOOT_HANDOFF_REQUIRED_FLAGS);
        assert!(res.is_err());
    }

    #[test]
    fn test_partial_and_dummy_authentication_fails_closed() {
        // Missing key triplet flag
        let partial_flags = TUFF_HANDOFF_FLAG_TUFFKEY_LOADED | TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED;
        let token = TrustedBootHandoffToken::for_test(partial_flags);
        let ctx = AuthenticatedStorageContext::from_handoff_flags(token);
        assert_eq!(ctx.state(), AuthorityState::Inert);
        assert!(!ctx.is_armed());
        assert_eq!(
            CseStorageAuthorityGate::authorize_cse_storage(partial_flags),
            Err(StorageAuthorityError::KeyTripletUnverified)
        );

        // Dummy / Zero flags
        let zero_token = TrustedBootHandoffToken::for_test(0);
        let zero_ctx = AuthenticatedStorageContext::from_handoff_flags(zero_token);
        assert_eq!(zero_ctx.state(), AuthorityState::Inert);
        assert!(!zero_ctx.is_armed());
        assert_eq!(
            CseStorageAuthorityGate::authorize_cse_storage(0),
            Err(StorageAuthorityError::MissingUsbKey)
        );

        // Full armed flags
        let armed_token = TrustedBootHandoffToken::for_test(REQUIRED_ARMED_AUTHENTICATION_FLAGS);
        let armed_ctx = AuthenticatedStorageContext::from_handoff_flags(armed_token);
        assert_eq!(armed_ctx.state(), AuthorityState::Armed);
        assert!(armed_ctx.is_armed());
        assert!(CseStorageAuthorityGate::authorize_cse_storage(REQUIRED_ARMED_AUTHENTICATION_FLAGS).is_ok());
    }

    #[test]
    fn test_allocator_forward_advancement_on_region_depletion() {
        let mut alloc = RegionAllocator::empty();
        let regions = [(10, 13), (20, 23), (30, 33)];
        alloc.init_from_ranges(regions.into_iter(), 100, 101).unwrap();

        assert_eq!(alloc.active_cursor, 0);

        // Allocate all frames from region 0
        assert_eq!(alloc.allocate_frame(), Some(10 * PAGE_SIZE));
        assert_eq!(alloc.active_cursor, 0);
        assert_eq!(alloc.allocate_frame(), Some(11 * PAGE_SIZE));
        assert_eq!(alloc.active_cursor, 0);
        assert_eq!(alloc.allocate_frame(), Some(12 * PAGE_SIZE));
        // On depleting 12 (new_next_free == 13 == end_frame), cursor advances to 1
        assert_eq!(alloc.active_cursor, 1);

        // Allocate from region 1
        assert_eq!(alloc.allocate_frame(), Some(20 * PAGE_SIZE));
        assert_eq!(alloc.active_cursor, 1);
        assert_eq!(alloc.allocate_frame(), Some(21 * PAGE_SIZE));
        assert_eq!(alloc.allocate_frame(), Some(22 * PAGE_SIZE));
        // Cursor advances to 2
        assert_eq!(alloc.active_cursor, 2);

        // Allocate from region 2
        assert_eq!(alloc.allocate_frame(), Some(30 * PAGE_SIZE));
        assert_eq!(alloc.active_cursor, 2);
    }

    #[test]
    fn test_uefi_authentication_provenance_flag_producer() {
        // Function representing UEFI main.rs flag producer logic:
        fn produce_uefi_handoff_flags(
            tuffkey_present: bool,
            human_authenticated: bool,
            bundle_verified: bool,
        ) -> u64 {
            let auth_result = if tuffkey_present {
                if !human_authenticated {
                    None
                } else if bundle_verified {
                    Some(())
                } else {
                    None
                }
            } else {
                None
            };
            if auth_result.is_some() {
                REQUIRED_ARMED_AUTHENTICATION_FLAGS
            } else {
                0
            }
        }

        // Case 1: Missing USB key -> flags = 0 -> Inert
        let flags_missing_usb = produce_uefi_handoff_flags(false, false, false);
        assert_eq!(flags_missing_usb, 0);
        let ctx = AuthenticatedStorageContext::from_handoff_flags(TrustedBootHandoffToken::for_test(flags_missing_usb));
        assert_eq!(ctx.state(), AuthorityState::Inert);

        // Case 2: USB key present, but PIN failed -> flags = 0 -> Inert
        let flags_failed_pin = produce_uefi_handoff_flags(true, false, true);
        assert_eq!(flags_failed_pin, 0);
        let ctx = AuthenticatedStorageContext::from_handoff_flags(TrustedBootHandoffToken::for_test(flags_failed_pin));
        assert_eq!(ctx.state(), AuthorityState::Inert);

        // Case 3: USB key present, PIN passed, but bundle/KEC verification failed -> flags = 0 -> Inert
        let flags_failed_bundle = produce_uefi_handoff_flags(true, true, false);
        assert_eq!(flags_failed_bundle, 0);
        let ctx = AuthenticatedStorageContext::from_handoff_flags(TrustedBootHandoffToken::for_test(flags_failed_bundle));
        assert_eq!(ctx.state(), AuthorityState::Inert);

        // Case 4: Complete verified authentication -> flags = REQUIRED_ARMED_AUTHENTICATION_FLAGS -> Armed
        let flags_verified = produce_uefi_handoff_flags(true, true, true);
        assert_eq!(flags_verified, REQUIRED_ARMED_AUTHENTICATION_FLAGS);
        let ctx = AuthenticatedStorageContext::from_handoff_flags(TrustedBootHandoffToken::for_test(flags_verified));
        assert_eq!(ctx.state(), AuthorityState::Armed);
        assert!(ctx.is_armed());
    }
}
