use rustls::sign::CertifiedKey;
use std::sync::Arc;

pub struct CertificateBundle {
    /// What TLS handshakes are served from; built when the files load so a bad key fails the load
    /// (or the reload) instead of the handshake.
    pub certified_key: Arc<CertifiedKey>,
    pub loaded_at: jiff::Timestamp,
    pub cert_path: String,
    pub key_path: String,
}