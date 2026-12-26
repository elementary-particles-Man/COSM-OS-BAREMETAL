#![no_std]
extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use rustnt_abi::{
    Handle, NtStatus, X64SyscallFrame, STATUS_ACCESS_DENIED, STATUS_ACCESS_VIOLATION,
    STATUS_BUFFER_TOO_SMALL, STATUS_CANCELLED, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER,
    STATUS_NOT_IMPLEMENTED, STATUS_NO_MORE_ENTRIES, STATUS_OBJECT_NAME_COLLISION,
    STATUS_OBJECT_NAME_NOT_FOUND, STATUS_PENDING, STATUS_SHARING_VIOLATION, STATUS_SUCCESS,
    STATUS_TIMEOUT,
};
use rustnt_cm::{RegNotification, RegValue, RegValueType};
use rustnt_core::RustNtExecutive;
use rustnt_io::IocpPacket;
use rustnt_ke::{ApcEntry, WaitObjId, WaitType};
use rustnt_mm::{SectionId, SectionKind, SectionManager, SectionMapRequest};
use rustnt_pal::{ObjectOpenMode, Pal, RequestKey, ResourceRef, SubjectRef, UserRange};

pub struct RtlUnicodeString {
    pub text: String,
}

impl RtlUnicodeString {
    pub fn from_utf16(units: &[u16]) -> Result<Self, NtStatus> {
        let mut text = String::new();
        let mut i = 0;
        while i < units.len() {
            let u = units[i];
            if (0xD800..=0xDBFF).contains(&u) {
                if i + 1 >= units.len() {
                    return Err(STATUS_INVALID_PARAMETER);
                }
                let v = units[i + 1];
                if !(0xDC00..=0xDFFF).contains(&v) {
                    return Err(STATUS_INVALID_PARAMETER);
                }
                let cp = 0x10000 + (((u as u32 - 0xD800) << 10) | (v as u32 - 0xDC00));
                if let Some(c) = char::from_u32(cp) {
                    text.push(c);
                } else {
                    return Err(STATUS_INVALID_PARAMETER);
                }
                i += 2;
            } else if (0xDC00..=0xDFFF).contains(&u) {
                return Err(STATUS_INVALID_PARAMETER);
            } else {
                if let Some(c) = char::from_u32(u as u32) {
                    text.push(c);
                } else {
                    return Err(STATUS_INVALID_PARAMETER);
                }
                i += 1;
            }
        }
        Ok(Self { text })
    }

    pub fn to_utf16(&self) -> Vec<u16> {
        self.text.encode_utf16().collect()
    }
}

pub const fn rtl_nt_status_to_dos_error(status: NtStatus) -> u32 {
    if status == STATUS_SUCCESS {
        0
    } else if status == STATUS_INVALID_PARAMETER {
        87
    } else if status == STATUS_ACCESS_DENIED {
        5
    } else if status == STATUS_INVALID_HANDLE {
        6
    } else if status == STATUS_OBJECT_NAME_NOT_FOUND {
        2
    } else if status == STATUS_OBJECT_NAME_COLLISION {
        80
    } else if status == STATUS_BUFFER_TOO_SMALL {
        122
    } else if status == STATUS_NO_MORE_ENTRIES {
        259
    } else if status == STATUS_PENDING {
        997
    } else if status == STATUS_TIMEOUT {
        121
    } else if status == STATUS_CANCELLED {
        1223
    } else if status == STATUS_NOT_IMPLEMENTED {
        317
    } else if status == STATUS_SHARING_VIOLATION {
        32
    } else if status == STATUS_ACCESS_VIOLATION {
        5
    } else {
        317
    }
}

pub fn nt_close(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    subject: SubjectRef,
    pid: u64,
    tid: u64,
    handle: Handle,
) -> Result<NtStatus, NtStatus> {
    let frame = X64SyscallFrame {
        rax: 0x000F,
        r10: handle,
        ..Default::default()
    };
    let res = exec.dispatch(pal, subject, pid, tid, &frame, &[]);
    if res.status != STATUS_SUCCESS {
        return Err(res.status);
    }
    Ok(res.status)
}

