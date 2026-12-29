use crate::ssl::enums::certificate_error::CertificateError;
use crate::ssl::enums::server_identifier::ServerIdentifier;
use crate::ssl::structs::certificate_store::CertificateStore;
use crate::ssl::structs::dynamic_certificate_resolver::DynamicCertificateResolver;
use rustls::server::ResolvesServerCert;
use std::sync::Arc;

impl std::fmt::Debug for DynamicCertificateResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DynamicCertificateResolver")
            .field("server_id", &self.server_id)
            .finish()
    }
}

impl DynamicCertificateResolver {
    /// Loads `cert_path`/`key_path` into `store` for `server_id` and returns a rustls config that
    /// serves them through a resolver, so `POST /api/certificate/reload` reaches new handshakes.
    ///
    /// # Errors
    ///
    /// Returns the [`CertificateError`] from loading the certificate.
    pub fn server_config(
        store: &Arc<CertificateStore>,
        server_id: ServerIdentifier,
        cert_path: &str,
        key_path: &str,
    ) -> Result<rustls::ServerConfig, CertificateError> {
        store.load_certificate(server_id.clone(), cert_path, key_path)?;
        let resolver = Self { store: Arc::clone(store), server_id };
        // `main` installs ring as the process default; the fallback is for callers that did not.
        #[allow(deprecated)] // ponytail: rustls 0.23.48 deprecated ring (no post-quantum key exchange); moving to aws-lc-rs drops this
        let provider = rustls::crypto::CryptoProvider::get_default()
            .cloned()
            .unwrap_or_else(|| Arc::new(rustls::crypto::ring::default_provider()));
        Ok(rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(resolver)))
    }

    /// Returns the key the next TLS handshake will be served. It is read from the store every
    /// time, so a hot reload takes effect on the next connection; a copy cached at startup kept
    /// serving the old certificate until a restart.
    pub fn current_key(&self) -> Option<Arc<rustls::sign::CertifiedKey>> {
        self.store
            .get_certificate(&self.server_id)
            .map(|bundle| Arc::clone(&bundle.certified_key))
    }
}

impl ResolvesServerCert for DynamicCertificateResolver {
    fn resolve(&self, _client_hello: rustls::server::ClientHello<'_>) -> Option<Arc<rustls::sign::CertifiedKey>> {
        self.current_key()
    }
}