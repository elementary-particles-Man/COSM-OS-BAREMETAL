use super::genesis_identity::DataId;
use super::tod::{FmcLocator, TodDirectory};
pub fn rebuild(records: &[(DataId, FmcLocator)]) -> TodDirectory {
    let mut t = TodDirectory::new();
    for (id, l) in records {
        let _ = t.publish(*id, *l);
    }
    t
}
