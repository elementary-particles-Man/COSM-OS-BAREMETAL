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
pub struct AuthoritativeObject {
    pub data_id: DataId,
    pub secid: u8,
    pub kind: BindingObjectKind,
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
    MissingParent,
    ParentNotDirectory,
    UnknownObject,
    ConflictingObjectState,
    LinkRequiresFile,
    CrossViewOrDomain,
    DirectoryCycle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReclassificationError {
    SourceDenied,
    DestinationDenied,
    MissingTarget,
    MixedSourceSecurity,
    DestinationCollision,
    DestinationDomainAuthority,
}

/// Namespace truth. It is intentionally independent of FIC and runtime projections.
#[derive(Debug, Default, Clone)]
pub struct BindingTable {
    records: Vec<BindingRecord>,
    objects: Vec<AuthoritativeObject>,
    domains: Vec<BindingDomain>,
}

impl BindingTable {
    pub const fn new() -> Self {
        Self { records: Vec::new(), objects: Vec::new(), domains: Vec::new() }
    }

    pub fn register_domain(&mut self, domain: BindingDomain) -> Result<(), BindingError> {
        if let Some(existing) = self.domains.iter().find(|candidate| candidate.id == domain.id) {
            return if *existing == domain { Ok(()) } else { Err(BindingError::DomainSecurityMismatch) };
        }
        self.domains.push(domain);
        Ok(())
    }

    pub fn authoritative_domain(&self, id: u64) -> Option<BindingDomain> {
        self.domains.iter().find(|domain| domain.id == id).copied()
    }

    pub fn register_object(&mut self, object: AuthoritativeObject) -> Result<(), BindingError> {
        if let Some(existing) = self.objects.iter().find(|candidate| candidate.data_id == object.data_id) {
            return if *existing == object { Ok(()) } else { Err(BindingError::ConflictingObjectState) };
        }
        self.objects.push(object);
        Ok(())
    }

