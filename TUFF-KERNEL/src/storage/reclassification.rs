//! Reclassification is coordinated by BindingTable::reclassify.
//! This module names the logical contract without selecting the reserved
//! physical revoke-barrier mechanism (R-02).

pub const RECLASSIFICATION_REQUIRES_ATOMIC_BINDING_MIGRATION: bool = true;
