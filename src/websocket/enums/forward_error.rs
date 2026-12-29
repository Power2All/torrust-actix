#[derive(Debug, thiserror::Error)]
pub enum ForwardError {
    #[error("Not connected to master")]
    NotConnected,
    #[error("Cluster timeout")]
    Timeout,
    #[error("Master error: {0}")]
    MasterError(String),
    #[error("Cluster connection lost")]
    ConnectionLost,
    #[error("Encoding error: {0}")]
    EncodingError(String),
    /// Too many requests already wait for the master; see `MAX_IN_FLIGHT`.
    #[error("Cluster overloaded")]
    Overloaded,
}