    pub fn bind(
        &mut self,
        domain: BindingDomain,
        key: BindingKey,
        target_data_id: DataId,
    ) -> Result<(), BindingError> {
        let domain = if self.domains.is_empty() {
            domain
        } else {
            self.domains.iter().find(|candidate| candidate.id == domain.id).copied()
                .ok_or(BindingError::DomainSecurityMismatch)?
        };
        let object = self
            .objects
            .iter()
            .find(|object| object.data_id == target_data_id)
            .copied()
            .ok_or(BindingError::UnknownObject)?;
        let target_secid = object.secid;
        let target_kind = object.kind;
        if key.local_name.is_empty() {
            return Err(BindingError::EmptyName);
        }
        if key.binding_domain_id != domain.id || target_secid != domain.secid {
            return Err(BindingError::DomainSecurityMismatch);
        }
        if self.records.iter().any(|record| record.key == key) {
            return Err(BindingError::DuplicateKey);
        }
        if key.parent_directory_data_id != DataId(0) {
            if key.parent_directory_data_id == target_data_id {
                return Err(BindingError::DirectoryCycle);
            }
            let parent = self
                .records
                .iter()
                .find(|record| record.target_data_id == key.parent_directory_data_id)
                .ok_or(BindingError::MissingParent)?;
            if parent.target_kind != BindingObjectKind::Directory {
                return Err(BindingError::ParentNotDirectory);
            }
            if target_kind == BindingObjectKind::Directory {
                let mut cursor = key.parent_directory_data_id;
                let mut seen = Vec::new();
                while cursor != DataId(0) {
                    if cursor == target_data_id || seen.contains(&cursor) {
                        return Err(BindingError::DirectoryCycle);
                    }
                    seen.push(cursor);
                    cursor = self.records.iter()
                        .find(|record| record.target_data_id == cursor && record.target_kind == BindingObjectKind::Directory)
                        .map(|record| record.key.parent_directory_data_id)
                        .unwrap_or(DataId(0));
                }
            }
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

    pub fn visible_records<F>(&self, view_id: u64, mut authorized: F) -> Vec<BindingRecord>
    where
        F: FnMut(&BindingRecord) -> bool,
    {
        self.records
            .iter()
            .filter(|record| record.key.view_id == view_id && authorized(record))
            .cloned()
            .collect()
    }

    pub fn link(
        &mut self,
        domain: BindingDomain,
        key: BindingKey,
        target_data_id: DataId,
    ) -> Result<(), BindingError> {
        let existing = self
            .records
            .iter()
            .find(|record| record.target_data_id == target_data_id)
            .ok_or(BindingError::UnknownObject)?;
        if existing.target_kind != BindingObjectKind::File {
            return Err(BindingError::LinkRequiresFile);
        }
        if existing.key.view_id != key.view_id
            || existing.key.binding_domain_id != key.binding_domain_id
        {
            return Err(BindingError::CrossViewOrDomain);
        }
        self.bind(domain, key, target_data_id)
    }

    pub fn visible_count(&self, view_id: u64, target: DataId) -> usize {
        self.records
            .iter()
            .filter(|record| record.key.view_id == view_id && record.target_data_id == target)
            .count()
    }

    pub fn visible_link_count<F>(&self, view_id: u64, target: DataId, mut authorized: F) -> usize
    where F: FnMut(&BindingRecord) -> bool {
        self.records.iter().filter(|record| record.key.view_id == view_id
            && record.target_data_id == target && authorized(record)).count()
    }

    /// Atomically migrates every explicit binding of one object. The preflight
    /// phase guarantees that a collision or authority failure leaves the table
    /// unchanged; physical revoke barriers remain outside this logical layer.
    pub fn reclassify(
        &mut self,
        target: DataId,
        source_secid: u8,
        destination: BindingDomain,
        source_allowed: bool,
        destination_allowed: bool,
    ) -> Result<usize, ReclassificationError> {
        if !source_allowed {
            return Err(ReclassificationError::SourceDenied);
        }
        if !destination_allowed {
            return Err(ReclassificationError::DestinationDenied);
        }
        if let Some(authoritative) = self.domains.iter().find(|domain| domain.id == destination.id) {
            if authoritative.secid != destination.secid {
                return Err(ReclassificationError::DestinationDomainAuthority);
            }
        } else if !self.domains.is_empty() {
            return Err(ReclassificationError::DestinationDomainAuthority);
        }
        if let Some(object) = self.objects.iter().find(|object| object.data_id == target) {
            if object.secid != source_secid {
                return Err(ReclassificationError::MixedSourceSecurity);
            }
        }
        let indices: Vec<usize> = self
            .records
            .iter()
            .enumerate()
            .filter_map(|(index, record)| (record.target_data_id == target).then_some(index))
            .collect();
        if indices.is_empty() {
            return Err(ReclassificationError::MissingTarget);
        }
        if indices
            .iter()
            .any(|index| self.records[*index].target_secid != source_secid)
        {
            return Err(ReclassificationError::MixedSourceSecurity);
        }
        for index in &indices {
            let old = &self.records[*index];
            let mut new_key = old.key.clone();
            new_key.binding_domain_id = destination.id;
            if self.records.iter().enumerate().any(|(other, record)| {
                other != *index && record.key == new_key
            }) {
                return Err(ReclassificationError::DestinationCollision);
            }
        }
        for index in &indices {
            self.records[*index].key.binding_domain_id = destination.id;
            self.records[*index].target_secid = destination.secid;
        }
        if let Some(object) = self.objects.iter_mut().find(|object| object.data_id == target) {
            object.secid = destination.secid;
        }
        Ok(indices.len())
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
            parent_directory_data_id: DataId(0),
            local_name: String::from(name),
        }
    }

    #[test]
    fn authoritative_binding_resolves_and_fic_rebuilds() {
        let mut table = BindingTable::new();
        let domain = BindingDomain { id: 7, secid: 3 };
        table.register_object(AuthoritativeObject { data_id: DataId(20), secid: 3, kind: BindingObjectKind::File }).unwrap();
        table
            .bind(domain, key("alpha"), DataId(20))
            .unwrap();
        assert_eq!(table.resolve(&key("alpha")), Ok(DataId(20)));
        assert_eq!(table.visible_count(1, DataId(20)), 1);
        let fic = FicCache::rebuild(&table);
        let fic_key = FicKey {
            view_id: 1,
            binding_domain_id: 7,
            parent_directory_data_id: DataId(0),
        };
        assert_eq!(fic.lookup(&fic_key, "alpha"), Some(DataId(20)));
    }

    #[test]
    fn security_homogeneity_and_directory_hardlinks_are_rejected() {
        let mut table = BindingTable::new();
        let domain = BindingDomain { id: 7, secid: 3 };
        table.register_object(AuthoritativeObject { data_id: DataId(20), secid: 3, kind: BindingObjectKind::File }).unwrap();
        assert_eq!(
            table.bind(BindingDomain { id: 7, secid: 4 }, key("bad"), DataId(20)),
            Err(BindingError::DomainSecurityMismatch)
        );
        table.register_object(AuthoritativeObject { data_id: DataId(21), secid: 3, kind: BindingObjectKind::Directory }).unwrap();
        table
            .bind(domain, key("dir"), DataId(21))
            .unwrap();
        let mut second = key("dir2");
        second.parent_directory_data_id = DataId(0);
        assert_eq!(
            table.bind(domain, second, DataId(21)),
            Err(BindingError::DirectoryHardlink)
        );
    }

    #[test]
    fn reclassification_moves_all_bindings_or_none() {
        let mut table = BindingTable::new();
        let source = BindingDomain { id: 7, secid: 3 };
        let destination = BindingDomain { id: 8, secid: 4 };
        table.register_object(AuthoritativeObject { data_id: DataId(30), secid: 3, kind: BindingObjectKind::File }).unwrap();
        table
            .bind(source, key("one"), DataId(30))
            .unwrap();
        let mut second = key("two");
        second.parent_directory_data_id = DataId(0);
        table
            .bind(source, second, DataId(30))
            .unwrap();
        assert_eq!(
            table.reclassify(DataId(30), 3, destination, true, true),
            Ok(2)
        );
        assert!(table.records().iter().all(|record| {
            record.target_data_id == DataId(30)
                && record.target_secid == 4
                && record.key.binding_domain_id == 8
        }));
    }

    #[test]
    fn visibility_filters_before_enumeration_and_links_stay_in_view_domain() {
        let mut table = BindingTable::new();
        let domain = BindingDomain { id: 7, secid: 3 };
        table.register_object(AuthoritativeObject { data_id: DataId(40), secid: 3, kind: BindingObjectKind::File }).unwrap();
        table.bind(domain, key("visible"), DataId(40)).unwrap();
        let mut hidden = key("hidden");
        hidden.local_name = String::from("hidden");
        assert_eq!(table.visible_records(1, |_| false).len(), 0);
        assert_eq!(table.visible_records(1, |_| true).len(), 1);
        let mut linked = key("linked");
        linked.view_id = 2;
        assert_eq!(table.link(domain, linked, DataId(40)), Err(BindingError::CrossViewOrDomain));
    }

    #[test]
    fn registered_domain_is_authoritative_and_reclassification_updates_catalog() {
        let mut table = BindingTable::new();
        let source = BindingDomain { id: 7, secid: 3 };
        let destination = BindingDomain { id: 8, secid: 4 };
        table.register_domain(source).unwrap();
        table.register_domain(destination).unwrap();
        table.register_object(AuthoritativeObject { data_id: DataId(50), secid: 3, kind: BindingObjectKind::File }).unwrap();
        let mut first = key("first"); first.binding_domain_id = 7;
        table.bind(source, first, DataId(50)).unwrap();
        assert_eq!(table.reclassify(DataId(50), 3, destination, true, true), Ok(1));
        let mut second = key("second"); second.binding_domain_id = 8;
        table.bind(destination, second, DataId(50)).unwrap();
        assert_eq!(table.bind(BindingDomain { id: 9, secid: 4 }, key("bad"), DataId(50)), Err(BindingError::DomainSecurityMismatch));
    }

    #[test]
    fn destination_domain_metadata_conflict_is_atomic() {
        let mut table = BindingTable::new();
        table.register_domain(BindingDomain { id: 7, secid: 3 }).unwrap();
        table.register_domain(BindingDomain { id: 8, secid: 4 }).unwrap();
        table.register_object(AuthoritativeObject { data_id: DataId(60), secid: 3, kind: BindingObjectKind::File }).unwrap();
        let mut key = key("x"); key.binding_domain_id = 7;
        table.bind(BindingDomain { id: 7, secid: 3 }, key, DataId(60)).unwrap();
        let before = table.records().to_vec();
        assert_eq!(table.reclassify(DataId(60), 3, BindingDomain { id: 8, secid: 9 }, true, true), Err(ReclassificationError::DestinationDomainAuthority));
        assert_eq!(table.records(), before.as_slice());
    }
}
