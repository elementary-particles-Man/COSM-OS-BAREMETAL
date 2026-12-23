#![no_std]
extern crate alloc;

pub use rustnt_abi as abi;
pub use rustnt_cm as cm;
pub use rustnt_io as io;
pub use rustnt_ipc as ipc;
pub use rustnt_ke as ke;
pub use rustnt_loader as loader;
pub use rustnt_mm as mm;
pub use rustnt_ob as ob;
pub use rustnt_pal as pal;
pub use rustnt_ps as ps;
pub use rustnt_recovery as recovery;
pub use rustnt_se as se;
pub use rustnt_syscall as syscall;
pub use rustnt_xwin_bridge as xwin_bridge;

pub struct RustNtExecutive {
    pub profile: abi::BuildProfile,
    pub ob: ob::ObjectManager,
    pub ke: ke::Dispatcher,
    pub ps: ps::ProcessManager,
    pub io: io::IoManager,
    pub cm: cm::Registry,
    pub ipc: ipc::IpcManager,
    pub revoke: se::RevokeCoordinator,
    pub supervisor: recovery::DomainSupervisor,
    pub windows: xwin_bridge::WindowManager,
}

impl RustNtExecutive {
    pub fn new(boot_epoch: u64, profile: abi::BuildProfile) -> Self {
        Self {
            profile,
            ob: ob::ObjectManager::default(),
            ke: ke::Dispatcher::default(),
            ps: ps::ProcessManager::default(),
            io: io::IoManager::default(),
            cm: cm::Registry::default(),
            ipc: ipc::IpcManager::default(),
            revoke: se::RevokeCoordinator::new(0),
            supervisor: recovery::DomainSupervisor::new(boot_epoch),
            windows: xwin_bridge::WindowManager::default(),
        }
    }

    pub fn boot(
        &mut self,
        pal: &mut dyn pal::Pal,
        quota_pages: u64,
    ) -> Result<pal::ResourceRef, abi::NtStatus> {
        self.supervisor.start_domain(pal, quota_pages)
    }

    pub fn next_key(&mut self) -> pal::RequestKey {
        self.supervisor.next_request_key()
    }

    pub fn trigger_revoke(
        &mut self,
        pal: &mut dyn pal::Pal,
        new_epoch: u64,
    ) -> Result<u64, abi::NtStatus> {
        self.revoke.trigger_revoke(pal, new_epoch)
    }

    pub fn dispatch(
        &mut self,
        pal: &mut dyn pal::Pal,
        subject: pal::SubjectRef,
        pid: u64,
        tid: u64,
        frame: &abi::X64SyscallFrame,
        stack_args: &[u64],
    ) -> syscall::SyscallResult {
        let req_key = self.next_key();
        let ctx = syscall::SyscallContext {
            profile: &self.profile,
            subject,
            pid,
            tid,
            req_key,
        };
        syscall::dispatch_syscall(
            &ctx,
            frame,
            stack_args,
            pal,
            &mut self.ob,
            &mut self.ke,
            &mut self.ps,
            &mut self.io,
            &mut self.cm,
        )
    }

    pub fn recover_domain_panic(
        &mut self,
        pal: &mut dyn pal::Pal,
        quota_pages: u64,
    ) -> Result<pal::ResourceRef, abi::NtStatus> {
        self.supervisor.handle_domain_panic(pal, quota_pages)
    }
}
