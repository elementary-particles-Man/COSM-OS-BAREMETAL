use super::genesis_identity::DataId;
use alloc::string::String;
use alloc::vec::Vec;

/// The authoritative namespace key from V3. A path is never stored as identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BindingKey {
    pub view_id: u64,
    pub binding_domain_id: u64,
    pub parent_directory_data_id: DataId,
    pub local_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingObjectKind {
    File,
    Directory,
    MountEntry,
    Symlink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingDomain {
    pub id: u64,
    pub secid: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingRecord {
    pub key: BindingKey,
    pub target_data_id: DataId,
    pub target_secid: u8,
    pub target_kind: BindingObjectKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingError {
    EmptyName,
    DuplicateKey,
    DomainSecurityMismatch,
    DirectoryMultipleParents,
    MountEntryMultipleParents,
    DirectoryHardlink,
    MountEntryHardlink,
    Missing,
}

/// Namespace truth. It is intentionally independent of FIC and runtime projections.
#[derive(Debug, Default, Clone)]
pub struct BindingTable {
    records: Vec<BindingRecord>,
}

impl BindingTable {
    pub const fn new() -> Self {
        Self { records: Vec::new() }
    }

    pub fn bind(
        &mut self,
        domain: BindingDomain,
        key: BindingKey,
        target_data_id: DataId,
        target_secid: u8,
        target_kind: BindingObjectKind,
    ) -> Result<(), BindingError> {
        if key.local_name.is_empty() {
            return Err(BindingError::EmptyName);
        }
        if key.binding_domain_id != domain.id || target_secid != domain.secid {
            return Err(BindingError::DomainSecurityMismatch);
        }
        if self.records.iter().any(|record| record.key == key) {
            return Err(BindingError::DuplicateKey);
        }
        let mut same_target = self
            .records
            .iter()
            .filter(|record| record.target_data_id == target_data_id);
        if target_kind == BindingObjectKind::Directory
            && same_target.clone().any(|record| record.target_kind == target_kind)
        {
            return Err(BindingError::DirectoryHardlink);
        }
        if target_kind == BindingObjectKind::MountEntry
            && same_target.any(|record| record.target_kind == target_kind)
        {
            return Err(BindingError::MountEntryHardlink);
        }
        self.records.push(BindingRecord {
            key,
            target_data_id,
            target_secid,
            target_kind,
        });
        Ok(())
    }

    pub fn unbind(&mut self, key: &BindingKey) -> Result<BindingRecord, BindingError> {
        let index = self
            .records
            .iter()
            .position(|record| &record.key == key)
            .ok_or(BindingError::Missing)?;
        Ok(self.records.remove(index))
    }

    pub fn resolve(&self, key: &BindingKey) -> Result<DataId, BindingError> {
        self.records
            .iter()
            .find(|record| &record.key == key)
            .map(|record| record.target_data_id)
            .ok_or(BindingError::Missing)
    }

    pub fn records(&self) -> &[BindingRecord] {
        &self.records
    }

    pub fn visible_count(&self, view_id: u64, target: DataId) -> usize {
        self.records
            .iter()
            .filter(|record| record.key.view_id == view_id && record.target_data_id == target)
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FicKey {
    pub view_id: u64,
    pub binding_domain_id: u64,
    pub parent_directory_data_id: DataId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FicDirent {
    pub local_name: String,
    pub target_data_id: DataId,
}

/// Rebuildable acceleration cache. It contains no authority or object truth.
#[derive(Debug, Default, Clone)]
pub struct FicCache {
    entries: Vec<(FicKey, Vec<FicDirent>)>,
}

impl FicCache {
    pub fn rebuild(table: &BindingTable) -> Self {
        let mut cache = Self::default();
        for record in table.records() {
            let key = FicKey {
                view_id: record.key.view_id,
                binding_domain_id: record.key.binding_domain_id,
                parent_directory_data_id: record.key.parent_directory_data_id,
            };
            if let Some((_, dirents)) = cache.entries.iter_mut().find(|(candidate, _)| *candidate == key) {
                dirents.push(FicDirent {
                    local_name: record.key.local_name.clone(),
                    target_data_id: record.target_data_id,
                });
            } else {
                cache.entries.push((key, alloc::vec![FicDirent {
                    local_name: record.key.local_name.clone(),
                    target_data_id: record.target_data_id,
                }]));
            }
        }
        cache
    }

    pub fn lookup(&self, key: &FicKey, name: &str) -> Option<DataId> {
        self.entries
            .iter()
            .find(|(candidate, _)| candidate == key)
            .and_then(|(_, dirents)| dirents.iter().find(|entry| entry.local_name == name))
            .map(|entry| entry.target_data_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> BindingKey {
        BindingKey {
            view_id: 1,
            binding_domain_id: 7,
            parent_directory_data_id: DataId(10),
            local_name: String::from(name),
        }
    }

    #[test]
    fn authoritative_binding_resolves_and_fic_rebuilds() {
        let mut table = BindingTable::new();
        let domain = BindingDomain { id: 7, secid: 3 };
        table
            .bind(domain, key("alpha"), DataId(20), 3, BindingObjectKind::File)
            .unwrap();
        assert_eq!(table.resolve(&key("alpha")), Ok(DataId(20)));
        assert_eq!(table.visible_count(1, DataId(20)), 1);
        let fic = FicCache::rebuild(&table);
        let fic_key = FicKey {
            view_id: 1,
            binding_domain_id: 7,
            parent_directory_data_id: DataId(10),
        };
        assert_eq!(fic.lookup(&fic_key, "alpha"), Some(DataId(20)));
    }

    #[test]
    fn security_homogeneity_and_directory_hardlinks_are_rejected() {
        let mut table = BindingTable::new();
        let domain = BindingDomain { id: 7, secid: 3 };
        assert_eq!(
            table.bind(domain, key("bad"), DataId(20), 4, BindingObjectKind::File),
            Err(BindingError::DomainSecurityMismatch)
        );
        table
            .bind(domain, key("dir"), DataId(21), 3, BindingObjectKind::Directory)
            .unwrap();
        let mut second = key("dir2");
        second.parent_directory_data_id = DataId(11);
        assert_eq!(
            table.bind(domain, second, DataId(21), 3, BindingObjectKind::Directory),
            Err(BindingError::DirectoryHardlink)
        );
    }
}
