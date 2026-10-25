use super::s::{
    authorize_same_secid, effective_permission, ExecSec, InternalDecision, OperationClass, SecId,
    SecPermission, UserSec,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SOperation {
    Read,
    Write,
    Export,
    Import,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SAuthDecision {
    Allow,
    DenySilent,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SAuthRequest {
    pub subject: KernelSubjectRef,
    pub resource: KernelResourceRef,
    pub operation: SOperation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelSubjectRef(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelResourceRef(u64);

pub(crate) struct ResolvedSubject<'a> {
    user_sec: &'a UserSec,
    exec_sec: &'a ExecSec,
    secid: SecId,
}

pub(crate) struct ResolvedResource {
    secid: SecId,
}

pub(crate) trait KernelAuthorityResolver {
    fn resolve_subject(&self, reference: KernelSubjectRef) -> Option<ResolvedSubject<'_>>;
    fn resolve_resource(&self, reference: KernelResourceRef) -> Option<ResolvedResource>;
}

struct UnavailableAuthorityResolver;

impl KernelAuthorityResolver for UnavailableAuthorityResolver {
    fn resolve_subject(&self, _reference: KernelSubjectRef) -> Option<ResolvedSubject<'_>> {
        None
    }

    fn resolve_resource(&self, _reference: KernelResourceRef) -> Option<ResolvedResource> {
        None
    }
}

static UNAVAILABLE_RESOLVER: UnavailableAuthorityResolver = UnavailableAuthorityResolver;

pub struct KernelSAuthorityApi {
    resolver: &'static dyn KernelAuthorityResolver,
}

impl KernelSAuthorityApi {
    pub const fn new() -> Self {
        Self {
            resolver: &UNAVAILABLE_RESOLVER,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_resolver(resolver: &'static dyn KernelAuthorityResolver) -> Self {
        Self { resolver }
    }

    fn authorize_resolved(
        &self,
        request: &SAuthRequest,
        subject: ResolvedSubject<'_>,
        resource: ResolvedResource,
    ) -> SAuthDecision {
        let same_secid = subject.secid == resource.secid;
        match request.operation {
            SOperation::Read if same_secid => map_decision(authorize_same_secid(
                OperationClass::Read,
                subject.user_sec,
                subject.exec_sec,
                resource.secid,
            )),
            SOperation::Write if same_secid => map_decision(authorize_same_secid(
                OperationClass::Write,
                subject.user_sec,
                subject.exec_sec,
                resource.secid,
            )),
            SOperation::Export => {
                if effective_permission(subject.user_sec, subject.exec_sec, resource.secid)
                    == SecPermission::Admin
                {
                    SAuthDecision::Allow
                } else {
                    SAuthDecision::DenySilent
                }
            }
            SOperation::Import => {
                if effective_permission(subject.user_sec, subject.exec_sec, resource.secid)
                    == SecPermission::Admin
                {
                    SAuthDecision::Allow
                } else {
                    SAuthDecision::DenySilent
                }
            }
            _ => SAuthDecision::DenySilent,
        }
    }
}

pub trait KernelSAuthority {
    fn authorize(&self, request: &SAuthRequest) -> SAuthDecision;
}

impl KernelSAuthority for KernelSAuthorityApi {
    fn authorize(&self, request: &SAuthRequest) -> SAuthDecision {
        let subject = match self.resolver.resolve_subject(request.subject) {
            Some(subject) => subject,
            None => return SAuthDecision::Unavailable,
        };
        let resource = match self.resolver.resolve_resource(request.resource) {
            Some(resource) => resource,
            None => return SAuthDecision::Unavailable,
        };
        self.authorize_resolved(request, subject, resource)
    }
}

fn map_decision(decision: InternalDecision) -> SAuthDecision {
    if decision == InternalDecision::Allow {
        SAuthDecision::Allow
    } else {
        SAuthDecision::DenySilent
    }
}

#[cfg(test)]
pub(crate) struct TestAuthorityResolver {
    pub subjects: [(u64, UserSec, ExecSec, SecId); 4],
    pub resources: [(u64, SecId); 4],
}

#[cfg(test)]
impl KernelAuthorityResolver for TestAuthorityResolver {
    fn resolve_subject(&self, reference: KernelSubjectRef) -> Option<ResolvedSubject<'_>> {
        self.subjects.iter().find_map(|(id, user, exec, secid)| {
            (*id == reference.0).then_some(ResolvedSubject {
                user_sec: user,
                exec_sec: exec,
                secid: *secid,
            })
        })
    }

    fn resolve_resource(&self, reference: KernelResourceRef) -> Option<ResolvedResource> {
        self.resources.iter().find_map(|(id, secid)| {
            (*id == reference.0).then_some(ResolvedResource { secid: *secid })
        })
    }
}

#[cfg(test)]
pub(crate) fn test_subject(id: u64) -> KernelSubjectRef {
    KernelSubjectRef(id)
}

#[cfg(test)]
pub(crate) fn test_resource(id: u64) -> KernelResourceRef {
    KernelResourceRef(id)
}