pub fn nt_allocate_virtual_memory(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    subject: SubjectRef,
    pid: u64,
    tid: u64,
    base: u64,
    size: u64,
) -> Result<u64, NtStatus> {
    UserRange {
        addr: base,
        len: size,
    }
    .validate(1 << 30)?;
    let frame = X64SyscallFrame {
        rax: 0x0018,
        r10: base,
        rdx: size,
        ..Default::default()
    };
    let res = exec.dispatch(pal, subject, pid, tid, &frame, &[]);
    if res.status != STATUS_SUCCESS {
        return Err(res.status);
    }
    Ok(base)
}

pub fn nt_free_virtual_memory(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    subject: SubjectRef,
    pid: u64,
    tid: u64,
    base: u64,
) -> Result<NtStatus, NtStatus> {
    let frame = X64SyscallFrame {
        rax: 0x001E,
        r10: base,
        ..Default::default()
    };
    let res = exec.dispatch(pal, subject, pid, tid, &frame, &[]);
    if res.status != STATUS_SUCCESS {
        return Err(res.status);
    }
    Ok(res.status)
}

pub fn nt_create_event(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    subject: SubjectRef,
    pid: u64,
    tid: u64,
    manual_reset: bool,
    initial_state: bool,
) -> Result<u64, NtStatus> {
    let frame = X64SyscallFrame {
        rax: 0x0048,
        r10: manual_reset as u64,
        rdx: initial_state as u64,
        ..Default::default()
    };
    let res = exec.dispatch(pal, subject, pid, tid, &frame, &[]);
    if res.status != STATUS_SUCCESS {
        return Err(res.status);
    }
    Ok(res.information)
}

#[allow(clippy::too_many_arguments)]
pub fn nt_create_file(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    data_id: u64,
    namespace_hash: u64,
    subject: SubjectRef,
    handle: Handle,
    mode: ObjectOpenMode,
    share_mode: u32,
) -> Result<u64, NtStatus> {
    exec.io.open_file(
        pal,
        data_id,
        namespace_hash,
        subject,
        handle,
        mode,
        share_mode,
    )
}

pub fn nt_read_file(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    handle: Handle,
    offset: u64,
    len: u64,
) -> Result<RequestKey, NtStatus> {
    let key = exec.next_key();
    exec.io.submit_io(pal, key, handle, offset, len, false)?;
    Ok(key)
}

pub fn nt_write_file(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    handle: Handle,
    offset: u64,
    len: u64,
) -> Result<RequestKey, NtStatus> {
    let key = exec.next_key();
    exec.io.submit_io(pal, key, handle, offset, len, true)?;
    Ok(key)
}

pub fn nt_cancel_io_file(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    key: RequestKey,
) -> Result<bool, NtStatus> {
    exec.io.request_cancel(pal, key)
}

pub fn nt_lock_file(
    exec: &mut RustNtExecutive,
    handle: Handle,
    offset: u64,
    len: u64,
    exclusive: bool,
) -> Result<(), NtStatus> {
    exec.io.lock_range(handle, offset, len, exclusive)
}

pub fn nt_create_io_completion(exec: &mut RustNtExecutive, max_concurrency: u32) -> u64 {
    exec.io.create_iocp(max_concurrency)
}

pub fn nt_set_io_completion(
    exec: &mut RustNtExecutive,
    iocp_id: u64,
    packet: IocpPacket,
) -> Result<(), NtStatus> {
    exec.io.post_iocp(iocp_id, packet)
}

pub fn nt_remove_io_completion(
    exec: &mut RustNtExecutive,
    iocp_id: u64,
) -> Result<Option<IocpPacket>, NtStatus> {
    exec.io.pop_iocp(iocp_id)
}

pub fn nt_close_file(exec: &mut RustNtExecutive, handle: Handle) {
    exec.io.close_file(handle);
}

pub fn nt_set_delete_pending(exec: &mut RustNtExecutive, handle: Handle) -> Result<(), NtStatus> {
    exec.io.mark_delete_pending(handle)
}

