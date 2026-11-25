/// USB Key Authentication and CSE Storage Authority Boundary.
///
/// In TUFF-OS architecture, Native Kernel inherits authority exclusively from the
/// UEFI Bootloader handoff block (`TuffHandoffBlockV1` / `BootInfo`).
///
/// If USB key authentication fails or is absent at boot:
/// - The system enters fail-closed INERT state.
/// - In INERT state, no cryptographic master keys (MK, TK, PK) are derived or available.
/// - Storage Effective MK derivation and encrypted 3N dispatch are rejected.
///
/// If and only if the verified USB authentication flags are present:
/// - The system enters ARMED state.
/// - CSE storage providers can derive per-LBA storage keys.

pub const TUFF_HANDOFF_FLAG_TUFFKEY_LOADED: u64 = 1 << 0;
pub const TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED: u64 = 1 << 1;
pub const TUFF_HANDOFF_FLAG_GENESIS_CHECKSUM_VERIFIED: u64 = 1 << 2;
pub const TUFF_HANDOFF_FLAG_KEC_SELF_VERIFIED: u64 = 1 << 3;
pub const TUFF_HANDOFF_FLAG_TK_PK_UNWRAP_VERIFIED: u64 = 1 << 4;
pub const TUFF_HANDOFF_FLAG_OWNER_RETRIEVAL_VERIFIED: u64 = 1 << 5;
pub const TUFF_HANDOFF_FLAG_KEY_TRIPLET_VERIFIED: u64 = 1 << 6;

/// Mandatory flags required to establish an Armed CSE storage authority.
pub const REQUIRED_ARMED_AUTHENTICATION_FLAGS: u64 =
    TUFF_HANDOFF_FLAG_TUFFKEY_LOADED
        | TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED
        | TUFF_HANDOFF_FLAG_KEY_TRIPLET_VERIFIED;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityState {
    /// Dev/unauthenticated boot without verified USB token.
    /// Fails closed: no CSE crypto operations permitted.
    Inert,
    /// Authenticated boot with verified USB token and key triplet.
    /// Fully armed: CSE storage crypto permitted.
    Armed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageAuthorityError {
    InertRejection,
    MissingUsbKey,
    KeyBundleMismatch,
    KeyTripletUnverified,
}

/// Dedicated token witnessing trusted bootloader provenance.
/// This prevents arbitrary caller-constructed flags from asserting Armed authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustedBootHandoffToken {
    validated_handoff_flags: u64,
}

impl TrustedBootHandoffToken {
    /// Internal constructor accessible only to trusted kernel boot paths.
    /// The token is permanently bound to the exact flags validated during boot initialization.
    pub(crate) const fn from_boot_services(handoff_flags: u64) -> Self {
        Self {
            validated_handoff_flags: handoff_flags,
        }
    }

    /// Construct a token for test builds.
    #[cfg(test)]
    pub fn for_test(handoff_flags: u64) -> Self {
        Self {
            validated_handoff_flags: handoff_flags,
        }
    }

    pub const fn flags(&self) -> u64 {
        self.validated_handoff_flags
    }
}

/// Typed authentication context representing evaluated USB authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthenticatedStorageContext {
    state: AuthorityState,
    verified_flags: u64,
}

impl AuthenticatedStorageContext {
    /// Creates an Inert (unauthenticated) context.
    pub const fn inert() -> Self {
        Self {
            state: AuthorityState::Inert,
            verified_flags: 0,
        }
    }

    /// Evaluates handoff flags to create an authenticated context.
    /// Requires a `TrustedBootHandoffToken` and evaluates the exact flags bound within the token,
    /// completely preventing arbitrary or unrelated caller-supplied flags from asserting Armed authority.
    pub fn from_handoff_flags(token: TrustedBootHandoffToken) -> Self {
        let flags = token.flags();
        let state = CseStorageAuthorityGate::evaluate_state(flags);
        Self {
            state,
            verified_flags: flags,
        }
    }

    /// HOST_TEST_ONLY: Creates an explicitly armed context for mock provider verification.
    /// Strictly restricted to test builds; absent from native production builds.
    #[cfg(test)]
    pub fn test_armed() -> Self {
        Self {
            state: AuthorityState::Armed,
            verified_flags: REQUIRED_ARMED_AUTHENTICATION_FLAGS,
        }
    }

    pub const fn is_armed(&self) -> bool {
        matches!(self.state, AuthorityState::Armed)
    }

    pub const fn state(&self) -> AuthorityState {
        self.state
    }

    pub const fn verified_flags(&self) -> u64 {
        self.verified_flags
    }
}

pub struct CseStorageAuthorityGate;

impl CseStorageAuthorityGate {
    /// Evaluates the handoff flags to determine authority state.
    pub fn evaluate_state(handoff_flags: u64) -> AuthorityState {
        if (handoff_flags & REQUIRED_ARMED_AUTHENTICATION_FLAGS) == REQUIRED_ARMED_AUTHENTICATION_FLAGS {
            AuthorityState::Armed
        } else {
            AuthorityState::Inert
        }
    }

    /// Asserts that the system is in the Armed state before allowing CSE key derivation.
    /// Returns Ok(()) if armed, or Err(StorageAuthorityError) if inert.
    pub fn authorize_cse_storage(handoff_flags: u64) -> Result<(), StorageAuthorityError> {
        if (handoff_flags & TUFF_HANDOFF_FLAG_TUFFKEY_LOADED) == 0 {
            return Err(StorageAuthorityError::MissingUsbKey);
        }
        if (handoff_flags & TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED) == 0 {
            return Err(StorageAuthorityError::KeyBundleMismatch);
        }
        if (handoff_flags & TUFF_HANDOFF_FLAG_KEY_TRIPLET_VERIFIED) == 0 {
            return Err(StorageAuthorityError::KeyTripletUnverified);
        }
        Ok(())
    }
}
