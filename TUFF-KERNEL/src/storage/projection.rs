use super::genesis_identity::DataId;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InodeProjectionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionState {
    Active,
    Inaccessible,
    Detached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionError {
    Detached,
    Inaccessible,
    AlreadyDetached,
    MissingUnderlay,
    IdExhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InodeEntry {
    data_id: DataId,
    inode: InodeProjectionId,
}

/// Runtime projection identity, deliberately separate from View and Binding truth.
#[derive(Debug, Clone)]
pub struct Projection {
    view_id: ViewId,
    projection_id: ProjectionId,
    state: ProjectionState,
    next_inode: u64,
    inodes: Vec<InodeEntry>,
}

impl Projection {
    pub(crate) const fn attach(view_id: ViewId, projection_id: ProjectionId) -> Self {
        Self {
            view_id,
            projection_id,
            state: ProjectionState::Active,
            next_inode: 1,
            inodes: Vec::new(),
        }
    }

    pub const fn view_id(&self) -> ViewId { self.view_id }
    pub const fn projection_id(&self) -> ProjectionId { self.projection_id }
    pub const fn state(&self) -> ProjectionState { self.state }

    pub fn inode_for(&mut self, data_id: DataId) -> Result<InodeProjectionId, ProjectionError> {
        match self.state {
            ProjectionState::Detached => return Err(ProjectionError::Detached),
            ProjectionState::Inaccessible => return Err(ProjectionError::Inaccessible),
            ProjectionState::Active => {}
        }
        if let Some(entry) = self.inodes.iter().find(|entry| entry.data_id == data_id) {
            return Ok(entry.inode);
        }
        let inode = InodeProjectionId(self.next_inode);
        self.next_inode = self.next_inode.checked_add(1).ok_or(ProjectionError::Detached)?;
        self.inodes.push(InodeEntry { data_id, inode });
        Ok(inode)
    }

    pub fn authority_lost(&mut self) -> Result<(), ProjectionError> {
        if self.state == ProjectionState::Detached {
            return Err(ProjectionError::AlreadyDetached);
        }
        self.state = ProjectionState::Inaccessible;
        Ok(())
    }

    pub fn regrant(&mut self) -> Result<(), ProjectionError> {
        match self.state {
            ProjectionState::Inaccessible => {
                self.state = ProjectionState::Active;
                Ok(())
            }
            ProjectionState::Active => Ok(()),
            ProjectionState::Detached => Err(ProjectionError::Detached),
        }
    }

    pub fn resolve_underlay(&self) -> Result<(), ProjectionError> {
        match self.state {
            ProjectionState::Active => Ok(()),
            ProjectionState::Inaccessible => Err(ProjectionError::MissingUnderlay),
            ProjectionState::Detached => Err(ProjectionError::Detached),
        }
    }

    pub fn detach(&mut self) -> Result<(), ProjectionError> {
        if self.state == ProjectionState::Detached {
            return Err(ProjectionError::AlreadyDetached);
        }
        self.state = ProjectionState::Detached;
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct ProjectionRegistry { next_id: u64 }

impl ProjectionRegistry {
    pub const fn new() -> Self { Self { next_id: 1 } }

    pub fn attach(&mut self, view_id: ViewId) -> Result<Projection, ProjectionError> {
        let id = ProjectionId(self.next_id);
        self.next_id = self.next_id.checked_add(1).ok_or(ProjectionError::IdExhausted)?;
        Ok(Projection::attach(view_id, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inode_identity_is_stable_only_inside_projection_lifetime() {
        let mut projection = Projection::attach(ViewId(1), ProjectionId(7));
        assert_eq!(projection.inode_for(DataId(42)), Ok(InodeProjectionId(1)));
        assert_eq!(projection.inode_for(DataId(42)), Ok(InodeProjectionId(1)));
        projection.detach().unwrap();
        assert_eq!(projection.inode_for(DataId(42)), Err(ProjectionError::Detached));
    }

    #[test]
    fn authority_loss_is_inaccessible_without_underlay_fallback() {
        let mut projection = Projection::attach(ViewId(2), ProjectionId(8));
        projection.authority_lost().unwrap();
        assert_eq!(projection.inode_for(DataId(43)), Err(ProjectionError::Inaccessible));
        assert_eq!(projection.resolve_underlay(), Err(ProjectionError::MissingUnderlay));
        projection.regrant().unwrap();
        assert_eq!(projection.inode_for(DataId(43)), Ok(InodeProjectionId(1)));
        assert_eq!(projection.detach(), Ok(()));
        assert_eq!(projection.authority_lost(), Err(ProjectionError::AlreadyDetached));
    }
}
