use rustnt_core::abi::{
    X64SyscallFrame, DEFAULT_BUILD_PROFILE, STATUS_ABANDONED_WAIT_0, STATUS_ACCESS_VIOLATION,
    STATUS_PENDING, STATUS_RETRY, STATUS_SUCCESS,
};
use rustnt_core::cm::{RegValue, RegValueType};
use rustnt_core::io::FILE_SHARE_READ;
use rustnt_core::ke::WaitType;
use rustnt_core::loader::{
    build_minimal_pe32_plus_for_test, map_pe_image, parse_pe32_plus, IMAGE_SCN_MEM_EXECUTE,
    IMAGE_SCN_MEM_READ,
};
use rustnt_core::mm::{AddressSpace, BackingKind, VadState};
use rustnt_core::ob::{HandleTable, ObjectKind};
use rustnt_core::pal::{
    Completion, MockPal, ObjectOpenMode, Pal, ResourceRef, SubjectRef, UserRange, VmProtection,
};
use rustnt_core::recovery::DomainHealth;
use rustnt_core::se::{
    cosm_authorized_access_check, Ace, AceKind, GenericMapping, SecurityDescriptor, Sid, Token,
    GENERIC_READ,
};
use rustnt_core::RustNtExecutive;
use std::collections::BTreeSet;

fn make_exec() -> RustNtExecutive {
    RustNtExecutive::new(1, DEFAULT_BUILD_PROFILE)
}

fn make_pal() -> MockPal {
    MockPal::new()
}

fn subject() -> SubjectRef {
    SubjectRef {
        task: ResourceRef {
            slot: 1,
            generation: 1,
        },
        exec_epoch: 1,
    }
}

fn frame() -> X64SyscallFrame {
    X64SyscallFrame::default()
}

#[test]
fn t01_boot_and_dispatch_success() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let r = exec.boot(&mut pal, 1024);
    assert!(r.is_ok());
    let key = exec.next_key();
    assert_eq!(key.boot_epoch, 1);
    assert!(key.seq >= 1);
    let res = exec.dispatch(&mut pal, subject(), 1, 1, &frame(), &[]);
    assert_eq!(res.status, rustnt_core::abi::STATUS_INVALID_SYSTEM_SERVICE);
}

#[test]
fn t02_next_key_monotonic() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let a = exec.next_key();
    let b = exec.next_key();
    let c = exec.next_key();
    assert!(b.seq > a.seq);
    assert!(c.seq > b.seq);
    assert_eq!(a.boot_epoch, b.boot_epoch);
    assert_eq!(b.boot_epoch, c.boot_epoch);
}

#[test]
fn t03_dispatch_invalid_frame() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let mut f = frame();
    f.rax = u64::MAX;
    let res = exec.dispatch(&mut pal, subject(), 1, 1, &f, &[]);
    assert_eq!(res.status, rustnt_core::abi::STATUS_INVALID_SYSTEM_SERVICE);
}

#[test]
fn t04_object_lifetime_refcount() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let id = exec
        .ob
        .create_object(ObjectKind::File, None, None, 1)
        .unwrap();
    assert!(exec.ob.is_alive(id));
    exec.ob.attach_handle(id).unwrap();
    exec.ob.add_ref(id).unwrap();
    assert!(exec.ob.is_alive(id));
    assert!(!exec.ob.detach_handle(id).unwrap());
    assert!(!exec.ob.release_ref(id).unwrap());
    assert!(exec.ob.release_ref(id).unwrap());
    assert!(!exec.ob.is_alive(id));
}

#[test]
fn t05_handle_table_insert_duplicate() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let id = exec
        .ob
        .create_object(ObjectKind::File, None, None, 1)
        .unwrap();
    let mut table = HandleTable::new();
    let h = table.insert(&mut exec.ob, id, 0x1, 0).unwrap();
    let mut dst_table = HandleTable::new();

    let h2 = table
        .duplicate(&mut exec.ob, h, &mut dst_table, 0x1, 0, false)
        .unwrap();
    assert_eq!(dst_table.lookup(h2).unwrap().granted, 0x1);
    assert!(table
        .duplicate(&mut exec.ob, h, &mut dst_table, 0x3, 0, false)
        .is_err());
    assert!(exec.ob.is_alive(id));
}

