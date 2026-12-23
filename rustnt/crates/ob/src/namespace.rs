use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

use super::{HandleTable, NtObjectId, ObjectKind, ObjectManager};
use rustnt_abi::{
    Handle, NtStatus, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER,
    STATUS_OBJECT_NAME_COLLISION, STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_TYPE_MISMATCH,
};

pub struct NamespaceResolver {
    pub entries: BTreeMap<String, NtObjectId>,
    pub lower_index: BTreeMap<String, String>,
    pub links: BTreeMap<String, String>,
}

impl NamespaceResolver {
    pub const MAX_PATH_DEPTH: usize = 32;
    pub const MAX_LINK_DEPTH: usize = 8;

    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            lower_index: BTreeMap::new(),
            links: BTreeMap::new(),
        }
    }

    fn ascii_lower(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for b in s.bytes() {
            if b.is_ascii_uppercase() {
                out.push((b + 32) as char);
            } else {
                out.push(b as char);
            }
        }
        out
    }

    fn validate_path(path: &str) -> Result<(), NtStatus> {
        if path.is_empty() {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if path.contains('\0') {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let mut depth: usize = 0;
        let mut segments: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut has_content = false;
        let mut first = true;
        for ch in path.chars() {
            if ch == '/' || ch == '\\' {
                if !has_content {
                    if first {
                        first = false;
                        continue;
                    }
                    return Err(STATUS_INVALID_PARAMETER);
                }
                segments.push(cur.clone());
                cur.clear();
                has_content = false;
                first = false;
            } else {
                cur.push(ch);
                has_content = true;
                first = false;
            }
        }
        if has_content {
            segments.push(cur.clone());
        } else {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if segments.is_empty() {
            return Err(STATUS_INVALID_PARAMETER);
        }
        for seg in &segments {
            if seg.is_empty() || seg.as_str() == "." || seg.as_str() == ".." {
                return Err(STATUS_INVALID_PARAMETER);
            }
            depth += 1;
            if depth > Self::MAX_PATH_DEPTH {
                return Err(STATUS_INVALID_PARAMETER);
            }
        }
        Ok(())
    }

    fn normalize_join(base: &str, path: &str) -> Result<String, NtStatus> {
        if path.starts_with('/') || path.starts_with('\\') {
            return Ok(String::from(path));
        }
        if base.is_empty() {
            return Ok(String::from(path));
        }
        let mut joined = String::new();
        joined.push_str(base);
        if !base.ends_with('/') && !base.ends_with('\\') {
            joined.push('\\');
        }
        joined.push_str(path);
        Ok(joined)
    }

    pub fn register(
        &mut self,
        ob: &mut ObjectManager,
        path: &str,
        id: NtObjectId,
        case_sensitive: bool,
    ) -> Result<(), NtStatus> {
        Self::validate_path(path)?;
        let lower = Self::ascii_lower(path);
        if case_sensitive {
            if self.entries.contains_key(path) {
                return Err(STATUS_OBJECT_NAME_COLLISION);
            }
        } else {
            if self.lower_index.contains_key(&lower) {
                return Err(STATUS_OBJECT_NAME_COLLISION);
            }
        }
        ob.add_ref(id)?;
        self.entries.insert(String::from(path), id);
        self.lower_index.insert(lower, String::from(path));
        Ok(())
    }

    pub fn register_link(&mut self, from: &str, to: &str) -> Result<(), NtStatus> {
        Self::validate_path(from)?;
        Self::validate_path(to)?;
        if from == to {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let mut visited: BTreeSet<String> = BTreeSet::new();
        let mut cur = String::from(to);
        while let Some(next) = self.links.get(&cur) {
            if !visited.insert(cur.clone()) {
                return Err(STATUS_INVALID_PARAMETER);
            }
            if next.as_str() == from {
                return Err(STATUS_INVALID_PARAMETER);
            }
            cur = next.clone();
            if visited.len() > Self::MAX_LINK_DEPTH {
                return Err(STATUS_INVALID_PARAMETER);
            }
        }
        if self.links.contains_key(from) {
            return Err(STATUS_OBJECT_NAME_COLLISION);
        }
        self.links.insert(String::from(from), String::from(to));
        Ok(())
    }

    pub fn resolve(
        &self,
        ob: &mut ObjectManager,
        root_handle: Option<Handle>,
        handles: Option<&HandleTable>,
        path: &str,
        case_sensitive: bool,
        expected_kind: Option<ObjectKind>,
    ) -> Result<NtObjectId, NtStatus> {
        if path.is_empty() || path.contains('\0') {
            return Err(STATUS_INVALID_PARAMETER);
        }
        Self::validate_path(path)?;

        let mut full_path: String;
        if let Some(h) = root_handle {
            let ht = match handles {
                Some(t) => t,
                None => return Err(STATUS_INVALID_HANDLE),
            };
            let root_id = {
                let entry = ht.lookup(h)?;
                entry.object
            };
            if !ob.is_alive(root_id) {
                return Err(STATUS_INVALID_HANDLE);
            }
            let base = match ob.get(root_id).and_then(|hdr| hdr.name.clone()) {
                Some(n) if !n.is_empty() => n,
                _ => return Err(STATUS_INVALID_HANDLE),
            };
            full_path = Self::normalize_join(&base, path)?;
        } else {
            full_path = String::from(path);
        }

        let mut visited: BTreeSet<String> = BTreeSet::new();
        let mut depth: usize = 0;
        loop {
            if !visited.insert(full_path.clone()) {
                return Err(STATUS_INVALID_PARAMETER);
            }
            let link_target: Option<String> = if case_sensitive {
                self.links.get(&full_path).cloned()
            } else {
                let lower = Self::ascii_lower(&full_path);
                let mut found = None;
                for (k, v) in self.links.iter() {
                    if Self::ascii_lower(k) == lower {
                        found = Some(v.clone());
                        break;
                    }
                }
                found
            };
            match link_target {
                Some(target) => {
                    depth += 1;
                    if depth > Self::MAX_LINK_DEPTH {
                        return Err(STATUS_INVALID_PARAMETER);
                    }
                    full_path = target;
                    continue;
                }
                None => break,
            }
        }

        let id: NtObjectId = if case_sensitive {
            match self.entries.get(&full_path) {
                Some(&id) => id,
                None => return Err(STATUS_OBJECT_NAME_NOT_FOUND),
            }
        } else {
            let lower = Self::ascii_lower(&full_path);
            match self.lower_index.get(&lower) {
                Some(canon) => match self.entries.get(canon) {
                    Some(&id) => id,
                    None => return Err(STATUS_OBJECT_NAME_NOT_FOUND),
                },
                None => return Err(STATUS_OBJECT_NAME_NOT_FOUND),
            }
        };

        if !ob.is_alive(id) {
            return Err(STATUS_OBJECT_NAME_NOT_FOUND);
        }
        if let Some(kind) = expected_kind {
            let actual = ob.get(id).map(|hdr| hdr.kind);
            if actual != Some(kind) {
                return Err(STATUS_OBJECT_TYPE_MISMATCH);
            }
        }
        ob.add_ref(id)?;
        Ok(id)
    }

    pub fn unregister(&mut self, ob: &mut ObjectManager, path: &str) -> Result<bool, NtStatus> {
        if let Some((_, id)) = self.entries.remove_entry(path) {
            let lower = Self::ascii_lower(path);
            self.lower_index.remove(&lower);
            ob.release_ref(id)?;
            Ok(true)
        } else {
            let lower = Self::ascii_lower(path);
            if let Some(canon) = self.lower_index.remove(&lower) {
                if let Some((_, id)) = self.entries.remove_entry(&canon) {
                    ob.release_ref(id)?;
                    return Ok(true);
                }
            }
            Ok(false)
        }
    }
}

impl Default for NamespaceResolver {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    fn make_ob_with(kind: ObjectKind, name: Option<String>) -> (ObjectManager, NtObjectId) {
        let mut ob = ObjectManager::new();
        let id = ob.create_object(kind, name, None, 0).unwrap();
        (ob, id)
    }

    #[test]
    fn case_sensitive_vs_insensitive_resolution() {
        let (mut ob, id) = make_ob_with(ObjectKind::Directory, Some(String::from(r"\Root\Dir")));
        let mut ns = NamespaceResolver::new();
        ns.register(&mut ob, r"\Root\Dir", id, false).unwrap();
        let r1 = ns
            .resolve(&mut ob, None, None, r"\root\dir", false, None)
            .unwrap();
        assert_eq!(r1, id);
        let err = ns
            .resolve(&mut ob, None, None, r"\root\dir", true, None)
            .unwrap_err();
        assert_eq!(err, STATUS_OBJECT_NAME_NOT_FOUND);
        let r2 = ns
            .resolve(&mut ob, None, None, r"\Root\Dir", true, None)
            .unwrap();
        assert_eq!(r2, id);
    }

    #[test]
    fn root_handle_relative_resolution() {
        let (mut ob, root_id) = make_ob_with(ObjectKind::Directory, Some(String::from(r"\Root")));
        let child = ob
            .create_object(
                ObjectKind::File,
                Some(String::from(r"\Root\Child")),
                None,
                0,
            )
            .unwrap();
        let mut ns = NamespaceResolver::new();
        ns.register(&mut ob, r"\Root", root_id, true).unwrap();
        ns.register(&mut ob, r"\Root\Child", child, true).unwrap();
        let mut ht = HandleTable::new();
        let h: Handle = ht.insert(&mut ob, root_id, 0, 0).unwrap();
        let r = ns
            .resolve(&mut ob, Some(h), Some(&ht), r"Child", true, None)
            .unwrap();
        assert_eq!(r, child);
        let err = ns
            .resolve(&mut ob, Some(999u64), Some(&ht), r"Child", true, None)
            .unwrap_err();
        assert_eq!(err, STATUS_INVALID_HANDLE);
    }

    #[test]
    fn rejects_traversal_null_byte_and_deep_path() {
        let (mut ob, id) = make_ob_with(ObjectKind::Directory, Some(String::from(r"\A")));
        let mut ns = NamespaceResolver::new();
        assert_eq!(
            ns.register(&mut ob, r"\A\..\B", id, true).unwrap_err(),
            STATUS_INVALID_PARAMETER
        );
        assert_eq!(
            ns.register(&mut ob, "\\A\0B", id, true).unwrap_err(),
            STATUS_INVALID_PARAMETER
        );
        let mut deep = String::from("\\");
        for i in 0..(NamespaceResolver::MAX_PATH_DEPTH + 1) {
            if i > 0 {
                deep.push('\\');
            }
            deep.push_str(&format!("S{}", i));
        }
        assert_eq!(
            ns.register(&mut ob, &deep, id, true).unwrap_err(),
            STATUS_INVALID_PARAMETER
        );
        assert_eq!(
            ns.resolve(&mut ob, None, None, r"\A\..\B", true, None)
                .unwrap_err(),
            STATUS_INVALID_PARAMETER
        );
    }

    #[test]
    fn rejects_symlink_cycle() {
        let mut ns = NamespaceResolver::new();
        ns.register_link(r"\A", r"\B").unwrap();
        assert_eq!(
            ns.register_link(r"\B", r"\A").unwrap_err(),
            STATUS_INVALID_PARAMETER
        );
        assert_eq!(
            ns.register_link(r"\X", r"\X").unwrap_err(),
            STATUS_INVALID_PARAMETER
        );
    }

    #[test]
    fn resolution_acquires_live_ref_preventing_uaf() {
        let (mut ob, id) = make_ob_with(ObjectKind::File, Some(String::from(r"\File")));
        let mut ns = NamespaceResolver::new();
        ns.register(&mut ob, r"\File", id, true).unwrap();
        ob.release_ref(id).unwrap();
        let r = ns
            .resolve(&mut ob, None, None, r"\File", true, None)
            .unwrap();
        assert_eq!(r, id);
        assert!(ob.is_alive(id));
        ob.release_ref(id).unwrap();
        assert!(ob.is_alive(id));
    }

    #[test]
    fn type_mismatch_rejected() {
        let (mut ob, id) = make_ob_with(ObjectKind::File, Some(String::from(r"\File")));
        let mut ns = NamespaceResolver::new();
        ns.register(&mut ob, r"\File", id, true).unwrap();
        let err = ns
            .resolve(
                &mut ob,
                None,
                None,
                r"\File",
                true,
                Some(ObjectKind::Directory),
            )
            .unwrap_err();
        assert_eq!(err, STATUS_OBJECT_TYPE_MISMATCH);
        let ok = ns
            .resolve(&mut ob, None, None, r"\File", true, Some(ObjectKind::File))
            .unwrap();
        assert_eq!(ok, id);
    }
}
