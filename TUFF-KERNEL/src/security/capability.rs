#[derive(Debug, PartialEq, Eq)]
pub struct KernelArtifactIdentity {
    pub build_name: &'static str,
    pub build_revision: &'static str,
    pub boot_chain_trusted: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FaultPolicy {
    HaltAndLog,
    HaltSilent,
}

pub fn default_fault_policy() -> FaultPolicy {
    FaultPolicy::HaltAndLog
}