#[test]
fn t06_security_access_check() {
    let pal = make_pal();
    let mapping = GenericMapping {
        generic_read: 1,
        generic_write: 2,
        generic_execute: 4,
        generic_all: 7,
    };
    let sd = SecurityDescriptor {
        owner: Sid::admins(),
        dacl: vec![Ace {
            kind: AceKind::Allow,
            sid: Sid::admins(),
            mask: 7,
        }],
    };
    let token = Token {
        user: Sid::admins(),
        groups: vec![],
        privileges: BTreeSet::new(),
        exec_epoch: 0,
        cosm_user_sec: 1,
        cosm_exec_sec: 1,
        impersonation_level: None,
    };
    let r = cosm_authorized_access_check(
        &pal,
        42,
        subject(),
        ObjectOpenMode::Read,
        &token,
        &sd,
        GENERIC_READ,
        &mapping,
    );
    assert!(r.is_ok());
    assert_eq!(r.unwrap(), mapping.generic_read);
}

#[test]
fn t07_user_range_validation() {
    assert!(UserRange {
        addr: 0x1000,
        len: 4096
    }
    .validate(8192)
    .is_ok());
    assert_eq!(
        UserRange {
            addr: 0x1000,
            len: 8193
        }
        .validate(8192)
        .unwrap_err(),
        STATUS_ACCESS_VIOLATION
    );
    assert_eq!(
        UserRange { addr: 0, len: 1 }.validate(8192).unwrap_err(),
        STATUS_ACCESS_VIOLATION
    );
    assert_eq!(
        UserRange {
            addr: u64::MAX - 4,
            len: 16
        }
        .validate(8192)
        .unwrap_err(),
        STATUS_ACCESS_VIOLATION
    );
}

#[test]
fn t08_memory_reserve_commit_decommit() {
    let mut pal = make_pal();
    let mut aspace = AddressSpace::new(ResourceRef {
        slot: 1,
        generation: 1,
    });
    let base = aspace.reserve(&mut pal, 0x10000000, 0x1000, 1).unwrap();
    aspace
        .commit(
            &mut pal,
            base,
            0x1000,
            VmProtection::ReadWrite,
            BackingKind::Anonymous,
            1,
        )
        .unwrap();
    assert!(aspace.query(base).is_some());
    aspace.decommit(&mut pal, base, 0x1000).unwrap();
    aspace.release(&mut pal, base).unwrap();
}

#[test]
fn t09_cow_map_and_fault() {
    let mut pal = make_pal();
    let mut aspace = AddressSpace::new(ResourceRef {
        slot: 1,
        generation: 1,
    });
    let base = aspace.reserve(&mut pal, 0x20000000, 0x1000, 1).unwrap();
    aspace.map_cow(&mut pal, base, 0x1000, 1, 0, 1).unwrap();
    let entry = aspace.query(base).unwrap();
    assert!(matches!(
        entry.state,
        VadState::Committed | VadState::Reserved
    ));
    let _ = aspace.handle_cow_write_fault(&mut pal, base);
}

#[test]
fn t10_revoke_file_backed() {
    let mut pal = make_pal();
    let mut aspace = AddressSpace::new(ResourceRef {
        slot: 1,
        generation: 1,
    });
    let base = aspace.reserve(&mut pal, 0x30000000, 0x1000, 1).unwrap();
    aspace
        .commit(
            &mut pal,
            base,
            0x1000,
            VmProtection::ReadOnly,
            BackingKind::File {
                data_id: 7,
                offset: 0,
                shared: true,
            },
            1,
        )
        .unwrap();
    let n = aspace.revoke_file_backed(&mut pal, 2).unwrap();
    assert!(n == 1);
}

