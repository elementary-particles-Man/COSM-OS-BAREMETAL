use super::n_state::NFactor;
use alloc::vec::Vec;

#[derive(Debug, PartialEq, Eq)]
pub struct VerifiedCandidate<SetId, RecoveryId> {
    set_id: SetId,
    recovery_id: RecoveryId,
}

impl<SetId, RecoveryId> VerifiedCandidate<SetId, RecoveryId> {
    pub(crate) fn from_verified_parts(set_id: SetId, recovery_id: RecoveryId) -> Self {
        Self {
            set_id,
            recovery_id,
        }
    }
    pub fn set_id(&self) -> &SetId {
        &self.set_id
    }
    pub fn recovery_id(&self) -> &RecoveryId {
        &self.recovery_id
    }
    pub(crate) fn into_parts(self) -> (SetId, RecoveryId) {
        (self.set_id, self.recovery_id)
    }
}

pub trait VerifiedCandidateProducer<Payload, SetId, RecoveryId> {
    type Error;
    fn prepare_verified_candidate(
        &mut self,
        payload: Payload,
        factor: NFactor,
    ) -> Result<VerifiedCandidate<SetId, RecoveryId>, Self::Error>;
}

pub trait CandidateRecoveryCatalog<SetId, RecoveryId> {
    type Error;
    fn load_outstanding(&self) -> Result<Vec<VerifiedCandidate<SetId, RecoveryId>>, Self::Error>;
    fn retire(&mut self, recovery_id: &RecoveryId) -> Result<(), Self::Error>;
}

pub trait CandidateReferenceResolver<SetId> {
    type Error;
    fn is_referenced(&self, set_id: &SetId) -> Result<bool, Self::Error>;
}

pub trait CandidateReclaimer<SetId, RecoveryId> {
    type Error;
    fn reclaim_unreferenced(
        &mut self,
        candidate: &VerifiedCandidate<SetId, RecoveryId>,
    ) -> Result<(), Self::Error>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CandidateRecoveryReport {
    pub referenced_retired: usize,
    pub unreferenced_reclaimed: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CandidateFinalizeError<CatalogError, SetId, RecoveryId> {
    Retire {
        error: CatalogError,
        candidate: VerifiedCandidate<SetId, RecoveryId>,
    },
}
#[derive(Debug, PartialEq, Eq)]
pub enum CandidateAbandonError<CatalogError, ReclaimError, SetId, RecoveryId> {
    Reclaim {
        error: ReclaimError,
        candidate: VerifiedCandidate<SetId, RecoveryId>,
    },
    Retire {
        error: CatalogError,
        candidate: VerifiedCandidate<SetId, RecoveryId>,
    },
}
#[derive(Debug, PartialEq, Eq)]
pub enum CandidateRecoveryError<ReferenceError, CatalogError, ReclaimError, SetId, RecoveryId> {
    Load(CatalogError),
    Reference {
        error: ReferenceError,
        candidate: VerifiedCandidate<SetId, RecoveryId>,
    },
    Reclaim {
        error: ReclaimError,
        candidate: VerifiedCandidate<SetId, RecoveryId>,
    },
    RetireReferenced {
        error: CatalogError,
        candidate: VerifiedCandidate<SetId, RecoveryId>,
    },
    RetireReclaimed {
        error: CatalogError,
        candidate: VerifiedCandidate<SetId, RecoveryId>,
    },
}

pub fn finalize_referenced_candidate<SetId, RecoveryId, Catalog>(
    catalog: &mut Catalog,
    candidate: VerifiedCandidate<SetId, RecoveryId>,
) -> Result<(), CandidateFinalizeError<Catalog::Error, SetId, RecoveryId>>
where
    Catalog: CandidateRecoveryCatalog<SetId, RecoveryId>,
{
    let recovery_id = candidate.recovery_id();
    catalog
        .retire(recovery_id)
        .map_err(|error| CandidateFinalizeError::Retire { error, candidate })
}

pub fn abandon_unreferenced_candidate<SetId, RecoveryId, Catalog, Reclaimer>(
    catalog: &mut Catalog,
    reclaimer: &mut Reclaimer,
    candidate: VerifiedCandidate<SetId, RecoveryId>,
) -> Result<(), CandidateAbandonError<Catalog::Error, Reclaimer::Error, SetId, RecoveryId>>
where
    Catalog: CandidateRecoveryCatalog<SetId, RecoveryId>,
    Reclaimer: CandidateReclaimer<SetId, RecoveryId>,
{
    if let Err(error) = reclaimer.reclaim_unreferenced(&candidate) {
        return Err(CandidateAbandonError::Reclaim { error, candidate });
    }
    let recovery_id = candidate.recovery_id();
    catalog
        .retire(recovery_id)
        .map_err(|error| CandidateAbandonError::Retire { error, candidate })
}

pub fn recover_outstanding_candidates<SetId, RecoveryId, Catalog, Resolver, Reclaimer>(
    catalog: &mut Catalog,
    resolver: &Resolver,
    reclaimer: &mut Reclaimer,
) -> Result<
    CandidateRecoveryReport,
    CandidateRecoveryError<Resolver::Error, Catalog::Error, Reclaimer::Error, SetId, RecoveryId>,
>
where
    Catalog: CandidateRecoveryCatalog<SetId, RecoveryId>,
    Resolver: CandidateReferenceResolver<SetId>,
    Reclaimer: CandidateReclaimer<SetId, RecoveryId>,
{
    let candidates = catalog
        .load_outstanding()
        .map_err(CandidateRecoveryError::Load)?;
    let mut report = CandidateRecoveryReport {
        referenced_retired: 0,
        unreferenced_reclaimed: 0,
    };
    for candidate in candidates {
        let referenced = match resolver.is_referenced(candidate.set_id()) {
            Ok(value) => value,
            Err(error) => return Err(CandidateRecoveryError::Reference { error, candidate }),
        };
        if referenced {
            let recovery_id = candidate.recovery_id();
            catalog
                .retire(recovery_id)
                .map_err(|error| CandidateRecoveryError::RetireReferenced { error, candidate })?;
            report.referenced_retired += 1;
        } else {
            if let Err(error) = reclaimer.reclaim_unreferenced(&candidate) {
                return Err(CandidateRecoveryError::Reclaim { error, candidate });
            }
            let recovery_id = candidate.recovery_id();
            catalog
                .retire(recovery_id)
                .map_err(|error| CandidateRecoveryError::RetireReclaimed { error, candidate })?;
            report.unreferenced_reclaimed += 1;
        }
    }
    Ok(report)
}
