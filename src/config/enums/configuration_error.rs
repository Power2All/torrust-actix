#[derive(Debug, thiserror::Error)]
pub enum ConfigurationError {
    #[error("{0}")]
    IOError(std::io::Error),
    #[error("{0}")]
    ParseError(toml::de::Error),
}