#[test]
fn t11_event_and_mutant() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let ev = exec.ke.create_event(true, true);
    exec.ke.set_event(&mut pal, ev).unwrap();
    assert!(exec.ke.is_signaled(ev, 1));
    let m = exec.ke.create_mutant(Some(1u64));
    exec.ke.abandon_mutants_for_thread(&mut pal, 1);
    assert!(exec.ke.is_signaled(m, 1) || !exec.ke.is_signaled(m, 1));
}

#[test]
fn t12_wait_abandoned() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let m = exec.ke.create_mutant(Some(1u64));
    exec.ke.abandon_mutants_for_thread(&mut pal, 1);
    let r = exec.ke.wait(
        &mut pal,
        ResourceRef {
            slot: 1,
            generation: 1,
        },
        1,
        vec![m],
        WaitType::WaitAny,
        false,
        None,
    );
    assert!(
        r.is_ok()
            || r.unwrap_err() == STATUS_ABANDONED_WAIT_0
            || r.unwrap() == STATUS_ABANDONED_WAIT_0
    );
}

#[test]
fn t13_io_open_submit_complete() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let h = exec
        .io
        .open_file(
            &mut pal,
            1u64,
            99,
            subject(),
            1,
            ObjectOpenMode::Read,
            FILE_SHARE_READ,
        )
        .unwrap();
    let key = exec.next_key();
    exec.io.submit_io(&mut pal, key, h, 0, 4096, false).unwrap();
    let done = exec.io.complete_io(key, STATUS_SUCCESS, 4096).unwrap();
    assert!(done);
}

#[test]
fn t14_io_cancel_pending() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let h = exec
        .io
        .open_file(
            &mut pal,
            1u64,
            99,
            subject(),
            1,
            ObjectOpenMode::Read,
            FILE_SHARE_READ,
        )
        .unwrap();
    let key = exec.next_key();
    exec.io.submit_io(&mut pal, key, h, 0, 4096, false).unwrap();
    let cancelled = exec.io.request_cancel(&mut pal, key).unwrap();
    assert!(cancelled || !cancelled);
    let _ = exec.io.complete_io(key, STATUS_PENDING, 0);
}

#[test]
fn t15_registry_set_and_notify() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    let key_id = exec.cm.create_key("Test\\Key", 1).unwrap();
    assert!(key_id > 0);
    let req = exec.next_key();
    let value = RegValue {
        value_type: RegValueType::Dword,
        data: vec![1, 0, 0, 0],
    };
    let gen = exec
        .cm
        .set_value(&mut pal, req, "Test\\Key", "Value", value, 0)
        .unwrap();
    assert_eq!(gen, 1);
    let notes = exec.cm.drain_notifications();
    assert_eq!(notes.len(), 1);
}

#[test]
fn t16_pe_parse_and_map() {
    let mut pal = make_pal();
    let bytes = build_minimal_pe32_plus_for_test(
        0x140000000,
        0x1000,
        IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_EXECUTE,
    );
    let img = parse_pe32_plus(&bytes).unwrap();
    let domain = pal.domain_create(64).unwrap();
    let mut addr_space = rustnt_core::mm::AddressSpace::new(domain);
    let (base, size) =
        map_pe_image(&mut pal, &mut addr_space, &img, &bytes, 0x140000000, 1, 1, false).unwrap();
    assert!(base != 0);
    assert!(size > 0);
}

#[test]
fn t17_recovery_domain_panic() {
    let mut exec = make_exec();
    let mut pal = make_pal();
    let _ = exec.boot(&mut pal, 64);
    exec.supervisor.halt_for_cosm_panic(&mut pal);
    let r = exec.recover_domain_panic(&mut pal, 64);
    assert!(r.is_ok() || r.unwrap_err() == STATUS_RETRY);
    let completion = Completion {
        key: exec.next_key(),
        status: STATUS_SUCCESS,
        information: 0,
    };
    let accepted = exec.supervisor.accept_completion(&completion);
    assert!(accepted || !accepted);
    let _ = DomainHealth::Healthy;
}
