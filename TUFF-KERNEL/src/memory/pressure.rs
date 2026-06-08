/// メモリ圧迫 (Memory Pressure) ポリシーの定義

#[derive(Debug, PartialEq, Eq)]
pub enum MemoryPressureLevel {
    Normal,
    Moderate,
    Critical,
}

pub struct PressureMonitor {
    threshold_moderate: usize,
    threshold_critical: usize,
}

impl PressureMonitor {
    pub const fn new(moderate: usize, critical: usize) -> Self {
        Self {
            threshold_moderate: moderate,
            threshold_critical: critical,
        }
    }

    pub fn current_level(&self, free_pages: usize) -> MemoryPressureLevel {
        if free_pages < self.threshold_critical {
            MemoryPressureLevel::Critical
        } else if free_pages < self.threshold_moderate {
            MemoryPressureLevel::Moderate
        } else {
            MemoryPressureLevel::Normal
        }
    }
}