pub fn nt_complete_io_file(
    exec: &mut RustNtExecutive,
    key: RequestKey,
    status: NtStatus,
    information: u64,
) -> Result<bool, NtStatus> {
    exec.io.complete_io(key, status, information)
}

pub fn nt_terminate_process(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    subject: SubjectRef,
    pid: u64,
    tid: u64,
    exit_status: i32,
) -> Result<NtStatus, NtStatus> {
    let frame = X64SyscallFrame {
        rax: 0x002C,
        rdx: exit_status as u64,
        ..Default::default()
    };
    let res = exec.dispatch(pal, subject, pid, tid, &frame, &[]);
    if res.status != STATUS_SUCCESS {
        return Err(res.status);
    }
    Ok(res.status)
}

pub fn nt_set_event(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    wait_id: WaitObjId,
) -> Result<i32, i32> {
    exec.ke.set_event(pal, wait_id).map(|_| 0)
}

pub fn nt_reset_event(exec: &mut RustNtExecutive, wait_id: WaitObjId) -> Result<i32, i32> {
    exec.ke.reset_event(wait_id).map(|_| 0)
}

pub fn nt_create_semaphore(
    exec: &mut RustNtExecutive,
    initial: i32,
    max: i32,
) -> Result<Option<u64>, i32> {
    let id = exec.ke.create_semaphore(initial, max)?;
    Ok(Some(id))
}

pub fn nt_release_semaphore(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    wait_id: WaitObjId,
    count: i32,
) -> Result<i32, i32> {
    exec.ke.release_semaphore(pal, wait_id, count).map(|_| 0)
}

pub fn nt_create_mutant(exec: &mut RustNtExecutive, owner: Option<u64>) -> WaitObjId {
    exec.ke.create_mutant(owner)
}

pub fn nt_release_mutant(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    wait_id: WaitObjId,
    tid: u64,
) -> Result<i32, i32> {
    exec.ke.release_mutant(pal, wait_id, tid).map(|_| 0)
}

pub fn nt_create_timer(
    exec: &mut RustNtExecutive,
    deadline_ns: Option<u64>,
    period_ns: u64,
) -> WaitObjId {
    exec.ke.create_timer(deadline_ns, period_ns)
}

pub fn nt_queue_apc_thread(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    tid: u64,
    apc: ApcEntry,
) {
    exec.ke.queue_apc(pal, tid, apc)
}

pub fn nt_dequeue_apc_thread(exec: &mut RustNtExecutive, tid: u64) -> Option<ApcEntry> {
    exec.ke.dequeue_apc(tid)
}

