#![no_std]
extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use rustnt_abi::{NtStatus, STATUS_OBJECT_NAME_NOT_FOUND};
use rustnt_pal::{Pal, RequestKey};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RegValueType {
    None,
    Sz,
    ExpandSz,
    Binary,
    Dword,
    Qword,
    MultiSz,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegValue {
    pub value_type: RegValueType,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegKey {
    pub path: String,
    pub data_id: u64,
    pub generation: u64,
    pub values: BTreeMap<String, RegValue>,
    pub subkeys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegNotification {
    pub key_path: String,
    pub committed_generation: u64,
}

fn normalize_ascii(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c
            }
        })
        .collect()
}

fn normalize_path(path: &str) -> String {
    // Trim leading/trailing backslashes and collapse duplicate separators.
    let mut out = String::new();
    let mut prev_sep = false;
    for c in path.chars() {
        if c == '\\' || c == '/' {
            if !prev_sep && !out.is_empty() {
                out.push('\\');
            }
            prev_sep = true;
        } else {
            out.push(if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                c
            });
            prev_sep = false;
        }
    }
    while out.ends_with('\\') {
        out.pop();
    }
    out
}

fn parent_path(normalized: &str) -> Option<String> {
    normalized
        .rfind('\\')
        .map(|idx| normalized[..idx].to_string())
}

pub struct Registry {
    keys: BTreeMap<String, RegKey>,
    notifications: Vec<RegNotification>,
}

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}

impl Registry {
    pub fn new() -> Self {
        Self {
            keys: BTreeMap::new(),
            notifications: Vec::new(),
        }
    }

    pub fn create_key(&mut self, path: &str, data_id: u64) -> Result<u64, NtStatus> {
        let norm = normalize_path(path);
        if norm.is_empty() {
            return Err(STATUS_OBJECT_NAME_NOT_FOUND);
        }
        if let Some(existing) = self.keys.get(&norm) {
            return Ok(existing.generation);
        }
        // Ensure parent chain exists as placeholder keys so subkeys are consistent.
        let mut cur = String::new();
        for part in norm.split('\\') {
            if !cur.is_empty() {
                cur.push('\\');
            }
            cur.push_str(part);
            if !self.keys.contains_key(&cur) {
                let display = if cur == norm {
                    path.to_string()
                } else {
                    cur.clone()
                };
                let key = RegKey {
                    path: display,
                    data_id,
                    generation: 1,
                    values: BTreeMap::new(),
                    subkeys: Vec::new(),
                };
                self.keys.insert(cur.clone(), key);
            }
            // Register as subkey of parent.
            if let Some(parent) = parent_path(&cur) {
                if let Some(pkey) = self.keys.get_mut(&parent) {
                    let child_name = cur.rsplit('\\').next().unwrap_or(&cur).to_string();
                    if !pkey.subkeys.contains(&child_name) {
                        pkey.subkeys.push(child_name);
                    }
                }
            }
        }
        Ok(self.keys.get(&norm).map(|k| k.generation).unwrap_or(1))
    }

    pub fn open_key(&self, path: &str) -> Result<&RegKey, NtStatus> {
        let norm = normalize_path(path);
        self.keys.get(&norm).ok_or(STATUS_OBJECT_NAME_NOT_FOUND)
    }

    pub fn set_value(
        &mut self,
        pal: &mut dyn Pal,
        req_key: RequestKey,
        path: &str,
        name: &str,
        value: RegValue,
        expected_gen: u64,
    ) -> Result<u64, NtStatus> {
        let norm = normalize_path(path);
        let key = self.keys.get(&norm).ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        let data_id = key.data_id;
        // I7: authoritative commit FIRST. On any error (including
        // STATUS_RETRY / generation conflict) do not mutate local state
        // and do not fire a notification.
        let res = pal.store_commit(req_key, data_id, expected_gen)?;
        let key = self.keys.get_mut(&norm).unwrap();
        key.values.insert(normalize_ascii(name), value);
        key.generation = res.new_generation;
        self.notifications.push(RegNotification {
            key_path: key.path.clone(),
            committed_generation: res.new_generation,
        });
        Ok(res.new_generation)
    }

    pub fn query_value(&self, path: &str, name: &str) -> Result<&RegValue, NtStatus> {
        let norm = normalize_path(path);
        let key = self.keys.get(&norm).ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        let nname = normalize_ascii(name);
        key.values.get(&nname).ok_or(STATUS_OBJECT_NAME_NOT_FOUND)
    }

