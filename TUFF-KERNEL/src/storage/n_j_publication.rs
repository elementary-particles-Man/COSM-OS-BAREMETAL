use super::j_guard::{JStateBackend, JWriteGuardState};
use super::n_state::{NState, NStateBackend};
use alloc::vec::Vec;

#[derive(Debug, PartialEq, Eq)]
pub enum NPublicationKind<SetId> {
    HumanPending {
        candidate: SetId,
    },
    AutoCommitted {
        candidate: SetId,
        retained_old: SetId,
    },
}
#[derive(Debug, PartialEq, Eq)]
pub struct NJPublicationRecord<TxnId, NKey, JKey, SetId> {
    txn_id: TxnId,
    n_key: NKey,
    j_key: JKey,
    publication: NPublicationKind<SetId>,
    target_j_stamp: u64,
}
impl<T, N, J, S> NJPublicationRecord<T, N, J, S> {
    pub(crate) fn new_prepared(
        txn_id: T,
        n_key: N,
        j_key: J,
        publication: NPublicationKind<S>,
        target_j_stamp: u64,
    ) -> Self {
        Self {
            txn_id,
            n_key,
            j_key,
            publication,
            target_j_stamp,
        }
    }
    pub fn txn_id(&self) -> &T {
        &self.txn_id
    }
    pub fn n_key(&self) -> &N {
        &self.n_key
    }
    pub fn j_key(&self) -> &J {
        &self.j_key
    }
    pub fn publication(&self) -> &NPublicationKind<S> {
        &self.publication
    }
    pub fn target_j_stamp(&self) -> u64 {
        self.target_j_stamp
    }
}
pub trait NJPublicationJournal<T, N, J, S> {
    type Error;
    fn persist_prepared(&mut self, r: &NJPublicationRecord<T, N, J, S>) -> Result<(), Self::Error>;
    fn load_outstanding(&self) -> Result<Vec<NJPublicationRecord<T, N, J, S>>, Self::Error>;
    fn retire(&mut self, id: &T) -> Result<(), Self::Error>;
    fn has_outstanding_for_resource(&self, n_key: &N, j_key: &J) -> Result<bool, Self::Error>
    where
        N: PartialEq,
        J: PartialEq,
    {
        Ok(self
            .load_outstanding()?
            .iter()
            .any(|record| record.n_key() == n_key || record.j_key() == j_key))
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct PreparedNJPublication<T, N, J, S> {
    record: NJPublicationRecord<T, N, J, S>,
}
impl<T, N, J, S> PreparedNJPublication<T, N, J, S> {
    pub fn record(&self) -> &NJPublicationRecord<T, N, J, S> {
        &self.record
    }
    pub(crate) fn into_record(self) -> NJPublicationRecord<T, N, J, S> {
        self.record
    }

    pub(crate) fn into_auto_commit_reclaim_ticket(
        self,
        retained_old: S,
    ) -> AutoCommitReclaimTicket<T, S> {
        AutoCommitReclaimTicket {
            txn_id: self.record.txn_id,
            retained_old,
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum PrepareNJPublicationError<E, T, N, J, S> {
    Persist {
        error: E,
        record: NJPublicationRecord<T, N, J, S>,
    },
}
pub fn persist_n_j_publication_intent<T, N, J, S, Journal>(
    journal: &mut Journal,
    record: NJPublicationRecord<T, N, J, S>,
) -> Result<PreparedNJPublication<T, N, J, S>, PrepareNJPublicationError<Journal::Error, T, N, J, S>>
where
    Journal: NJPublicationJournal<T, N, J, S>,
{
    match journal.persist_prepared(&record) {
        Ok(()) => Ok(PreparedNJPublication { record }),
        Err(error) => Err(PrepareNJPublicationError::Persist { error, record }),
    }
}
fn references<S: PartialEq>(state: &NState<S>, candidate: &S) -> bool {
    state.committed() == candidate || state.pending().iter().any(|x| x == candidate)
}
#[derive(Debug, PartialEq, Eq)]
pub struct AutoCommitReclaimTicket<T, S> {
    txn_id: T,
    retained_old: S,
}
impl<T, S> AutoCommitReclaimTicket<T, S> {
    pub fn txn_id(&self) -> &T {
        &self.txn_id
    }
    pub fn retained_old(&self) -> &S {
        &self.retained_old
    }
}
pub trait RetainedOldReclaimer<S> {
    type Error;
    fn reclaim_retained_old(&mut self, set_id: &S) -> Result<(), Self::Error>;
}
#[derive(Debug, PartialEq, Eq)]
pub enum AutoCommitReclaimFinalizeError<R, J, T, S> {
    Reclaim {
        error: R,
        ticket: AutoCommitReclaimTicket<T, S>,
    },
    Retire {
        error: J,
        ticket: AutoCommitReclaimTicket<T, S>,
    },
}
pub fn finalize_auto_commit_reclaim<T, N, J, S, Journal, Reclaimer>(
    journal: &mut Journal,
    reclaimer: &mut Reclaimer,
    ticket: AutoCommitReclaimTicket<T, S>,
) -> Result<
    (),
    AutoCommitReclaimFinalizeError<
        Reclaimer::Error,
        <Journal as NJPublicationJournal<T, N, J, S>>::Error,
        T,
        S,
    >,
>
where
    Journal: NJPublicationJournal<T, N, J, S>,
    Reclaimer: RetainedOldReclaimer<S>,
{
    if let Err(error) = reclaimer.reclaim_retained_old(ticket.retained_old()) {
        return Err(AutoCommitReclaimFinalizeError::Reclaim { error, ticket });
    }
    match journal.retire(ticket.txn_id()) {
        Ok(()) => Ok(()),
        Err(error) => Err(AutoCommitReclaimFinalizeError::Retire { error, ticket }),
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NJPublicationRecoveryReport {
    pub unpublished_retired: usize,
    pub human_completed: usize,
    pub j_caught_up: usize,
    pub j_already_covered: usize,
}
pub struct NJPublicationRecoveryBatch<T, S> {
    pub report: NJPublicationRecoveryReport,
    pub auto_reclaim_tickets: Vec<AutoCommitReclaimTicket<T, S>>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum NJPublicationRecoveryError<JE, NE, T, N, J, S> {
    JournalLoad(JE),
    NLoad {
        error: NE,
        record: NJPublicationRecord<T, N, J, S>,
    },
    JLoad {
        error: super::j_guard::JGuardError,
        record: NJPublicationRecord<T, N, J, S>,
    },
    JStore {
        error: super::j_guard::JGuardError,
        record: NJPublicationRecord<T, N, J, S>,
    },
    RetireUnpublished {
        error: JE,
        record: NJPublicationRecord<T, N, J, S>,
    },
    RetireHuman {
        error: JE,
        record: NJPublicationRecord<T, N, J, S>,
    },
    AllocationFailure {
        record: NJPublicationRecord<T, N, J, S>,
    },
}
pub fn recover_outstanding_n_j_publications<T, N, J, S, Journal, NB, JB>(
    journal: &mut Journal,
    n_backend: &NB,
    j_backend: &mut JB,
) -> Result<
    NJPublicationRecoveryBatch<T, S>,
    NJPublicationRecoveryError<Journal::Error, NB::Error, T, N, J, S>,
>
where
    S: PartialEq,
    Journal: NJPublicationJournal<T, N, J, S>,
    NB: NStateBackend<N, S>,
    JB: JStateBackend<J>,
{
    let records = journal
        .load_outstanding()
        .map_err(NJPublicationRecoveryError::JournalLoad)?;
    let mut report = NJPublicationRecoveryReport {
        unpublished_retired: 0,
        human_completed: 0,
        j_caught_up: 0,
        j_already_covered: 0,
    };
    let mut tickets = Vec::new();
    for record in records {
        let candidate = match &record.publication {
            NPublicationKind::HumanPending { candidate }
            | NPublicationKind::AutoCommitted { candidate, .. } => candidate,
        };
        let state = match n_backend.load_state(record.n_key()) {
            Ok(state) => state,
            Err(error) => return Err(NJPublicationRecoveryError::NLoad { error, record }),
        };
        if !references(&state, candidate) {
            let id = record.txn_id();
            journal
                .retire(id)
                .map_err(|error| NJPublicationRecoveryError::RetireUnpublished { error, record })?;
            report.unpublished_retired += 1;
            continue;
        }
        let js = match j_backend.load_state(record.j_key()) {
            Ok(state) => state,
            Err(error) => return Err(NJPublicationRecoveryError::JLoad { error, record }),
        };
        let needs_j_store = match js.last_mutation_stamp {
            None => true,
            Some(existing) => existing < record.target_j_stamp,
        };
        if needs_j_store {
            if let Err(error) = j_backend.store_state(
                record.j_key(),
                JWriteGuardState {
                    last_mutation_stamp: Some(record.target_j_stamp),
                },
            ) {
                return Err(NJPublicationRecoveryError::JStore { error, record });
            }
            report.j_caught_up += 1
        } else {
            report.j_already_covered += 1
        }
        if matches!(record.publication, NPublicationKind::AutoCommitted { .. })
            && tickets.try_reserve(1).is_err()
        {
            return Err(NJPublicationRecoveryError::AllocationFailure { record });
        }
        match record.publication {
            NPublicationKind::HumanPending { .. } => {
                let id = record.txn_id();
                if let Err(error) = journal.retire(&id) {
                    return Err(NJPublicationRecoveryError::RetireHuman { error, record });
                }
                report.human_completed += 1
            }
            NPublicationKind::AutoCommitted { retained_old, .. } => {
                tickets.push(AutoCommitReclaimTicket {
                    txn_id: record.txn_id,
                    retained_old,
                });
            }
        }
    }
    Ok(NJPublicationRecoveryBatch {
        report,
        auto_reclaim_tickets: tickets,
    })
}
