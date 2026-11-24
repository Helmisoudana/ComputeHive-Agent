// Les identifiants du protocole sont conservés tels quels : job_id String,
// attempt_id i64 et fencing_token i64. Ces alias ne changent pas le wire format.
pub type AgentId = String;
pub type JobId = String;
pub type CommandId = String;
pub type ArtifactId = String;
