use base64::{engine::general_purpose::STANDARD, Engine};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process,
};
use time::{Duration, OffsetDateTime};

pub struct Identity {
    pub certificate: PathBuf,
    pub private_key: PathBuf,
    pub root_certificate_der: PathBuf,
}

pub fn ensure_identity(data_dir: &Path, hostname: &str) -> io::Result<Identity> {
    let directory = data_dir.join("pki");
    eprintln!(
        "HubOne loading local TLS identity from {}",
        directory.display()
    );
    fs::create_dir_all(&directory)?;
    set_directory_permissions(&directory)?;

    let root_certificate = directory.join("hubone-local-root-ca.pem");
    let root_certificate_der = directory.join("hubone-local-root-ca.cer");
    let root_private_key = directory.join("hubone-local-root-ca-key.pem");
    let certificate = directory.join("hubone-local-server.pem");
    let private_key = directory.join("hubone-local-server-key.pem");

    let certificate_exists = certificate.exists();
    let private_key_exists = private_key.exists();
    if certificate_exists != private_key_exists {
        return Err(certificate_error(
            "HubOne server TLS identity is incomplete. Restore both server files from backup.",
        ));
    }

    let root_cert_exists = root_certificate.exists();
    let root_key_exists = root_private_key.exists();
    if root_cert_exists != root_key_exists {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "HubOne local CA is incomplete. Restore both CA files from backup; do not regenerate only one.",
        ));
    }

    if certificate_exists && !root_cert_exists {
        return Err(certificate_error("HubOne local CA is missing for an existing server identity. Restore the CA from backup."));
    }

    let root_key = if root_key_exists {
        eprintln!("HubOne reusing local certificate authority");
        let pem = fs::read_to_string(&root_private_key)?;
        let der = decode_certificate_pem(&fs::read_to_string(&root_certificate)?)?;
        write_atomic(&root_certificate_der, &der, 0o644)?;
        KeyPair::from_pem(&pem).map_err(certificate_error)?
    } else {
        eprintln!("HubOne creating local certificate authority");
        let key = KeyPair::generate().map_err(certificate_error)?;
        let mut params = root_params();
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::days(1);
        params.not_after = now + Duration::days(3650);
        let cert = params.self_signed(&key).map_err(certificate_error)?;
        let write_result = (|| {
            write_atomic(&root_certificate, cert.pem().as_bytes(), 0o644)?;
            write_atomic(&root_certificate_der, cert.der().as_ref(), 0o644)?;
            write_atomic(&root_private_key, key.serialize_pem().as_bytes(), 0o600)
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&root_certificate);
            let _ = fs::remove_file(&root_certificate_der);
            let _ = fs::remove_file(&root_private_key);
            return Err(error);
        }
        key
    };

    let root_pem = fs::read_to_string(&root_certificate)?;
    let root_der = decode_certificate_pem(&root_pem)?;
    let (_, root) = x509_parser::parse_x509_certificate(&root_der).map_err(certificate_error)?;
    if root.public_key().subject_public_key.data.as_ref() != root_key.public_key_raw()
        || !root.validity().is_valid()
    {
        return Err(certificate_error("HubOne local CA is expired, not yet valid, or does not match its key. Restore a valid identity from backup."));
    }
    if certificate_exists {
        let der = decode_certificate_pem(&fs::read_to_string(&certificate)?)?;
        let (_, server) = x509_parser::parse_x509_certificate(&der).map_err(certificate_error)?;
        let key =
            KeyPair::from_pem(&fs::read_to_string(&private_key)?).map_err(certificate_error)?;
        if server.public_key().subject_public_key.data.as_ref() != key.public_key_raw() {
            return Err(certificate_error(
                "HubOne server certificate does not match its key. Restore both files from backup.",
            ));
        }
        server
            .verify_signature(Some(root.public_key()))
            .map_err(certificate_error)?;
        let hostname_matches = server.subject_alternative_name().map_err(certificate_error)?
            .is_some_and(|san| san.value.general_names.iter().any(|name|
                matches!(name, x509_parser::extensions::GeneralName::DNSName(name) if *name == hostname)));
        let renewal_at = OffsetDateTime::now_utc() + Duration::days(30);
        if hostname_matches
            && server.validity().is_valid()
            && server.validity().not_after.timestamp() > renewal_at.unix_timestamp()
        {
            eprintln!("HubOne reusing existing server certificate and key");
            return Ok(Identity {
                certificate,
                private_key,
                root_certificate_der,
            });
        }
    }
    eprintln!("HubOne issuing server certificate under the persisted local CA");
    // Renew only the server certificate, under the persisted trusted CA.
    let issuer = Issuer::from_ca_cert_pem(&root_pem, root_key).map_err(certificate_error)?;
    let mut server_params =
        CertificateParams::new(vec![hostname.to_owned()]).map_err(certificate_error)?;
    server_params.is_ca = IsCa::ExplicitNoCa;
    server_params.use_authority_key_identifier_extension = true;
    server_params
        .distinguished_name
        .push(DnType::CommonName, hostname);
    server_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    server_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let now = OffsetDateTime::now_utc();
    server_params.not_before = now - Duration::minutes(5);
    server_params.not_after = now + Duration::days(397);

    let server_key = KeyPair::generate().map_err(certificate_error)?;
    let server_cert = server_params
        .signed_by(&server_key, &issuer)
        .map_err(certificate_error)?;
    write_atomic(&certificate, server_cert.pem().as_bytes(), 0o644)?;
    write_atomic(&private_key, server_key.serialize_pem().as_bytes(), 0o600)?;

    Ok(Identity {
        certificate,
        private_key,
        root_certificate_der,
    })
}

