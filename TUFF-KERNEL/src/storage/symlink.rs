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
        self.resolve_from_depth(attached, 0, visible)
    }

    pub fn resolve_from_depth<F>(&self, attached: bool, current_depth: usize, visible: F) -> Result<DataId, SymlinkError>
    where
        F: FnOnce(&str) -> Option<DataId>,
    {
        if !attached { return Err(SymlinkError::NotAttached); }
        if self.target_path.is_empty() { return Err(SymlinkError::Dangling); }
        let mut depth = current_depth;
        for part in self.target_path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if depth == 0 { return Err(SymlinkError::TraversalEscape); }
                    depth -= 1;
                }
                _ => depth = depth.saturating_add(1),
            }
        }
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
        assert_eq!(link.resolve(true, |_| None), Err(SymlinkError::TraversalEscape));
        assert_eq!(link.resolve_from_depth(true, 1, |path| (path == "../target").then_some(DataId(10))), Ok(DataId(10)));
        let escape = Symlink { data_id: DataId(11), target_path: String::from("a/../../target") };
        assert_eq!(escape.resolve(true, |_| Some(DataId(12))), Err(SymlinkError::TraversalEscape));
    }
}