    pub fn delete_value(
        &mut self,
        pal: &mut dyn Pal,
        req_key: RequestKey,
        path: &str,
        name: &str,
        expected_gen: u64,
    ) -> Result<u64, NtStatus> {
        let norm = normalize_path(path);
        let key = self.keys.get(&norm).ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        let data_id = key.data_id;
        let nname = normalize_ascii(name);
        if !key.values.contains_key(&nname) {
            return Err(STATUS_OBJECT_NAME_NOT_FOUND);
        }
        let res = pal.store_commit(req_key, data_id, expected_gen)?;
        let key = self.keys.get_mut(&norm).unwrap();
        key.values.remove(&nname);
        key.generation = res.new_generation;
        self.notifications.push(RegNotification {
            key_path: key.path.clone(),
            committed_generation: res.new_generation,
        });
        Ok(res.new_generation)
    }

    pub fn enumerate_values(&self, path: &str) -> Result<Vec<(String, RegValueType)>, NtStatus> {
        let norm = normalize_path(path);
        let key = self.keys.get(&norm).ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        Ok(key
            .values
            .iter()
            .map(|(name, v)| (name.clone(), v.value_type))
            .collect())
    }

    pub fn drain_notifications(&mut self) -> Vec<RegNotification> {
        core::mem::take(&mut self.notifications)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use rustnt_abi::{STATUS_RETRY, STATUS_SUCCESS};
    use rustnt_pal::StoreCommitResult;
    use rustnt_pal::{
        AuditEventKind, Completion, ObjectCheckResult, ObjectOpenMode, ResourceRef, SubjectRef,
        UserRange, VmProtection,
    };

    #[allow(dead_code)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum MockMode {
        Ok,
        Conflict,
        Error,
    }

    struct MockPal {
        mode: MockMode,
        next_gen: u64,
    }

    impl MockPal {
        fn new(mode: MockMode) -> Self {
            Self { mode, next_gen: 2 }
        }
    }

    impl Pal for MockPal {
        fn domain_create(&mut self, _quota_pages: u64) -> Result<ResourceRef, NtStatus> {
            Ok(ResourceRef {
                slot: 0,
                generation: 1,
            })
        }
        fn domain_destroy(&mut self, _domain: ResourceRef) -> Result<(), NtStatus> {
            Ok(())
        }
        fn task_create(&mut self, _domain: ResourceRef) -> Result<ResourceRef, NtStatus> {
            Ok(ResourceRef {
                slot: 0,
                generation: 1,
            })
        }
        fn vm_reserve(&mut self, _domain: ResourceRef, _range: UserRange) -> Result<(), NtStatus> {
            Ok(())
        }
        fn vm_map(
            &mut self,
            _domain: ResourceRef,
            _range: UserRange,
            _prot: VmProtection,
        ) -> Result<(), NtStatus> {
            Ok(())
        }
        fn vm_protect(
            &mut self,
            _domain: ResourceRef,
            _range: UserRange,
            _prot: VmProtection,
        ) -> Result<(), NtStatus> {
            Ok(())
        }
        fn vm_unmap(&mut self, _domain: ResourceRef, _range: UserRange) -> Result<(), NtStatus> {
            Ok(())
        }
        fn wait_arm(
            &mut self,
            _task: ResourceRef,
            _wait_seq: u64,
            _deadline_ns: Option<u64>,
        ) -> Result<(), NtStatus> {
            Ok(())
        }
        fn wait_wake(
            &mut self,
            _task: ResourceRef,
            _wait_seq: u64,
            _status: NtStatus,
        ) -> Result<bool, NtStatus> {
            Ok(true)
        }
        fn object_open(
            &mut self,
            _namespace_hash: u64,
            _subject: SubjectRef,
            _mode: ObjectOpenMode,
        ) -> Result<ResourceRef, ObjectCheckResult> {
            Ok(ResourceRef {
                slot: 0,
                generation: 1,
            })
        }
        fn object_check(
            &self,
            _namespace_hash: u64,
            _subject: SubjectRef,
            _mode: ObjectOpenMode,
        ) -> ObjectCheckResult {
            ObjectCheckResult::Allowed
        }
        fn io_submit(
            &mut self,
            _key: RequestKey,
            _target: ResourceRef,
            _offset: u64,
            _len: u64,
            _is_write: bool,
        ) -> Result<(), NtStatus> {
            Ok(())
        }
        fn io_cancel(&mut self, _key: RequestKey) -> Result<bool, NtStatus> {
            Ok(true)
        }
        fn io_query(&self, _key: RequestKey) -> Option<Completion> {
            None
        }
        fn store_commit(
            &mut self,
            _req_key: RequestKey,
            _data_id: u64,
            _expected_gen: u64,
        ) -> Result<StoreCommitResult, NtStatus> {
            match self.mode {
                MockMode::Ok => {
                    let g = self.next_gen;
                    self.next_gen += 1;
                    Ok(StoreCommitResult {
                        new_generation: g,
                        committed: true,
                    })
                }
                MockMode::Conflict => Err(STATUS_RETRY),
                MockMode::Error => Err(STATUS_SUCCESS + 1),
            }
        }
        fn revoke_barrier(&mut self, _authority_epoch: u64) -> Result<(), NtStatus> {
            Ok(())
        }
        fn audit_emit(
            &mut self,
            _key: RequestKey,
            _kind: AuditEventKind,
            _status: NtStatus,
        ) -> Result<u64, NtStatus> {
            Ok(0)
        }
        fn current_authority_epoch(&self) -> u64 {
            0
        }
    }