fn decode_certificate_pem(pem: &str) -> io::Result<Vec<u8>> {
    let body = pem
        .lines()
        .filter(|line| !line.starts_with("-----BEGIN ") && !line.starts_with("-----END "))
        .collect::<String>();
    STANDARD.decode(body).map_err(certificate_error)
}

fn root_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
    ];
    params
        .distinguished_name
        .push(DnType::CommonName, "HubOne Local Certificate Authority");
    params
}

fn certificate_error(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

fn write_atomic(path: &Path, contents: &[u8], mode: u32) -> io::Result<()> {
    let file_name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "certificate path has no file name",
        )
    })?;
    let temporary = path.with_file_name(format!(
        ".{}.{}.tmp",
        file_name.to_string_lossy(),
        process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let mut file = options.open(&temporary)?;
    if let Err(error) = file.write_all(contents).and_then(|_| file.sync_all()) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    fs::rename(&temporary, path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

fn set_directory_permissions(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!(
                "hubone-tls-{}-{}",
                process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn restart_preserves_server_certificate_key_and_ca() {
        let directory = Directory::new();
        let first = ensure_identity(&directory.0, "hubone.local").unwrap();
        let certificate = fs::read(&first.certificate).unwrap();
        let key = fs::read(&first.private_key).unwrap();
        let ca = fs::read(&first.root_certificate_der).unwrap();
        let second = ensure_identity(&directory.0, "hubone.local").unwrap();
        assert_eq!(certificate, fs::read(second.certificate).unwrap());
        assert_eq!(key, fs::read(second.private_key).unwrap());
        assert_eq!(ca, fs::read(second.root_certificate_der).unwrap());
    }
    #[test]
    fn hostname_change_renews_leaf_but_keeps_ca() {
        let directory = Directory::new();
        let first = ensure_identity(&directory.0, "hubone.local").unwrap();
        let certificate = fs::read(&first.certificate).unwrap();
        let ca = fs::read(&first.root_certificate_der).unwrap();
        let second = ensure_identity(&directory.0, "other.local").unwrap();
        assert_ne!(certificate, fs::read(second.certificate).unwrap());
        assert_eq!(ca, fs::read(second.root_certificate_der).unwrap());
    }
    #[test]
    fn expiring_server_certificate_is_renewed_under_the_same_ca() {
        let directory = Directory::new();
        let identity = ensure_identity(&directory.0, "hubone.local").unwrap();
        let ca = fs::read(&identity.root_certificate_der).unwrap();
        let root_pem =
            fs::read_to_string(directory.0.join("pki/hubone-local-root-ca.pem")).unwrap();
        let root_key = KeyPair::from_pem(
            &fs::read_to_string(directory.0.join("pki/hubone-local-root-ca-key.pem")).unwrap(),
        )
        .unwrap();
        let issuer = Issuer::from_ca_cert_pem(&root_pem, root_key).unwrap();
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec!["hubone.local".into()]).unwrap();
        params.not_before = OffsetDateTime::now_utc() - Duration::days(1);
        params.not_after = OffsetDateTime::now_utc() + Duration::days(2);
        let expiring = params.signed_by(&key, &issuer).unwrap().pem();
        fs::write(&identity.certificate, &expiring).unwrap();
        fs::write(&identity.private_key, key.serialize_pem()).unwrap();
        let renewed = ensure_identity(&directory.0, "hubone.local").unwrap();
        assert_ne!(expiring.as_bytes(), fs::read(renewed.certificate).unwrap());
        assert_eq!(ca, fs::read(renewed.root_certificate_der).unwrap());
    }
    #[test]
    fn incomplete_identity_is_not_silently_replaced() {
        let directory = Directory::new();
        let first = ensure_identity(&directory.0, "hubone.local").unwrap();
        let certificate = fs::read(&first.certificate).unwrap();
        fs::remove_file(first.private_key).unwrap();
        assert!(ensure_identity(&directory.0, "hubone.local").is_err());
        assert_eq!(certificate, fs::read(first.certificate).unwrap());
    }
}
