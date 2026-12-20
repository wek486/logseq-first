//! HTTP client for model calls. The phone has no OpenSSL or platform verifier set up, so it
//! uses rustls with ring and the Mozilla root store; certificates a user added to Android are
//! not trusted. The desktop keeps reqwest's native TLS.

pub fn builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    let builder = {
        // Already installed by an earlier call: keep it.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let mut config = rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        builder.tls_backend_preconfigured(config)
    };
    builder
}
