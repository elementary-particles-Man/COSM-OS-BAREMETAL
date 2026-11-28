use super::genesis_identity::DataId;
use alloc::string::String;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymlinkError {
    NotVisible,
    NotAttached,
    TraversalEscape,
    Dangling,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symlink {
    pub data_id: DataId,
    pub target_path: String,
}

impl Symlink {
    pub fn resolve<F>(&self, attached: bool, visible: F) -> Result<DataId, SymlinkError>
    where
        F: FnOnce(&str) -> Option<DataId>,
    {
        if !attached {
            return Err(SymlinkError::NotAttached);
        }
        if self.target_path.is_empty() {
            return Err(SymlinkError::TraversalEscape);
        }
        visible(&self.target_path).ok_or(SymlinkError::NotVisible)
    }

    pub fn resolve_from_depth<F>(&self, attached: bool, current_depth: usize, visible: F) -> Result<DataId, SymlinkError>
    where
        F: FnOnce(&str) -> Option<DataId>,
    {
        if !attached { return Err(SymlinkError::NotAttached); }
        let parents = self.target_path.split('/').take_while(|part| *part == "..").count();
        if parents > current_depth { return Err(SymlinkError::TraversalEscape); }
        if self.target_path.is_empty() { return Err(SymlinkError::Dangling); }
        visible(&self.target_path).ok_or(SymlinkError::NotVisible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symlink_has_own_identity_and_never_auto_attaches() {
        let link = Symlink { data_id: DataId(9), target_path: String::from("../target") };
        assert_eq!(link.resolve(false, |_| Some(DataId(10))), Err(SymlinkError::NotAttached));
        assert_eq!(link.resolve(true, |_| None), Err(SymlinkError::NotVisible));
        assert_eq!(link.resolve(true, |path| (path == "../target").then_some(DataId(10))), Ok(DataId(10)));
    }
}
