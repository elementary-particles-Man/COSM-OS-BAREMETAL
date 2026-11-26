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
}
