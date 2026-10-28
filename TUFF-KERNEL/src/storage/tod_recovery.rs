use super::genesis_identity::DataId;
use super::tod::{FmcLocator, TodDirectory, TodError};
pub fn rebuild(records: &[(DataId, FmcLocator)]) -> Result<TodDirectory, TodError> {
    let mut t = TodDirectory::new();
    for (id, l) in records {
        t.publish(*id, *l)?;
    }
    Ok(t)
}
