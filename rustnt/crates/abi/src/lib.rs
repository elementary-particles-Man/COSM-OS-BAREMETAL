#![no_std]
extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub type NtStatus = i32;

pub const STATUS_SUCCESS: NtStatus = 0;
pub const STATUS_WAIT_0: NtStatus = 0;
pub const STATUS_ABANDONED_WAIT_0: NtStatus = 0x0000_0080;
pub const STATUS_USER_APC: NtStatus = 0x0000_00C0;
pub const STATUS_TIMEOUT: NtStatus = 0x0000_0102;
pub const STATUS_PENDING: NtStatus = 0x0000_0103;
pub const STATUS_INVALID_HANDLE: NtStatus = 0xC000_0008u32 as i32;
pub const STATUS_ACCESS_VIOLATION: NtStatus = 0xC000_0005u32 as i32;
pub const STATUS_INVALID_PARAMETER: NtStatus = 0xC000_000Du32 as i32;
pub const STATUS_INVALID_SYSTEM_SERVICE: NtStatus = 0xC000_001Cu32 as i32;
pub const STATUS_ACCESS_DENIED: NtStatus = 0xC000_0022u32 as i32;
pub const STATUS_OBJECT_TYPE_MISMATCH: NtStatus = 0xC000_0024u32 as i32;
pub const STATUS_OBJECT_NAME_NOT_FOUND: NtStatus = 0xC000_0034u32 as i32;
pub const STATUS_OBJECT_NAME_COLLISION: NtStatus = 0xC000_0035u32 as i32;
pub const STATUS_NOT_IMPLEMENTED: NtStatus = 0xC000_0002u32 as i32;
pub const STATUS_CANCELLED: NtStatus = 0xC000_0120u32 as i32;
pub const STATUS_CONFLICTING_ADDRESSES: NtStatus = 0xC000_0018u32 as i32;
pub const STATUS_MEMORY_NOT_ALLOCATED: NtStatus = 0xC000_00A0u32 as i32;
pub const STATUS_BUFFER_TOO_SMALL: NtStatus = 0xC000_0023u32 as i32;
pub const STATUS_NO_MORE_ENTRIES: NtStatus = 0x8000_001Au32 as i32;
pub const STATUS_PORT_DISCONNECTED: NtStatus = 0xC000_0037u32 as i32;
pub const STATUS_INVALID_IMAGE_FORMAT: NtStatus = 0xC000_007Bu32 as i32;
pub const STATUS_SHARING_VIOLATION: NtStatus = 0xC000_0043u32 as i32;
pub const STATUS_DELETE_PENDING: NtStatus = 0xC000_0056u32 as i32;
pub const STATUS_MUTANT_NOT_OWNED: NtStatus = 0xC000_0046u32 as i32;
pub const STATUS_SEMAPHORE_LIMIT_EXCEEDED: NtStatus = 0xC000_0047u32 as i32;
pub const STATUS_UNSUCCESSFUL: NtStatus = 0xC000_0001u32 as i32;
pub const STATUS_RETRY: NtStatus = 0xC000_022Du32 as i32;

pub const fn nt_success(status: NtStatus) -> bool {
    status >= 0
}

pub type Handle = u64;

pub const INVALID_HANDLE_VALUE: Handle = u64::MAX;
pub const CURRENT_PROCESS_HANDLE: Handle = 0xFFFF_FFFF_FFFF_FFFF;
pub const CURRENT_THREAD_HANDLE: Handle = 0xFFFF_FFFF_FFFF_FFFE;

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct IoStatusBlock {
    pub status: NtStatus,
    pub reserved: u32,
    pub information: u64,
}

const _: () = {
    assert!(core::mem::size_of::<IoStatusBlock>() == 16);
    assert!(core::mem::align_of::<IoStatusBlock>() == 8);
};

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum_length: u16,
    pub _pad: u32,
    pub buffer: u64,
}

const _: () = {
    assert!(core::mem::size_of::<UnicodeString>() == 16);
    assert!(core::mem::align_of::<UnicodeString>() == 8);
};

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct ObjectAttributes {
    pub length: u32,
    pub _pad0: u32,
    pub root_directory: Handle,
    pub object_name: u64,
    pub attributes: u32,
    pub _pad1: u32,
    pub security_descriptor: u64,
    pub security_qos: u64,
}