    fn dummy_key() -> RequestKey {
        RequestKey {
            boot_epoch: 0,
            domain_epoch: 0,
            seq: 0,
        }
    }

    fn sz_value(s: &str) -> RegValue {
        RegValue {
            value_type: RegValueType::Sz,
            data: s.as_bytes().to_vec(),
        }
    }

    #[test]
    fn case_insensitive_lookup() {
        let mut reg = Registry::new();
        reg.create_key(r"HKLM\Software\Test", 42).unwrap();
        let mut pal = MockPal::new(MockMode::Ok);
        reg.set_value(
            &mut pal,
            dummy_key(),
            r"HKLM\Software\Test",
            "MyValue",
            sz_value("hello"),
            1,
        )
        .unwrap();
        // Different case for both path and name.
        let v = reg.query_value(r"hklm\SOFTWARE\test", "myvalue").unwrap();
        assert_eq!(v.value_type, RegValueType::Sz);
        assert_eq!(v.data, b"hello".to_vec());
        assert!(reg.open_key(r"HkLm\SoFtWaRe\TeSt").is_ok());
    }

    #[test]
    fn t13_generation_conflict_leaves_value_unchanged_and_no_notification() {
        let mut reg = Registry::new();
        reg.create_key(r"HKLM\Software\Test", 42).unwrap();
        let mut pal_ok = MockPal::new(MockMode::Ok);
        reg.set_value(
            &mut pal_ok,
            dummy_key(),
            r"HKLM\Software\Test",
            "Key",
            sz_value("original"),
            1,
        )
        .unwrap();
        let _ = reg.drain_notifications();

        let mut pal_conflict = MockPal::new(MockMode::Conflict);
        let res = reg.set_value(
            &mut pal_conflict,
            dummy_key(),
            r"HKLM\Software\Test",
            "Key",
            sz_value("changed"),
            999,
        );
        assert_eq!(res, Err(STATUS_RETRY));
        let v = reg.query_value(r"HKLM\Software\Test", "Key").unwrap();
        assert_eq!(v.data, b"original".to_vec());
        assert!(reg.drain_notifications().is_empty());
    }

    #[test]
    fn commit_triggers_notification() {
        let mut reg = Registry::new();
        reg.create_key(r"HKLM\Software\Test", 42).unwrap();
        let mut pal = MockPal::new(MockMode::Ok);
        let gen = reg
            .set_value(
                &mut pal,
                dummy_key(),
                r"HKLM\Software\Test",
                "Key",
                sz_value("v"),
                1,
            )
            .unwrap();
        let notes = reg.drain_notifications();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].committed_generation, gen);
        assert_eq!(notes[0].key_path, r"HKLM\Software\Test");
        assert!(reg.drain_notifications().is_empty());
    }

    #[test]
    fn delete_value() {
        let mut reg = Registry::new();
        reg.create_key(r"HKLM\Software\Test", 42).unwrap();
        let mut pal = MockPal::new(MockMode::Ok);
        reg.set_value(
            &mut pal,
            dummy_key(),
            r"HKLM\Software\Test",
            "Key",
            sz_value("v"),
            1,
        )
        .unwrap();
        let _ = reg.drain_notifications();
        reg.delete_value(&mut pal, dummy_key(), r"HKLM\Software\Test", "KEY", 2)
            .unwrap();
        assert_eq!(
            reg.query_value(r"HKLM\Software\Test", "Key"),
            Err(STATUS_OBJECT_NAME_NOT_FOUND)
        );
        assert!(reg
            .enumerate_values(r"HKLM\Software\Test")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn enumerate_values() {
        let mut reg = Registry::new();
        reg.create_key(r"HKLM\Software\Test", 42).unwrap();
        let mut pal = MockPal::new(MockMode::Ok);
        reg.set_value(
            &mut pal,
            dummy_key(),
            r"HKLM\Software\Test",
            "Alpha",
            sz_value("1"),
            1,
        )
        .unwrap();
        reg.set_value(
            &mut pal,
            dummy_key(),
            r"HKLM\Software\Test",
            "Beta",
            RegValue {
                value_type: RegValueType::Dword,
                data: vec![1, 0, 0, 0],
            },
            2,
        )
        .unwrap();
        let vals = reg.enumerate_values(r"hklm\software\test").unwrap();
        assert_eq!(vals.len(), 2);
        assert!(vals.contains(&("alpha".to_string(), RegValueType::Sz)));
        assert!(vals.contains(&("beta".to_string(), RegValueType::Dword)));
    }
}