pub fn nt_wait_for_single_object(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    task: ResourceRef,
    tid: u64,
    wait_id: WaitObjId,
    alertable: bool,
    deadline_ns: Option<u64>,
) -> Result<NtStatus, NtStatus> {
    exec.ke.wait(
        pal,
        task,
        tid,
        vec![wait_id],
        WaitType::WaitAny,
        alertable,
        deadline_ns,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn nt_wait_for_multiple_objects(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    task: ResourceRef,
    tid: u64,
    wait_ids: Vec<WaitObjId>,
    wait_all: bool,
    alertable: bool,
    deadline_ns: Option<u64>,
) -> Result<NtStatus, NtStatus> {
    exec.ke.wait(
        pal,
        task,
        tid,
        wait_ids,
        if wait_all {
            WaitType::WaitAll
        } else {
            WaitType::WaitAny
        },
        alertable,
        deadline_ns,
    )
}

pub fn nt_create_key(exec: &mut RustNtExecutive, path: &str, data_id: u64) -> Result<i32, i32> {
    exec.cm.create_key(path, data_id).map(|_| 0)
}

pub fn nt_set_value_key(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    path: &str,
    name: &str,
    value: RegValue,
    expected_gen: u64,
) -> Result<i32, i32> {
    let k = exec.next_key();
    exec.cm
        .set_value(pal, k, path, name, value, expected_gen)
        .map(|_| 0)
}

pub fn nt_query_value_key(
    exec: &mut RustNtExecutive,
    path: &str,
    name: &str,
) -> Result<RegValue, i32> {
    exec.cm.query_value(path, name).cloned()
}

pub fn nt_delete_value_key(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    path: &str,
    name: &str,
    expected_gen: u64,
) -> Result<i32, i32> {
    let k = exec.next_key();
    exec.cm
        .delete_value(pal, k, path, name, expected_gen)
        .map(|_| 0)
}

pub fn nt_open_key(exec: &RustNtExecutive, path: &str) -> Result<u64, NtStatus> {
    exec.cm.open_key(path).map(|key| key.data_id)
}

pub fn nt_enumerate_value_key(
    exec: &RustNtExecutive,
    path: &str,
) -> Result<Vec<(String, RegValueType)>, NtStatus> {
    exec.cm.enumerate_values(path)
}

pub fn nt_drain_key_notifications(exec: &mut RustNtExecutive) -> Vec<RegNotification> {
    exec.cm.drain_notifications()
}

pub fn nt_create_section(
    sections: &mut SectionManager,
    kind: SectionKind,
    size: u64,
    data_id: Option<u64>,
    authority_epoch: u64,
) -> Result<SectionId, NtStatus> {
    sections.create_section(kind, size, data_id, authority_epoch)
}

pub fn nt_map_view_of_section(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    sections: &mut SectionManager,
    pid: u64,
    req: &SectionMapRequest,
) -> Result<u64, NtStatus> {
    let proc = exec.ps.get_process_mut(pid).ok_or(STATUS_INVALID_HANDLE)?;
    sections.map_into(pal, &mut proc.address_space, req)
}

pub fn nt_unmap_view_of_section(
    exec: &mut RustNtExecutive,
    pal: &mut dyn Pal,
    sections: &mut SectionManager,
    pid: u64,
    section_id: SectionId,
    base: u64,
) -> Result<bool, NtStatus> {
    let proc = exec.ps.get_process_mut(pid).ok_or(STATUS_INVALID_HANDLE)?;
    sections.unmap_from(pal, &mut proc.address_space, section_id, base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_abi::DEFAULT_BUILD_PROFILE;
    use rustnt_pal::{MockPal, VmProtection};
    use rustnt_se::{Sid, Token};

    fn make_exec() -> RustNtExecutive {
        RustNtExecutive::new(0, DEFAULT_BUILD_PROFILE)
    }

    #[allow(dead_code)]
    fn make_subject() -> SubjectRef {
        let _token = Token {
            user: Sid::user(1000),
            groups: Vec::new(),
            privileges: alloc::collections::BTreeSet::new(),
            exec_epoch: 0,
            cosm_user_sec: 1,
            cosm_exec_sec: 1,
            impersonation_level: None,
        };
        SubjectRef {
            task: ResourceRef {
                slot: 1,
                generation: 1,
            },
            exec_epoch: 0,
        }
    }

    #[test]
    fn unicode_roundtrip_and_lone_surrogate() {
        let s = RtlUnicodeString::from_utf16(&[72, 105, 0xD83D, 0xDE00]).unwrap();
        assert_eq!(s.text, "Hi\u{1F600}");
        assert_eq!(s.to_utf16(), vec![72, 105, 0xD83D, 0xDE00]);
        assert!(RtlUnicodeString::from_utf16(&[0xD800]).is_err());
        assert!(RtlUnicodeString::from_utf16(&[0xDC00]).is_err());
        assert!(RtlUnicodeString::from_utf16(&[0xD800, 65]).is_err());
    }

    #[test]
    fn nt_create_file_opens_via_io_manager() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();
        let subject = make_subject();
        let id = nt_create_file(
            &mut exec,
            &mut pal,
            42,
            1,
            subject,
            0,
            ObjectOpenMode::ReadWrite,
            0,
        )
        .unwrap();
        assert_eq!(id, 42);
    }

    #[test]
    fn nt_read_write_file_submits_io_requests() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();
        let subject = make_subject();
        nt_create_file(
            &mut exec,
            &mut pal,
            42,
            1,
            subject,
            7,
            ObjectOpenMode::ReadWrite,
            0,
        )
        .unwrap();
        let read_key = nt_read_file(&mut exec, &mut pal, 7, 0, 16).unwrap();
        assert!(exec.io.get_request(read_key).is_some());
        assert!(!exec.io.get_request(read_key).unwrap().is_write);
        let write_key = nt_write_file(&mut exec, &mut pal, 7, 16, 16).unwrap();
        assert!(exec.io.get_request(write_key).unwrap().is_write);
        assert!(nt_read_file(&mut exec, &mut pal, 99, 0, 1).is_err());
    }

    #[test]
    fn nt_cancel_and_lock_file() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();
        let subject = make_subject();

        nt_create_file(
            &mut exec,
            &mut pal,
            42,
            1,
            subject,
            7,
            ObjectOpenMode::ReadWrite,
            0,
        )
        .unwrap();
        let key = nt_read_file(&mut exec, &mut pal, 7, 0, 16).unwrap();
        assert_eq!(nt_cancel_io_file(&mut exec, &mut pal, key), Ok(true));
        assert_eq!(nt_cancel_io_file(&mut exec, &mut pal, key), Ok(false));

        assert_eq!(nt_lock_file(&mut exec, 7, 0, 16, true), Ok(()));
        nt_create_file(
            &mut exec,
            &mut pal,
            43,
            2,
            subject,
            8,
            ObjectOpenMode::ReadWrite,
            0,
        )
        .unwrap();
        assert_eq!(
            nt_lock_file(&mut exec, 8, 8, 16, true),
            Err(STATUS_SHARING_VIOLATION)
        );
        assert_eq!(
            nt_lock_file(&mut exec, 99, 0, 16, true),
            Err(STATUS_INVALID_HANDLE)
        );
        assert_eq!(
            nt_lock_file(&mut exec, 7, 0, 0, true),
            Err(STATUS_INVALID_PARAMETER)
        );
    }

    #[test]
    fn nt_io_completion_roundtrip() {
        let mut exec = make_exec();
        let iocp_id = nt_create_io_completion(&mut exec, 2);
        assert_eq!(nt_remove_io_completion(&mut exec, iocp_id), Ok(None));

        let packet = IocpPacket {
            key: 1,
            status: STATUS_SUCCESS,
            information: 64,
            overlapped: 0x1000,
        };
        assert_eq!(
            nt_set_io_completion(&mut exec, iocp_id, packet.clone()),
            Ok(())
        );
        assert_eq!(nt_remove_io_completion(&mut exec, iocp_id), Ok(Some(packet)));

        assert_eq!(
            nt_set_io_completion(
                &mut exec,
                999,
                IocpPacket {
                    key: 1,
                    status: STATUS_SUCCESS,
                    information: 0,
                    overlapped: 0,
                },
            ),
            Err(STATUS_INVALID_HANDLE)
        );
        assert_eq!(
            nt_remove_io_completion(&mut exec, 999),
            Err(STATUS_INVALID_HANDLE)
        );
    }

    #[test]
    fn nt_io_complete_delete_pending_and_close() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();
        let subject = make_subject();

        nt_create_file(
            &mut exec,
            &mut pal,
            1,
            0,
            subject,
            7,
            ObjectOpenMode::ReadWrite,
            0,
        )
        .unwrap();

        let key = nt_read_file(&mut exec, &mut pal, 7, 0, 16).unwrap();

        assert_eq!(
            nt_complete_io_file(&mut exec, key, STATUS_SUCCESS, 16),
            Ok(true)
        );
        assert_eq!(
            nt_complete_io_file(&mut exec, key, STATUS_SUCCESS, 16),
            Ok(false)
        );
        assert_eq!(nt_cancel_io_file(&mut exec, &mut pal, key), Ok(false));

        assert_eq!(nt_set_delete_pending(&mut exec, 7), Ok(()));
        assert_eq!(
            nt_set_delete_pending(&mut exec, 99),
            Err(STATUS_INVALID_HANDLE)
        );

        nt_close_file(&mut exec, 7);
        assert_eq!(
            nt_set_delete_pending(&mut exec, 7),
            Err(STATUS_INVALID_HANDLE)
        );
    }

    #[test]
    fn nt_open_and_enumerate_value_key() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();

        nt_create_key(&mut exec, "EnumTest", 77).unwrap();
        assert_eq!(nt_open_key(&exec, "EnumTest"), Ok(77));
        assert_eq!(
            nt_open_key(&exec, "Missing"),
            Err(STATUS_OBJECT_NAME_NOT_FOUND)
        );

        nt_set_value_key(
            &mut exec,
            &mut pal,
            "EnumTest",
            "Val",
            RegValue {
                value_type: RegValueType::Dword,
                data: vec![1, 2, 3, 4],
            },
            0,
        )
        .unwrap();

        let values = nt_enumerate_value_key(&exec, "EnumTest").unwrap();
        assert_eq!(values.len(), 1);
        assert!(values.contains(&(String::from("val"), RegValueType::Dword)));
        assert_eq!(
            nt_enumerate_value_key(&exec, "Missing"),
            Err(STATUS_OBJECT_NAME_NOT_FOUND)
        );
    }

    #[test]
    fn nt_timer_and_apc_roundtrip() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();

        let timer_id = nt_create_timer(&mut exec, Some(1000), 0);
        assert!(!exec.ke.is_signaled(timer_id, 1));
        assert_eq!(nt_dequeue_apc_thread(&mut exec, 1), None);

        nt_queue_apc_thread(
            &mut exec,
            &mut pal,
            1,
            ApcEntry {
                routine: 0x4000,
                arg1: 11,
                arg2: 22,
                user_mode: true,
            },
        );
        nt_queue_apc_thread(
            &mut exec,
            &mut pal,
            1,
            ApcEntry {
                routine: 0x5000,
                arg1: 33,
                arg2: 44,
                user_mode: false,
            },
        );

        let first = nt_dequeue_apc_thread(&mut exec, 1).unwrap();
        assert_eq!(first.routine, 0x4000);
        assert_eq!(first.arg1, 11);
        assert_eq!(first.arg2, 22);
        assert!(first.user_mode);

        let second = nt_dequeue_apc_thread(&mut exec, 1).unwrap();
        assert_eq!(second.routine, 0x5000);
        assert_eq!(second.arg1, 33);
        assert_eq!(second.arg2, 44);
        assert!(!second.user_mode);

        assert_eq!(nt_dequeue_apc_thread(&mut exec, 1), None);
    }

    #[test]
    fn nt_drain_key_notifications_after_set_value() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();

        assert!(nt_drain_key_notifications(&mut exec).is_empty());
        assert!(nt_create_key(&mut exec, "NotifyKey", 5).is_ok());
        assert!(nt_set_value_key(
            &mut exec,
            &mut pal,
            "NotifyKey",
            "V",
            RegValue {
                value_type: RegValueType::Dword,
                data: vec![9, 0, 0, 0],
            },
            0,
        )
        .is_ok());

        let notifications = nt_drain_key_notifications(&mut exec);
        assert_eq!(notifications.len(), 1);
        assert_eq!(notifications[0].committed_generation, 1);
        assert!(nt_drain_key_notifications(&mut exec).is_empty());
    }

    #[test]
    fn status_to_dos() {
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_SUCCESS), 0);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_INVALID_PARAMETER), 87);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_ACCESS_DENIED), 5);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_INVALID_HANDLE), 6);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_OBJECT_NAME_NOT_FOUND), 2);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_OBJECT_NAME_COLLISION), 80);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_BUFFER_TOO_SMALL), 122);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_NO_MORE_ENTRIES), 259);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_PENDING), 997);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_TIMEOUT), 121);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_CANCELLED), 1223);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_NOT_IMPLEMENTED), 317);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_SHARING_VIOLATION), 32);
        assert_eq!(rtl_nt_status_to_dos_error(STATUS_ACCESS_VIOLATION), 5);
        assert_eq!(rtl_nt_status_to_dos_error(0x12345678), 317);
    }

    #[test]
    fn vm_event_close() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();
        let domain = exec.boot(&mut pal, 64).unwrap();
        let task = pal.task_create(domain).unwrap();
        let token = Token {
            user: Sid::user(1000),
            groups: Vec::new(),
            privileges: alloc::collections::BTreeSet::new(),
            exec_epoch: 0,
            cosm_user_sec: 1,
            cosm_exec_sec: 1,
            impersonation_level: None,
        };
        let (pid, _) = exec
            .ps
            .create_process(&mut pal, &mut exec.ob, &mut exec.ke, 0, domain, token)
            .unwrap();
        let subject = SubjectRef {
            task,
            exec_epoch: 0,
        };
        let base =
            nt_allocate_virtual_memory(&mut exec, &mut pal, subject, pid, 1, 0x10000, 0x1000)
                .unwrap();
        assert_eq!(base, 0x10000);
        assert_eq!(
            nt_free_virtual_memory(&mut exec, &mut pal, subject, pid, 1, base),
            Ok(STATUS_SUCCESS)
        );
        let ev = nt_create_event(&mut exec, &mut pal, subject, pid, 1, true, false).unwrap();
        assert_eq!(
            nt_close(&mut exec, &mut pal, subject, pid, 1, ev),
            Ok(STATUS_SUCCESS)
        );
        let _ = VmProtection::ReadWrite;
    }

    #[test]
    fn sync_wait() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();
        let task = ResourceRef {
            slot: 1,
            generation: 1,
        };
        let id = nt_create_semaphore(&mut exec, 1, 1).unwrap().unwrap() as WaitObjId;
        assert!(nt_release_semaphore(&mut exec, &mut pal, id, 1).is_err());
        assert_eq!(
            nt_wait_for_single_object(&mut exec, &mut pal, task, 1, id, false, None),
            Ok(STATUS_SUCCESS)
        );
        assert_eq!(
            nt_wait_for_multiple_objects(&mut exec, &mut pal, task, 1, vec![id], true, false, None),
            Ok(rustnt_abi::STATUS_PENDING)
        );
        let m = nt_create_mutant(&mut exec, Some(1));
        assert_eq!(nt_release_mutant(&mut exec, &mut pal, m, 1), Ok(0));
    }

    #[test]
    fn registry_crud() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();
        let _ = nt_create_key(&mut exec, "Test", 1);
        let _ = nt_set_value_key(
            &mut exec,
            &mut pal,
            "Test",
            "Val",
            RegValue {
                value_type: RegValueType::Dword,
                data: vec![42, 0, 0, 0],
            },
            0,
        );
        let v = nt_query_value_key(&mut exec, "Test", "Val").unwrap();
        assert_eq!(
            v,
            RegValue {
                value_type: RegValueType::Dword,
                data: vec![42, 0, 0, 0]
            }
        );
        let _ = nt_delete_value_key(&mut exec, &mut pal, "Test", "Val", 1);
    }

    #[test]
    fn section_map_unmap() {
        let mut exec = make_exec();
        let mut pal = MockPal::new();
        let domain = exec.boot(&mut pal, 64).unwrap();
        let token = Token {
            user: Sid::user(1000),
            groups: Vec::new(),
            privileges: alloc::collections::BTreeSet::new(),
            exec_epoch: 0,
            cosm_user_sec: 1,
            cosm_exec_sec: 1,
            impersonation_level: None,
        };
        let (pid, _) = exec
            .ps
            .create_process(&mut pal, &mut exec.ob, &mut exec.ke, 0, domain, token)
            .unwrap();
        let mut sections = SectionManager::new();
        let id = nt_create_section(&mut sections, SectionKind::Image, 0x1000, Some(1), 0).unwrap();
        let req = SectionMapRequest {
            section_id: id,
            base: 0x20000,
            offset: 0,
            length: 0x1000,
            prot: VmProtection::ReadWrite,
            shared: false,
            cow: false,
            authority_epoch: 0,
        };
        assert_eq!(
            nt_map_view_of_section(&mut exec, &mut pal, &mut sections, pid, &req),
            Ok(0x20000)
        );
        assert_eq!(
            nt_unmap_view_of_section(&mut exec, &mut pal, &mut sections, pid, id, 0x20000),
            Ok(false)
        );
    }
}
