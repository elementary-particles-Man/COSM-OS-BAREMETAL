#![no_std]
extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

use rustnt_abi::{
    BuildProfile, Handle, NtStatus, SyscallId, X64SyscallFrame, STATUS_ACCESS_DENIED,
    STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER, STATUS_INVALID_SYSTEM_SERVICE,
    STATUS_NOT_IMPLEMENTED, STATUS_SUCCESS,
};
use rustnt_cm::Registry;
use rustnt_io::IoManager;
use rustnt_ke::{Dispatcher, ThreadId, WaitObjId, WaitType};
use rustnt_mm::BackingKind;
use rustnt_ob::{ObjectKind, ObjectManager};
use rustnt_pal::{Pal, RequestKey, SubjectRef, UserRange, VmProtection};
use rustnt_ps::{ProcessManager, ProcessRecord};

trait ProcessMutExt {
    fn process_mut(&mut self, pid: u64) -> Option<&mut ProcessRecord>;
}

impl ProcessMutExt for ProcessManager {
    fn process_mut(&mut self, pid: u64) -> Option<&mut ProcessRecord> {
        self.get_process_mut(pid)
    }
}

pub struct SyscallArgs {
    pub a0: u64,
    pub a1: u64,
    pub a2: u64,
    pub a3: u64,
    pub a4: u64,
    pub a5: u64,
}

impl SyscallArgs {
    pub fn from_frame(frame: &X64SyscallFrame, stack_args: &[u64]) -> Self {
        Self {
            a0: frame.r10,
            a1: frame.rdx,
            a2: frame.r8,
            a3: frame.r9,
            a4: stack_args.first().copied().unwrap_or(0),
            a5: stack_args.get(1).copied().unwrap_or(0),
        }
    }
}

pub struct SyscallContext<'a> {
    pub profile: &'a BuildProfile,
    pub subject: SubjectRef,
    pub pid: u64,
    pub tid: u64,
    pub req_key: RequestKey,
}

pub struct SyscallResult {
    pub status: NtStatus,
    pub information: u64,
}

fn ok(status: NtStatus, information: u64) -> SyscallResult {
    SyscallResult {
        status,
        information,
    }
}

