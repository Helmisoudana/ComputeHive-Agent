#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Preparing,
    Running,
    Checkpointing,
    Interrupted,
    Recovering,
    Paused,
    Completed,
    Failed,
    Stopped,
}

impl JobStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobStatus::Preparing => "preparing",
            JobStatus::Running => "running",
            JobStatus::Checkpointing => "checkpointing",
            JobStatus::Interrupted => "interrupted",
            JobStatus::Recovering => "recovering",
            JobStatus::Paused => "paused",
            JobStatus::Completed => "completed",
            JobStatus::Failed => "failed",
            JobStatus::Stopped => "stopped",
        }
    }
}
