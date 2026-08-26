use super::n_auto_commit::NAutoCommitPolicy;
use super::n_state::NCrPolicy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NModePolicy {
    HumanCr(NCrPolicy),
    AutoCommit(NAutoCommitPolicy),
}
