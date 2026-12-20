//! HTTPS for the API server: a self-signed certificate kept in the data
//! folder, which clients trust by its SHA-256 fingerprint.

use std::io::{self, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, ServerConfig,
    SignatureScheme, StreamOwned,
};

/// The server's TLS setup and the fingerprint of its certificate.
pub struct Identity {
    pub config: Arc<ServerConfig>,
    pub fingerprint: String,
}

/// Read the certificate and its key, or create both when neither exists.
/// Anything else (one file missing, a file unreadable) is an error: creating
/// a new certificate would change the fingerprint behind the clients' back.
pub fn load_or_create(cert: &Path, key: &Path) -> io::Result<Identity> {
    if !cert.exists() && !key.exists() {
        let signed = rcgen::generate_simple_self_signed(vec!["tower-bridge".to_string()])
            .map_err(io::Error::other)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
            .open(key)?
            .write_all(signed.signing_key.serialize_pem().as_bytes())?;
        std::fs::write(cert, signed.cert.pem())?;
    }
    load(cert, key).map_err(|e| {
        io::Error::other(format!(
            "{e}; delete {} and {} to create a new certificate",
            cert.display(),
            key.display()
        ))
    })
}

fn load(cert: &Path, key: &Path) -> io::Result<Identity> {
    let certs = CertificateDer::pem_file_iter(cert)
        .and_then(|certs| certs.collect::<Result<Vec<_>, _>>())
        .map_err(|e| io::Error::other(format!("{}: {e}", cert.display())))?;
    let fingerprint = fingerprint(
        certs
            .first()
            .ok_or_else(|| io::Error::other(format!("{}: no certificate", cert.display())))?,
    );
    let key = PrivateKeyDer::from_pem_file(key)
        .map_err(|e| io::Error::other(format!("{}: {e}", key.display())))?;
    let config = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .and_then(|b| b.with_no_client_auth().with_single_cert(certs, key))
    .map_err(io::Error::other)?;
    Ok(Identity {
        config: Arc::new(config),
        fingerprint,
    })
}

fn fingerprint(der: &[u8]) -> String {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, der);
    let hex: Vec<String> = digest.as_ref().iter().map(|b| format!("{b:02X}")).collect();
    hex.join(":")
}

/// The fingerprint of the first certificate in a PEM file.
pub fn file_fingerprint(cert: &Path) -> io::Result<String> {
    let der = CertificateDer::from_pem_file(cert).map_err(io::Error::other)?;
    Ok(fingerprint(&der))
}

/// Error from [`connect`]: the server's certificate has this other fingerprint.
#[derive(Clone, Debug, thiserror::Error)]
#[error("the server's certificate (SHA-256 {0}) is not the trusted one")]
pub struct Untrusted(pub String);

/// Error from [`connect`]: the server does not answer over TLS.
#[derive(Clone, Copy, Debug, thiserror::Error)]
#[error("it does not answer over HTTPS")]
pub struct NotTls;

/// Open TLS over `tcp`, accepting only the certificate with fingerprint `pinned`.
pub fn connect(
    mut tcp: TcpStream,
    pinned: &str,
) -> io::Result<StreamOwned<ClientConnection, TcpStream>> {
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let verifier = Arc::new(Pinned {
        pinned: pinned.to_string(),
        seen: OnceLock::new(),
        algorithms: provider.signature_verification_algorithms,
    });
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    // The certificate is checked by its fingerprint, not by name.
    let name = ServerName::IpAddress(tcp.peer_addr()?.ip().into());
    let mut conn = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
    while conn.is_handshaking() {
        if let Err(e) = conn.complete_io(&mut tcp) {
            return Err(match verifier.seen.get() {
                Some(seen) if seen != pinned => io::Error::other(Untrusted(seen.clone())),
                None if e.kind() == io::ErrorKind::InvalidData => {
                    io::Error::new(io::ErrorKind::InvalidData, NotTls)
                }
                _ => e,
            });
        }
    }
    Ok(StreamOwned::new(conn, tcp))
}

#[derive(Debug)]
struct Pinned {
    pinned: String,
    seen: OnceLock<String>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let seen = self.seen.get_or_init(|| fingerprint(end_entity));
        if *seen == self.pinned {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::testing::FakeBackend;
    use crate::api::{ApiServer, Policy, send};

    #[test]
    fn created_once_and_read_back() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
        let first = load_or_create(&cert, &key)?;
        let second = load_or_create(&cert, &key)?;
        assert_eq!(first.fingerprint, second.fingerprint);
        assert_eq!(first.fingerprint.len(), 32 * 3 - 1);
        assert_eq!(file_fingerprint(&cert)?, first.fingerprint);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&key)?.permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "the key is readable by the user only");
        }

        std::fs::remove_file(&key)?;
        assert!(
            load_or_create(&cert, &key).is_err(),
            "one file alone is not replaced"
        );
        Ok(())
    }

    #[test]
    fn client_trusts_only_the_pinned_certificate() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let identity = load_or_create(&dir.path().join("cert.pem"), &dir.path().join("key.pem"))?;
        let trusted = identity.fingerprint.clone();
        let backend = Arc::new(FakeBackend::new(Policy {
            token: "tok".into(),
            read_token: "read".into(),
            allow_control: true,
            mcp: false,
            public_dashboard: false,
        }));
        let addr = "127.0.0.1:0".parse().map_err(io::Error::other)?;
        let server = ApiServer::start(addr, backend.clone(), Some(identity))?;
        let identify = |pinned: &str| -> io::Result<u16> {
            let tcp = TcpStream::connect(server.local_addr())?;
            let headers = [
                ("Host", "localhost"),
                ("Authorization", "Bearer tok"),
                ("Content-Type", "application/json"),
            ];
            let r = send(
                connect(tcp, pinned)?,
                "POST",
                "/api/v1/device/identify",
                &headers,
                b"{}",
            )?;
            Ok(r.status)
        };

        for pinned in ["", "AB:CD"] {
            let e = identify(pinned).err();
            let shown = e
                .as_ref()
                .and_then(|e| e.get_ref())
                .and_then(|e| e.downcast_ref::<Untrusted>());
            assert_eq!(shown.map(|u| u.0.as_str()), Some(trusted.as_str()), "{e:?}");
        }
        assert_eq!(
            backend.identified.lock().map(|n| *n).ok(),
            Some(0),
            "no request before the check"
        );
        assert!((200..300).contains(&identify(&trusted)?));
        assert_eq!(backend.identified.lock().map(|n| *n).ok(), Some(1));
        Ok(())
    }
}
