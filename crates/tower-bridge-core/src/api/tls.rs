//! HTTPS for the API server: a self-signed certificate kept in the data
//! folder, which clients trust by its SHA-256 fingerprint.

use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
