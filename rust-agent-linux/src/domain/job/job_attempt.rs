#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobAttempt {
    pub job_id: String,
    pub attempt_id: i64,
    pub fencing_token: i64,
}
