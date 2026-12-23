#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentStatus {
    Starting,
    Registering,
    Connected,
    Disconnected,
    Stopping,
    Stopped,
}