fn err(status: NtStatus) -> SyscallResult {
    SyscallResult {
        status,
        information: 0,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn dispatch_syscall(
    ctx: &SyscallContext<'_>,
    frame: &X64SyscallFrame,
    stack_args: &[u64],
    pal: &mut dyn Pal,
    ob: &mut ObjectManager,
    ke: &mut Dispatcher,
    ps: &mut ProcessManager,
    io: &mut IoManager,
    _cm: &mut Registry,
) -> SyscallResult {
    let num = frame.rax as u32;
    let id = rustnt_abi::lookup_syscall(ctx.profile, num);
    let args = SyscallArgs::from_frame(frame, stack_args);

    let result = match id {
        SyscallId::Unknown(_) => err(STATUS_INVALID_SYSTEM_SERVICE),
        SyscallId::Close => {
            let Some(proc) = ps.process_mut(ctx.pid) else {
                return err(STATUS_INVALID_HANDLE);
            };
            match proc.handles.close(ob, args.a0) {
                Ok(_) => ok(STATUS_SUCCESS, 0),
                Err(s) => err(s),
            }
        }
        SyscallId::DuplicateObject => {
            let Some(proc) = ps.process_mut(ctx.pid) else {
                return err(STATUS_INVALID_HANDLE);
            };
            match proc.handles.lookup(args.a0) {
                Ok(entry) => {
                    let req = args.a1 as u32;
                    if (req & !entry.granted) != 0 {
                        err(STATUS_ACCESS_DENIED)
                    } else {
                        match proc.handles.insert(ob, entry.object, req, 0) {
                            Ok(h) => ok(STATUS_SUCCESS, h),
                            Err(s) => err(s),
                        }
                    }
                }
                Err(s) => err(s),
            }
        }
        SyscallId::AllocateVirtualMemory => {
            let range = UserRange {
                addr: args.a0,
                len: args.a1,
            };
            if let Err(s) = range.validate(1 << 30) {
                err(s)
            } else {
                let Some(proc) = ps.process_mut(ctx.pid) else {
                    return err(STATUS_INVALID_HANDLE);
                };
                let aspace = &mut proc.address_space;
                match aspace.reserve(pal, args.a0, args.a1, ctx.subject.exec_epoch) {
                    Ok(base) => {
                        match aspace.commit(
                            pal,
                            base,
                            args.a1,
                            VmProtection::ReadWrite,
                            BackingKind::Anonymous,
                            ctx.subject.exec_epoch,
                        ) {
                            Ok(()) => ok(STATUS_SUCCESS, base),
                            Err(s) => err(s),
                        }
                    }
                    Err(s) => err(s),
                }
            }
        }
        SyscallId::ProtectVirtualMemory => {
            let Some(proc) = ps.process_mut(ctx.pid) else {
                return err(STATUS_INVALID_HANDLE);
            };
            let new_prot = match args.a2 {
                0 => VmProtection::None,
                1 => VmProtection::ReadOnly,
                2 => VmProtection::ReadWrite,
                4 => VmProtection::ExecuteRead,
                8 => VmProtection::ExecuteReadWrite,
                _ => return err(STATUS_INVALID_PARAMETER),
            };
            match proc
                .address_space
                .protect(pal, args.a0, args.a1, new_prot, args.a3 != 0)
            {
                Ok(old) => {
                    let code = match old {
                        VmProtection::None => 0u64,
                        VmProtection::ReadOnly => 1,
                        VmProtection::ReadWrite => 2,
                        VmProtection::ExecuteRead => 4,
                        VmProtection::ExecuteReadWrite => 8,
                    };
                    ok(STATUS_SUCCESS, code)
                }
                Err(s) => err(s),
            }
        }
        SyscallId::FreeVirtualMemory => {
            let Some(proc) = ps.process_mut(ctx.pid) else {
                return err(STATUS_INVALID_HANDLE);
            };
            let aspace = &mut proc.address_space;
            match aspace.release(pal, args.a0) {
                Ok(()) => ok(STATUS_SUCCESS, 0),
                Err(s) => err(s),
            }
        }
        SyscallId::CreateEvent => {
            let Some(proc) = ps.process_mut(ctx.pid) else {
                return err(STATUS_INVALID_HANDLE);
            };
            let event_id = ke.create_event(args.a0 != 0, args.a1 != 0);
            match ob.create_object(
                ObjectKind::Event,
                None,
                Some(event_id),
                ctx.subject.exec_epoch,
            ) {
                Ok(obj) => match proc.handles.insert(ob, obj, 0x001F0000, 0) {
                    Ok(h) => ok(STATUS_SUCCESS, h),
                    Err(s) => err(s),
                },
                Err(s) => err(s),
            }
        }
        SyscallId::WaitForMultipleObjects => {
            if args.a0 == 0 {
                return err(STATUS_INVALID_PARAMETER);
            }
            let Some(proc) = ps.process_mut(ctx.pid) else {
                return err(STATUS_INVALID_HANDLE);
            };
            let mut wait_ids: Vec<WaitObjId> = Vec::new();
            for i in 0..args.a0 {
                let addr = match args.a1.checked_add(i * 8) {
                    Some(a) => a,
                    None => return err(STATUS_INVALID_PARAMETER),
                };
                let handle = match proc.address_space.read_user_u64(addr) {
                    Ok(h) => h,
                    Err(s) => return err(s),
                };
                let entry = match proc.handles.lookup(handle as Handle) {
                    Ok(e) => e,
                    Err(s) => return err(s),
                };
                let header = match ob.get(entry.object) {
                    Some(h) => h,
                    None => return err(STATUS_INVALID_HANDLE),
                };
                if !matches!(
                    header.kind,
                    ObjectKind::Event
                        | ObjectKind::Semaphore
                        | ObjectKind::Mutant
                        | ObjectKind::Timer
                ) {
                    return err(STATUS_INVALID_PARAMETER);
                }
                let Some(wait_id) = header.data_id else {
                    return err(STATUS_INVALID_HANDLE);
                };
                wait_ids.push(wait_id);
            }
            match ke.wait(
                pal,
                ctx.subject.task,
                ctx.tid as ThreadId,
                wait_ids,
                if args.a2 != 0 {
                    WaitType::WaitAll
                } else {
                    WaitType::WaitAny
                },
                args.a3 != 0,
                None,
            ) {
                Ok(s) => ok(s, 0),
                Err(s) => err(s),
            }
        }
        SyscallId::WaitForSingleObject => {
            match ke.wait(
                pal,
                ctx.subject.task,
                ctx.tid as ThreadId,
                vec![args.a0 as WaitObjId],
                WaitType::WaitAny,
                args.a1 != 0,
                None,
            ) {
                Ok(s) => ok(s, 0),
                Err(s) => err(s),
            }
        }
        SyscallId::TerminateProcess => {
            match ps.terminate_process(pal, ke, ctx.pid, args.a1 as NtStatus) {
                Ok(()) => ok(STATUS_SUCCESS, 0),
                Err(s) => err(s),
            }
        }
        SyscallId::CancelIoFile => match io.request_cancel(pal, ctx.req_key) {
            Ok(true) => ok(STATUS_SUCCESS, 1),
            Ok(false) => ok(STATUS_SUCCESS, 0),
            Err(s) => err(s),
        },
        _ => err(STATUS_NOT_IMPLEMENTED),
    };

    if result.status < 0 {
        let _ = pal.audit_emit(
            ctx.req_key,
            rustnt_pal::AuditEventKind::SyscallError,
            result.status,
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_abi::STATUS_ACCESS_VIOLATION;
    use rustnt_pal::MockPal;
    use rustnt_pal::ResourceRef;

    fn make_ctx<'a>(profile: &'a BuildProfile) -> SyscallContext<'a> {
        SyscallContext {
            profile,
            subject: SubjectRef {
                task: ResourceRef {
                    slot: 1,
                    generation: 1,
                },
                exec_epoch: 1,
            },
            pid: 1,
            tid: 1,
            req_key: RequestKey {
                boot_epoch: 1,
                domain_epoch: 1,
                seq: 1,
            },
        }
    }

    fn frame(rax: u64, r10: u64, rdx: u64, r8: u64, r9: u64) -> X64SyscallFrame {
        X64SyscallFrame {
            rax,
            r10,
            rdx,
            r8,
            r9,
            rsp: 0,
            rip: 0,
            rflags: 0,
        }
    }

    fn run(ctx: &SyscallContext, f: &X64SyscallFrame, stack: &[u64]) -> SyscallResult {
        let mut pal = MockPal::new();
        let mut ob = ObjectManager::default();
        let mut ke = Dispatcher::default();
        let mut ps = ProcessManager::default();
        let mut io = IoManager::default();
        let mut cm = Registry::default();
        dispatch_syscall(
            ctx, f, stack, &mut pal, &mut ob, &mut ke, &mut ps, &mut io, &mut cm,
        )
    }

    #[test]
    fn unknown_syscall_rejected() {
        let profile = rustnt_abi::DEFAULT_BUILD_PROFILE;
        let ctx = make_ctx(&profile);
        let r = run(&ctx, &frame(0xDEAD, 0, 0, 0, 0), &[]);
        assert_eq!(r.status, STATUS_INVALID_SYSTEM_SERVICE);
    }

    #[test]
    fn close_invalid_handle() {
        let profile = rustnt_abi::DEFAULT_BUILD_PROFILE;
        let ctx = make_ctx(&profile);
        let r = run(&ctx, &frame(0x000F, 999, 0, 0, 0), &[]);
        assert_eq!(r.status, STATUS_INVALID_HANDLE);
    }

    #[test]
    fn allocate_invalid_user_range() {
        let profile = rustnt_abi::DEFAULT_BUILD_PROFILE;
        let ctx = make_ctx(&profile);
        let r = run(&ctx, &frame(0x0018, u64::MAX - 8, 64, 0, 0), &[]);
        assert_eq!(r.status, STATUS_ACCESS_VIOLATION);
    }

    #[test]
    fn allocate_and_free_virtual_memory() {
        let profile = rustnt_abi::DEFAULT_BUILD_PROFILE;
        let mut pal = MockPal::new();
        let domain = pal.domain_create(64).unwrap();
        let task = pal.task_create(domain).unwrap();
        let mut ob = ObjectManager::new();
        let mut ke = Dispatcher::new();
        let mut ps = ProcessManager::new();
        let mut io = IoManager::new();
        let mut cm = Registry::new();
        let token = rustnt_se::Token {
            user: rustnt_se::Sid::user(1000),
            groups: alloc::vec::Vec::new(),
            privileges: alloc::collections::BTreeSet::new(),
            exec_epoch: 0,
            cosm_user_sec: 1,
            cosm_exec_sec: 1,
            impersonation_level: None,
        };
        let (pid, _) = ps
            .create_process(&mut pal, &mut ob, &mut ke, 0, domain, token)
            .unwrap();
        let ctx = SyscallContext {
            profile: &profile,
            subject: SubjectRef {
                task,
                exec_epoch: 0,
            },
            pid,
            tid: 1,
            req_key: RequestKey {
                boot_epoch: 0,
                domain_epoch: 0,
                seq: 1,
            },
        };
        let r1 = dispatch_syscall(
            &ctx,
            &frame(0x0018, 0x10000, 0x1000, 0, 0),
            &[],
            &mut pal,
            &mut ob,
            &mut ke,
            &mut ps,
            &mut io,
            &mut cm,
        );
        assert_eq!(r1.status, STATUS_SUCCESS);
        let r2 = dispatch_syscall(
            &ctx,
            &frame(0x001E, 0x10000, 0, 0, 0),
            &[],
            &mut pal,
            &mut ob,
            &mut ke,
            &mut ps,
            &mut io,
            &mut cm,
        );
        assert_eq!(r2.status, STATUS_SUCCESS);
    }

    #[test]
    fn protect_virtual_memory_changes_protection() {
        let profile = rustnt_abi::DEFAULT_BUILD_PROFILE;
        let mut pal = MockPal::new();
        let domain = pal.domain_create(64).unwrap();
        let task = pal.task_create(domain).unwrap();
        let mut ob = ObjectManager::new();
        let mut ke = Dispatcher::new();
        let mut ps = ProcessManager::new();
        let mut io = IoManager::new();
        let mut cm = Registry::new();
        let token = rustnt_se::Token {
            user: rustnt_se::Sid::user(1000),
            groups: alloc::vec::Vec::new(),
            privileges: alloc::collections::BTreeSet::new(),
            exec_epoch: 0,
            cosm_user_sec: 1,
            cosm_exec_sec: 1,
            impersonation_level: None,
        };
        let (pid, _) = ps
            .create_process(&mut pal, &mut ob, &mut ke, 0, domain, token)
            .unwrap();
        let ctx = SyscallContext {
            profile: &profile,
            subject: SubjectRef {
                task,
                exec_epoch: 0,
            },
            pid,
            tid: 1,
            req_key: RequestKey {
                boot_epoch: 0,
                domain_epoch: 0,
                seq: 1,
            },
        };
        let alloc = dispatch_syscall(
            &ctx,
            &frame(0x0018, 0x10000, 0x1000, 0, 0),
            &[],
            &mut pal,
            &mut ob,
            &mut ke,
            &mut ps,
            &mut io,
            &mut cm,
        );
        assert_eq!(alloc.status, STATUS_SUCCESS);
        // Protect 0x10000..0x2000 as ReadOnly (a2=1), guard flag a3=1.
        let prot = dispatch_syscall(
            &ctx,
            &frame(0x0050, 0x10000, 0x1000, 1, 1),
            &[],
            &mut pal,
            &mut ob,
            &mut ke,
            &mut ps,
            &mut io,
            &mut cm,
        );
        assert_eq!(prot.status, STATUS_SUCCESS);
        assert_eq!(prot.information, 2); // previous protection: ReadWrite
                                         // Invalid protection code rejected.
        let bad = dispatch_syscall(
            &ctx,
            &frame(0x0050, 0x10000, 0x1000, 99, 0),
            &[],
            &mut pal,
            &mut ob,
            &mut ke,
            &mut ps,
            &mut io,
            &mut cm,
        );
        assert_eq!(bad.status, STATUS_INVALID_PARAMETER);
    }

    #[test]
    fn wait_for_multiple_objects_reads_handle_array_from_user_memory() {
        let profile = rustnt_abi::DEFAULT_BUILD_PROFILE;
        let mut pal = MockPal::new();
        let domain = pal.domain_create(64).unwrap();
        let task = pal.task_create(domain).unwrap();
        let mut ob = ObjectManager::new();
        let mut ke = Dispatcher::new();
        let mut ps = ProcessManager::new();
        let mut io = IoManager::new();
        let mut cm = Registry::new();
        let token = rustnt_se::Token {
            user: rustnt_se::Sid::user(1000),
            groups: alloc::vec::Vec::new(),
            privileges: alloc::collections::BTreeSet::new(),
            exec_epoch: 0,
            cosm_user_sec: 1,
            cosm_exec_sec: 1,
            impersonation_level: None,
        };
        let (pid, _) = ps
            .create_process(&mut pal, &mut ob, &mut ke, 0, domain, token)
            .unwrap();
        let ctx = SyscallContext {
            profile: &profile,
            subject: SubjectRef {
                task,
                exec_epoch: 0,
            },
            pid,
            tid: 1,
            req_key: RequestKey {
                boot_epoch: 0,
                domain_epoch: 0,
                seq: 1,
            },
        };
        // Allocate a user page, then create a signaled event.
        let alloc = dispatch_syscall(
            &ctx,
            &frame(0x0018, 0x10000, 0x1000, 0, 0),
            &[],
            &mut pal,
            &mut ob,
            &mut ke,
            &mut ps,
            &mut io,
            &mut cm,
        );
        assert_eq!(alloc.status, STATUS_SUCCESS);
        let event = dispatch_syscall(
            &ctx,
            &frame(0x0048, 0, 1, 0, 0),
            &[],
            &mut pal,
            &mut ob,
            &mut ke,
            &mut ps,
            &mut io,
            &mut cm,
        );
        assert_eq!(event.status, STATUS_SUCCESS);
        // Write the handle array into user memory via the AddressSpace API.
        ps.process_mut(pid)
            .unwrap()
            .address_space
            .write_user_memory(0x10000, &event.information.to_le_bytes())
            .unwrap();
        let wait = dispatch_syscall(
            &ctx,
            &frame(0x005B, 1, 0x10000, 1, 0),
            &[],
            &mut pal,
            &mut ob,
            &mut ke,
            &mut ps,
            &mut io,
            &mut cm,
        );
        assert_eq!(wait.status, STATUS_SUCCESS);
    }

    #[test]
    fn unimplemented_syscall_not_faked() {
        let profile = rustnt_abi::DEFAULT_BUILD_PROFILE;
        let ctx = make_ctx(&profile);
        let r = run(&ctx, &frame(0x0055, 0, 0, 0, 0), &[]);
        assert_eq!(r.status, STATUS_NOT_IMPLEMENTED);
    }
}