const _: () = {
    assert!(core::mem::size_of::<ObjectAttributes>() == 48);
    assert!(core::mem::align_of::<ObjectAttributes>() == 8);
};

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct ClientId {
    pub unique_process: u64,
    pub unique_thread: u64,
}

const _: () = {
    assert!(core::mem::size_of::<ClientId>() == 16);
    assert!(core::mem::align_of::<ClientId>() == 8);
};

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct X64SyscallFrame {
    pub rax: u64,
    pub r10: u64,
    pub rdx: u64,
    pub r8: u64,
    pub r9: u64,
    pub rsp: u64,
    pub rip: u64,
    pub rflags: u64,
}

const _: () = {
    assert!(core::mem::size_of::<X64SyscallFrame>() == 64);
    assert!(core::mem::align_of::<X64SyscallFrame>() == 8);
};

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct BuildProfile {
    pub windows_build: u32,
}

// PROPOSED placeholder profile.
pub const DEFAULT_BUILD_PROFILE: BuildProfile = BuildProfile {
    windows_build: 26100,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SyscallId {
    Close,
    DuplicateObject,
    AllocateVirtualMemory,
    FreeVirtualMemory,
    ProtectVirtualMemory,
    CreateEvent,
    WaitForSingleObject,
    WaitForMultipleObjects,
    CreateFile,
    ReadFile,
    WriteFile,
    CancelIoFile,
    CreateKey,
    QueryValueKey,
    SetValueKey,
    TerminateProcess,
    Unknown(u32),
}

pub fn lookup_syscall(profile: &BuildProfile, num: u32) -> SyscallId {
    if profile.windows_build != 26100 {
        return SyscallId::Unknown(num);
    }
    match num {
        0x000F => SyscallId::Close,
        0x003C => SyscallId::DuplicateObject,
        0x0018 => SyscallId::AllocateVirtualMemory,
        0x001E => SyscallId::FreeVirtualMemory,
        0x0050 => SyscallId::ProtectVirtualMemory,
        0x0048 => SyscallId::CreateEvent,
        0x0004 => SyscallId::WaitForSingleObject,
        0x005B => SyscallId::WaitForMultipleObjects,
        0x0055 => SyscallId::CreateFile,
        0x0006 => SyscallId::ReadFile,
        0x0008 => SyscallId::WriteFile,
        0x005D => SyscallId::CancelIoFile,
        0x001D => SyscallId::CreateKey,
        0x0017 => SyscallId::QueryValueKey,
        0x0060 => SyscallId::SetValueKey,
        0x002C => SyscallId::TerminateProcess,
        _ => SyscallId::Unknown(num),
    }
}

pub const USER_ADDR_MAX: u64 = 0x0000_7FFF_FFFF_FFFF;

pub const fn is_canonical_user_addr(addr: u64) -> bool {
    addr <= USER_ADDR_MAX
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn test_nt_success() {
        assert!(nt_success(STATUS_SUCCESS));
        assert!(nt_success(STATUS_WAIT_0));
        assert!(nt_success(STATUS_ABANDONED_WAIT_0));
        assert!(nt_success(STATUS_USER_APC));
        assert!(nt_success(STATUS_TIMEOUT));
        assert!(nt_success(STATUS_PENDING));
        assert!(nt_success(0));
        assert!(nt_success(1));
        assert!(!nt_success(STATUS_INVALID_HANDLE));
        assert!(!nt_success(STATUS_ACCESS_VIOLATION));
        assert!(!nt_success(STATUS_UNSUCCESSFUL));
        assert!(!nt_success(-1));
        assert!(!nt_success(STATUS_NO_MORE_ENTRIES));
    }

    #[test]
    fn test_lookup_syscall_known() {
        let profile = DEFAULT_BUILD_PROFILE;
        assert_eq!(lookup_syscall(&profile, 0x000F), SyscallId::Close);
        assert_eq!(lookup_syscall(&profile, 0x003C), SyscallId::DuplicateObject);
        assert_eq!(
            lookup_syscall(&profile, 0x0018),
            SyscallId::AllocateVirtualMemory
        );
        assert_eq!(
            lookup_syscall(&profile, 0x001E),
            SyscallId::FreeVirtualMemory
        );
        assert_eq!(
            lookup_syscall(&profile, 0x0050),
            SyscallId::ProtectVirtualMemory
        );
        assert_eq!(lookup_syscall(&profile, 0x0048), SyscallId::CreateEvent);
        assert_eq!(
            lookup_syscall(&profile, 0x0004),
            SyscallId::WaitForSingleObject
        );
        assert_eq!(
            lookup_syscall(&profile, 0x005B),
            SyscallId::WaitForMultipleObjects
        );
        assert_eq!(lookup_syscall(&profile, 0x0055), SyscallId::CreateFile);
        assert_eq!(lookup_syscall(&profile, 0x0006), SyscallId::ReadFile);
        assert_eq!(lookup_syscall(&profile, 0x0008), SyscallId::WriteFile);
        assert_eq!(lookup_syscall(&profile, 0x005D), SyscallId::CancelIoFile);
        assert_eq!(lookup_syscall(&profile, 0x001D), SyscallId::CreateKey);
        assert_eq!(lookup_syscall(&profile, 0x0017), SyscallId::QueryValueKey);
        assert_eq!(lookup_syscall(&profile, 0x0060), SyscallId::SetValueKey);
        assert_eq!(
            lookup_syscall(&profile, 0x002C),
            SyscallId::TerminateProcess
        );
    }

    #[test]
    fn test_lookup_syscall_unknown() {
        let profile = DEFAULT_BUILD_PROFILE;
        assert_eq!(lookup_syscall(&profile, 0x0000), SyscallId::Unknown(0x0000));
        assert_eq!(lookup_syscall(&profile, 0x1234), SyscallId::Unknown(0x1234));
        assert_eq!(lookup_syscall(&profile, 0xFFFF), SyscallId::Unknown(0xFFFF));
    }

    #[test]
    fn test_lookup_syscall_unknown_build_profile() {
        let profile = BuildProfile {
            windows_build: 19041,
        };
        assert_eq!(lookup_syscall(&profile, 0x000F), SyscallId::Unknown(0x000F));
        assert_eq!(lookup_syscall(&profile, 0x0018), SyscallId::Unknown(0x0018));
        let profile2 = BuildProfile { windows_build: 0 };
        assert_eq!(
            lookup_syscall(&profile2, 0x0004),
            SyscallId::Unknown(0x0004)
        );
    }

    #[test]
    fn test_is_canonical_user_addr() {
        assert!(is_canonical_user_addr(0));
        assert!(is_canonical_user_addr(0x0000_0001_0000_0000));
        assert!(is_canonical_user_addr(USER_ADDR_MAX));
        assert!(is_canonical_user_addr(0x0000_7FFF_FFFF_FFFE));
        assert!(!is_canonical_user_addr(USER_ADDR_MAX + 1));
        assert!(!is_canonical_user_addr(0x0000_8000_0000_0000));
        assert!(!is_canonical_user_addr(u64::MAX));
        assert!(!is_canonical_user_addr(0xFFFF_FFFF_FFFF_FFFF));
    }

    #[test]
    fn test_struct_layouts() {
        assert_eq!(core::mem::size_of::<IoStatusBlock>(), 16);
        assert_eq!(core::mem::align_of::<IoStatusBlock>(), 8);
        assert_eq!(core::mem::size_of::<UnicodeString>(), 16);
        assert_eq!(core::mem::align_of::<UnicodeString>(), 8);
        assert_eq!(core::mem::size_of::<ObjectAttributes>(), 48);
        assert_eq!(core::mem::align_of::<ObjectAttributes>(), 8);
        assert_eq!(core::mem::size_of::<ClientId>(), 16);
        assert_eq!(core::mem::align_of::<ClientId>(), 8);
        assert_eq!(core::mem::size_of::<X64SyscallFrame>(), 64);
        assert_eq!(core::mem::align_of::<X64SyscallFrame>(), 8);
    }

    #[test]
    fn test_handles_and_constants() {
        assert_eq!(INVALID_HANDLE_VALUE, u64::MAX);
        assert_eq!(CURRENT_PROCESS_HANDLE, 0xFFFF_FFFF_FFFF_FFFF);
        assert_eq!(CURRENT_THREAD_HANDLE, 0xFFFF_FFFF_FFFF_FFFE);
        assert_eq!(DEFAULT_BUILD_PROFILE.windows_build, 26100);
        let _v: Vec<u8> = Vec::new();
    }
}
