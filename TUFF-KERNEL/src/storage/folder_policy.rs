#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FolderMutationPolicy {
    Normal = 0,
    AppendOnly = 1,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PolicyTransformError {
    CapacityFailure,
    LengthOverflow,
}

impl FolderMutationPolicy {
    pub fn transform_payload(
        self,
        incoming: &[u8],
        existing_content: Option<&[u8]>,
    ) -> Result<alloc::vec::Vec<u8>, PolicyTransformError> {
        match self {
            FolderMutationPolicy::Normal => {
                let mut vec = alloc::vec::Vec::new();
                vec.try_reserve(incoming.len())
                    .map_err(|_| PolicyTransformError::CapacityFailure)?;
                vec.extend_from_slice(incoming);
                Ok(vec)
            }
            FolderMutationPolicy::AppendOnly => match existing_content {
                Some(old) => {
                    let total_len = old
                        .len()
                        .checked_add(incoming.len())
                        .ok_or(PolicyTransformError::LengthOverflow)?;
                    let mut vec = alloc::vec::Vec::new();
                    vec.try_reserve(total_len)
                        .map_err(|_| PolicyTransformError::CapacityFailure)?;
                    vec.extend_from_slice(old);
                    vec.extend_from_slice(incoming);
                    Ok(vec)
                }
                None => {
                    let mut vec = alloc::vec::Vec::new();
                    vec.try_reserve(incoming.len())
                        .map_err(|_| PolicyTransformError::CapacityFailure)?;
                    vec.extend_from_slice(incoming);
                    Ok(vec)
                }
            },
        }
    }
}
