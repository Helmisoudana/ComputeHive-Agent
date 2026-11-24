#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus { Preparing, Running, Checkpointing, Interrupted, Recovering, Paused, Completed, Failed, Stopped }
