pub mod garmin;
pub mod webdav;

/// rustls with ring and Mozilla's roots (no platform verifier, no C build), shared by
/// the Garmin and WebDAV clients so Android and desktop behave the same.
pub(crate) fn tls_config() -> rustls::ClientConfig {
    use std::sync::Arc;
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("rustls protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth()
}
