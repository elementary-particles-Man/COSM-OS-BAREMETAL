use super::genesis_identity::DataId;
use alloc::string::String;
use alloc::vec::Vec;

pub const SYSTEM_RESERVED_TAG_MAX: u32 = 0x0FFF;
pub const DEFAULT_SEMANTIC_TAG_MIN: u32 = 0x1000;
pub const DEFAULT_SEMANTIC_TAG_MAX: u32 = 0x7FFF;
pub const USER_TAG_MIN: u32 = 0x8000_0000;
pub const HUMAN_NAME_TAG: u32 = 0x100C;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagPair {
    pub group_id: u32,
    pub tag_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagDefinition {
    pub tag: TagPair,
    pub meaning: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagError {
    InvalidTagRange,
    GroupConflict,
    TagReuse,
}

#[derive(Debug, Default, Clone)]
pub struct TagDictionary {
    definitions: Vec<TagDefinition>,
}

impl TagDictionary {
    pub fn define(&mut self, definition: TagDefinition) -> Result<(), TagError> {
        let id = definition.tag.tag_id;
        let allowed = id <= SYSTEM_RESERVED_TAG_MAX
            || (DEFAULT_SEMANTIC_TAG_MIN..=DEFAULT_SEMANTIC_TAG_MAX).contains(&id)
            || id >= USER_TAG_MIN;
        if !allowed {
            return Err(TagError::InvalidTagRange);
        }
        if self.definitions.iter().any(|old| old.tag == definition.tag) {
            return Err(TagError::TagReuse);
        }
        if self.definitions.iter().any(|old| {
            old.tag.group_id == definition.tag.group_id
                && old.meaning == definition.meaning
                && old.tag.tag_id != definition.tag.tag_id
        }) {
            return Err(TagError::GroupConflict);
        }
        self.definitions.push(definition);
        Ok(())
    }

    pub fn contains(&self, tag: TagPair) -> bool {
        self.definitions.iter().any(|definition| definition.tag == tag)
    }
}

#[derive(Debug, Default, Clone)]
pub struct TagDb {
    entries: Vec<(TagPair, Vec<DataId>)>,
}

impl TagDb {
    pub fn rebuild<I, F>(objects: I, mut visible: F) -> Self
    where
        I: IntoIterator<Item = (DataId, Vec<TagPair>)>,
        F: FnMut(DataId) -> bool,
    {
        let mut db = Self::default();
        for (data_id, tags) in objects {
            if !visible(data_id) {
                continue;
            }
            for tag in tags {
                if let Some((_, ids)) = db.entries.iter_mut().find(|(key, _)| *key == tag) {
                    if !ids.contains(&data_id) {
                        ids.push(data_id);
                    }
                } else {
                    db.entries.push((tag, alloc::vec![data_id]));
                }
            }
        }
        db
    }

    pub fn lookup(&self, tag: TagPair) -> Option<&[DataId]> {
        self.entries.iter().find(|(key, _)| *key == tag).map(|(_, ids)| ids.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_never_reuses_and_db_rebuild_respects_visibility() {
        let mut dictionary = TagDictionary::default();
        let tag = TagPair { group_id: 1, tag_id: HUMAN_NAME_TAG };
        dictionary.define(TagDefinition { tag, meaning: String::from("human name") }).unwrap();
        assert!(dictionary.contains(tag));
        assert_eq!(dictionary.define(TagDefinition { tag, meaning: String::from("other") }), Err(TagError::TagReuse));
        let db = TagDb::rebuild(
            [(DataId(1), alloc::vec![tag]), (DataId(2), alloc::vec![tag])],
            |id| id == DataId(1),
        );
        assert_eq!(db.lookup(tag), Some([DataId(1)].as_slice()));
    }
}
