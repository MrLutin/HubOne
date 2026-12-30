use base64::{engine::general_purpose::STANDARD, Engine};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose,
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
    fs::create_dir_all(&directory)?;
    set_directory_permissions(&directory)?;

    let root_certificate = directory.join("hubone-local-root-ca.pem");
    let root_certificate_der = directory.join("hubone-local-root-ca.cer");
    let root_private_key = directory.join("hubone-local-root-ca-key.pem");
    let certificate = directory.join("hubone-local-server.pem");
    let private_key = directory.join("hubone-local-server-key.pem");

    let root_cert_exists = root_certificate.exists();
    let root_key_exists = root_private_key.exists();
    if root_cert_exists != root_key_exists {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "HubOne local CA is incomplete. Restore both CA files from backup; do not regenerate only one.",
        ));
    }

    let root_key = if root_key_exists {
        let pem = fs::read_to_string(&root_private_key)?;
        let der = decode_certificate_pem(&fs::read_to_string(&root_certificate)?)?;
        write_atomic(&root_certificate_der, &der, 0o644)?;
        KeyPair::from_pem(&pem).map_err(certificate_error)?
    } else {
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

    let issuer = Issuer::new(root_params(), root_key);
    let mut server_params =
        CertificateParams::new(vec![hostname.to_owned()]).map_err(certificate_error)?;
    server_params.is_ca = IsCa::ExplicitNoCa;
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
