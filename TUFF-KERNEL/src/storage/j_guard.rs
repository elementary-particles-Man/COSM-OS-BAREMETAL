pub const DEFAULT_J_GUARD_SECONDS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JWriteGuardPolicy {
    pub enabled: bool,
    pub guard_window_seconds: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JWriteGuardState {
    pub last_mutation_stamp: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JDecision {
    Allow,
    Guarded { remaining_seconds: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JGuardError {
    ClockRegression,
    BackendError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicalMutationClass {
    ContentWrite,
    Truncate,
    Delete,
    Rename,
    Move,
    MetadataChange,
    ExtentReplacement,
}

pub trait JClock {
    fn now_seconds(&self) -> Result<u64, JGuardError>;
}

pub trait JStateBackend<K> {
    fn load_state(&self, key: &K) -> Result<JWriteGuardState, JGuardError>;
    fn store_state(&mut self, key: &K, state: JWriteGuardState) -> Result<(), JGuardError>;
}

impl JWriteGuardPolicy {
    pub fn evaluate_guard(
        &self,
        current_time: u64,
        state: &JWriteGuardState,
    ) -> Result<JDecision, JGuardError> {
        if !self.enabled {
            return Ok(JDecision::Allow);
        }

        match state.last_mutation_stamp {
            Some(last) => {
                if current_time < last {
                    return Err(JGuardError::ClockRegression);
                }
                let elapsed = current_time - last;
                if elapsed >= self.guard_window_seconds {
                    Ok(JDecision::Allow)
                } else {
                    let remaining = self.guard_window_seconds - elapsed;
                    Ok(JDecision::Guarded {
                        remaining_seconds: remaining,
                    })
                }
            }
            None => Ok(JDecision::Allow),
        }
    }
}
