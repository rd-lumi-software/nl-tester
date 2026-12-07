use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::{io::Cursor, path::Path, sync::Arc};

pub(super) fn validate(tls: Option<&Value>) -> Result<()> {
    let Some(tls) = tls else {
        return Ok(());
    };
    let options = tls
        .as_object()
        .ok_or_else(|| anyhow!("TLS options must be an object"))?;
    for (name, value) in options {
        if !matches!(name.as_str(), "caFile" | "certFile" | "keyFile") {
            bail!("TLS contains an unsupported option");
        }
        if !value.as_str().is_some_and(|path| !path.trim().is_empty()) {
            bail!("TLS file options must be nonempty paths");
        }
    }
    if options.contains_key("certFile") != options.contains_key("keyFile") {
        bail!("TLS certFile and keyFile must be provided together");
    }
    Ok(())
}

fn read_file(tls: Option<&Value>, field: &str, base: &Path) -> Result<Option<Vec<u8>>> {
    tls.and_then(|options| options.get(field))
        .and_then(Value::as_str)
        .map(|path| {
            std::fs::read(base.join(path)).map_err(|_| anyhow!("TLS file could not be read"))
        })
        .transpose()
}

fn certificates(pem: &[u8]) -> Result<Vec<rustls::pki_types::CertificateDer<'static>>> {
    let certs = rustls_pemfile::certs(&mut Cursor::new(pem))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| anyhow!("TLS certificate PEM is invalid"))?;
    if certs.is_empty() {
        bail!("TLS certificate PEM contains no certificates");
    }
    Ok(certs)
}

pub(super) fn rustls_config(tls: Option<&Value>, base: &Path) -> Result<Arc<rustls::ClientConfig>> {
    validate(tls)?;
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(pem) = read_file(tls, "caFile", base)? {
        for cert in certificates(&pem)? {
            roots
                .add(cert)
                .map_err(|_| anyhow!("TLS CA certificate is invalid"))?;
        }
    }
    let builder = rustls::ClientConfig::builder().with_root_certificates(roots);
    let config = if let Some(pem) = read_file(tls, "certFile", base)? {
        let key_pem = read_file(tls, "keyFile", base)?
            .ok_or_else(|| anyhow!("TLS client key is required"))?;
        let key = rustls_pemfile::private_key(&mut Cursor::new(key_pem))
            .map_err(|_| anyhow!("TLS private key PEM is invalid"))?
            .ok_or_else(|| anyhow!("TLS private key PEM contains no private key"))?;
        builder
            .with_client_auth_cert(certificates(&pem)?, key)
            .map_err(|_| anyhow!("TLS client identity is invalid"))?
    } else {
        builder.with_no_client_auth()
    };
    Ok(Arc::new(config))
}

pub(super) fn http_client(tls: Option<&Value>, base: &Path) -> Result<reqwest::Client> {
    validate(tls)?;
    let mut builder = reqwest::Client::builder()
        .use_rustls_tls()
        .redirect(reqwest::redirect::Policy::none());
    if let Some(pem) = read_file(tls, "caFile", base)? {
        for cert in certificates(&pem)? {
            let root = reqwest::Certificate::from_der(cert.as_ref())
                .map_err(|_| anyhow!("TLS CA certificate is invalid"))?;
            builder = builder.add_root_certificate(root);
        }
    }
    if let Some(mut pem) = read_file(tls, "certFile", base)? {
        pem.push(b'\n');
        pem.extend(
            read_file(tls, "keyFile", base)?
                .ok_or_else(|| anyhow!("TLS client key is required"))?,
        );
        let identity = reqwest::Identity::from_pem(&pem)
            .map_err(|_| anyhow!("TLS client identity is invalid"))?;
        builder = builder.identity(identity);
    }
    builder
        .build()
        .map_err(|_| anyhow!("TLS HTTP client configuration is invalid"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_clients_and_strict_tls_options() {
        assert!(rustls_config(None, Path::new(".")).is_ok());
        assert!(http_client(None, Path::new(".")).is_ok());
        assert!(validate(Some(&json!({"certFile":"client.pem"}))).is_err());
        assert!(validate(Some(&json!({"insecure":true}))).is_err());
    }
}
