//! Definition of [OpenSSL](https://www.openssl.org/) configuration
//!
//! Implement:
//! - [`SslStore`](https://docs.rs/prosa-utils/latest/prosa_utils/config/ssl/trait.SslStore.html#impl-SslStore%3CX509,+X509Store%3E-for-Store)
//! - [`SslConfigContext`](https://docs.rs/prosa-utils/latest/prosa_utils/config/ssl/trait.SslConfigContext.html#impl-SslConfigContext%3CSslConnectorBuilder,+SslAcceptorBuilder%3E-for-SslConfig)

use std::{
    collections::HashMap, ffi::OsStr, fs, net::IpAddr, num::TryFromIntError, ops::DerefMut, time,
};

use bytes::{BufMut as _, BytesMut};
use openssl::{
    asn1::{Asn1Integer, Asn1Time},
    bn::{BigNum, MsbOption},
    ec::{Asn1Flag, EcGroup, EcKey},
    hash::MessageDigest,
    nid::Nid,
    pkey::{PKey, PKeyRef, Private},
    ssl::{
        AlpnError, SslAcceptor, SslAcceptorBuilder, SslConnectorBuilder, SslContextBuilder,
        SslContextRef, SslMethod, SslVerifyMode, SslVersion,
    },
    x509::{
        X509, X509NameBuilder, X509NameRef, X509Ref, X509VerifyResult,
        extension::SubjectAlternativeName,
        store::{X509Store, X509StoreBuilder},
    },
};

use crate::config::{
    ConfigError, os_country,
    ssl::{
        CertificateInfo, CertificateKind, SslConfig, SslConfigContext, SslContextBuild,
        SslSecurity, SslStore, Store,
    },
};

impl SslStore<X509, X509Store> for Store {
    fn get_file_certificates(path: &std::path::Path) -> Result<Vec<X509>, ConfigError> {
        if path.is_file() {
            match &path.extension().and_then(OsStr::to_str) {
                Some("pem" | "crt") => match fs::read(path) {
                    // Every certificate of a bundle, and none is an error as it was for a single one
                    Ok(pem_file) => match X509::stack_from_pem(&pem_file)? {
                        certs if certs.is_empty() => Ok(vec![X509::from_pem(&pem_file)?]),
                        certs => Ok(certs),
                    },
                    Err(io) => Err(ConfigError::IoFile(
                        path.to_str().unwrap_or_default().into(),
                        io,
                    )),
                },
                Some("der" | "cer") => match fs::read(path) {
                    Ok(der_file) => Ok(vec![X509::from_der(&der_file)?]),
                    Err(io) => Err(ConfigError::IoFile(
                        path.to_str().unwrap_or_default().into(),
                        io,
                    )),
                },
                _ => Ok(Vec::new()),
            }
        } else if path.is_symlink() {
            if let Ok(link) = path.read_link() {
                <Self as SslStore<X509, X509Store>>::get_file_certificates(&link)
            } else {
                Ok(Vec::new())
            }
        } else if let Ok(path_dir) = path.read_dir() {
            let mut cert_list = Vec::new();
            for dir_entry in path_dir.flatten() {
                cert_list.append(
                    &mut <Self as SslStore<X509, X509Store>>::get_file_certificates(
                        &dir_entry.path(),
                    )?,
                );
            }

            Ok(cert_list)
        } else {
            Ok(Vec::new())
        }
    }

    /// Method to get an OpenSSL cert store
    ///
    /// ```
    /// use prosa_utils::config::ssl::{Store, SslStore};
    ///
    /// let store = Store::File { path: "./target".into() };
    /// let openssl_store: openssl::x509::store::X509Store = store.get_store().unwrap();
    /// ```
    fn get_store(&self) -> Result<X509Store, ConfigError> {
        let mut store = X509StoreBuilder::new()?;
        match self {
            Store::System => {
                store.set_default_paths()?;
                Ok(store.build())
            }
            Store::File { path } => match glob::glob(path) {
                Ok(certs) => {
                    for cert_path in certs.flatten() {
                        for cert in
                            <Self as SslStore<X509, X509Store>>::get_file_certificates(&cert_path)?
                        {
                            store.add_cert(cert)?;
                        }
                    }

                    Ok(store.build())
                }
                Err(e) => Err(ConfigError::WrongPathPattern(path.clone(), e)),
            },
            Store::Cert { certs } => {
                for cert in certs {
                    store.add_cert(X509::from_pem(cert.as_bytes())?)?;
                }

                Ok(store.build())
            }
        }
    }

    /// Method to get all OpenSSL certificate with their names as key
    ///
    /// ```
    /// use std::collections::HashMap;
    /// use openssl::x509::X509;
    /// use prosa_utils::config::ssl::{Store, SslStore};
    ///
    /// let store = Store::File { path: "./target".into() };
    /// let certs_map: HashMap<String, X509> = store.get_certs().unwrap();
    ///
    /// // No cert in target
    /// assert!(certs_map.is_empty());
    /// ```
    fn get_certs(&self) -> Result<HashMap<String, X509>, ConfigError> {
        match self {
            Store::System => {
                #[cfg(ossl300)]
                {
                    let store: X509Store = self.get_store()?;
                    let mut certs_map = HashMap::new();

                    for cert in store.all_certificates() {
                        if let Some(name) = cert
                            .subject_name()
                            .entries_by_nid(Nid::COMMONNAME)
                            .last()
                            .and_then(|cn| cn.data().to_string().ok())
                        {
                            certs_map.insert(name, cert);
                        }
                    }

                    Ok(certs_map)
                }

                #[cfg(not(ossl300))]
                Ok(HashMap::new())
            }
            Store::File { path } => match glob::glob(path) {
                Ok(certs) => {
                    let mut certs_map = HashMap::new();
                    for cert_path in certs.flatten() {
                        let certs =
                            <Self as SslStore<X509, X509Store>>::get_file_certificates(&cert_path)?;
                        for cert in certs {
                            if let Some(name) = cert
                                .subject_name()
                                .entries_by_nid(Nid::COMMONNAME)
                                .last()
                                .and_then(|cn| cn.data().to_string().ok())
                            {
                                certs_map.insert(name, cert);
                            } else if let Some(cert_name) = cert_path.to_str().and_then(|p| {
                                p.strip_suffix(".pem").or(p
                                    .strip_suffix(".crt")
                                    .or(p.strip_suffix(".der").or(p.strip_suffix(".cer"))))
                            }) {
                                certs_map.insert(cert_name.into(), cert);
                            }
                        }
                    }

                    Ok(certs_map)
                }
                Err(e) => Err(ConfigError::WrongPathPattern(path.clone(), e)),
            },
            Store::Cert { certs } => {
                let mut certs_map = HashMap::new();
                for cert_pem in certs {
                    let cert = X509::from_pem(cert_pem.as_bytes())?;
                    if let Some(name) = cert
                        .subject_name()
                        .entries_by_nid(Nid::COMMONNAME)
                        .last()
                        .and_then(|cn| cn.data().to_string().ok())
                    {
                        certs_map.insert(name, cert);
                    }
                }

                Ok(certs_map)
            }
        }
    }
}

/// Key exchange groups of [`SslSecurity::Strict`]: hybrid post-quantum then classic, without P-256.
/// Key shares are sent for X25519MLKEM768 and X25519, so a peer without ML-KEM needs no new round trip
#[cfg(ossl350)]
const STRICT_GROUPS: &str = "*X25519MLKEM768:*X25519:SecP384r1MLKEM1024:X448:secp384r1:secp521r1";
/// Key exchange groups of [`SslSecurity::Strict`], without P-256
#[cfg(not(ossl350))]
const STRICT_GROUPS: &str = "X25519:X448:secp384r1:secp521r1";

/// Signature algorithms of [`SslSecurity::Strict`], without P-256.
/// RSA PKCS#1 signs certificates only in TLS 1.3, it's kept for the certificates issued by RSA CAs
const STRICT_SIGALGS: &str = concat!(
    "ed25519:ed448:ecdsa_secp384r1_sha384:ecdsa_secp521r1_sha512:",
    "rsa_pss_pss_sha256:rsa_pss_pss_sha384:rsa_pss_pss_sha512:",
    "rsa_pss_rsae_sha256:rsa_pss_rsae_sha384:rsa_pss_rsae_sha512:",
    "rsa_pkcs1_sha256:rsa_pkcs1_sha384:rsa_pkcs1_sha512"
);

/// TLS 1.2 ciphers of [`SslSecurity::Intermediate`] clients, as servers get with
/// [`SslAcceptor::mozilla_intermediate_v5`]
const INTERMEDIATE_CIPHERS: &str = concat!(
    "ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES256-GCM-SHA384:",
    "ECDHE-RSA-AES256-GCM-SHA384:ECDHE-ECDSA-CHACHA20-POLY1305:ECDHE-RSA-CHACHA20-POLY1305:",
    "DHE-RSA-AES128-GCM-SHA256:DHE-RSA-AES256-GCM-SHA384"
);

/// Restrict a context to the algorithms of [`SslSecurity::Strict`]
fn set_strict_algorithms(context_builder: &mut SslContextBuilder) -> Result<(), ConfigError> {
    context_builder.set_groups_list(STRICT_GROUPS)?;
    context_builder.set_sigalgs_list(STRICT_SIGALGS)?;
    Ok(())
}

/// Method to sign a certificate for `host` with its own key, valid for 4 years
fn self_signed_certificate(
    pkey: &PKeyRef<Private>,
    digest: MessageDigest,
    host: Option<&str>,
) -> Result<X509, ConfigError> {
    let mut cert = X509::builder()?;
    cert.set_version(2)?;
    cert.set_pubkey(pkey)?;

    let mut serial_bn = BigNum::new()?;
    serial_bn.pseudo_rand(64, MsbOption::MAYBE_ZERO, true)?;
    let serial_number = Asn1Integer::from_bn(&serial_bn)?;
    cert.set_serial_number(&serial_number)?;

    let begin_valid_time = Asn1Time::from_unix(
        (time::UNIX_EPOCH
            .elapsed()
            .map_err(|e| ConfigError::WrongValue("time::UNIX_EPOCH".to_string(), e.to_string()))?
            .as_secs()
            - 360)
            .try_into()
            .map_err(|e: TryFromIntError| {
                ConfigError::WrongValue("Asn1Time::from_UNIX_EPOCH".to_string(), e.to_string())
            })?,
    )?;
    cert.set_not_before(&begin_valid_time)?;
    let end_valid_time = Asn1Time::days_from_now(1461)?; // 4 years from now
    cert.set_not_after(&end_valid_time)?;

    let mut x509_name = X509NameBuilder::new()?;
    if let Some(cn) = os_country() {
        x509_name.append_entry_by_text("C", cn.as_str())?;
    }
    x509_name.append_entry_by_text("CN", "ProSA")?;
    let x509_name = x509_name.build();
    cert.set_subject_name(&x509_name)?;
    cert.set_issuer_name(&x509_name)?;

    // Add DNS or IP subject alternative name if needed to check the certificate
    if let Some(host) = host {
        // An IPv6 address of a URL is between brackets
        let ip_host = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        if let Ok(ip) = ip_host.parse::<IpAddr>() {
            if !ip.is_unspecified() && !ip.is_loopback() {
                let mut subject_alternative_name = SubjectAlternativeName::new();
                let x509_extension = subject_alternative_name
                    .ip(ip_host)
                    .build(&cert.x509v3_context(None, None))?;
                cert.append_extension2(&x509_extension)?;
            }
        } else {
            let mut subject_alternative_name = SubjectAlternativeName::new();
            let x509_extension = subject_alternative_name
                .dns(host)
                .build(&cert.x509v3_context(None, None))?;
            cert.append_extension2(&x509_extension)?;
        }
    }

    cert.sign(pkey, digest)?;
    Ok(cert.build())
}

/// Method to init an SSL context for a socket
pub(crate) fn init_openssl_context<B>(
    config: &SslConfig,
    mut context_builder: B,
    is_server: bool,
    host: Option<&str>,
) -> Result<B, ConfigError>
where
    B: DerefMut<Target = SslContextBuilder>,
{
    if let Some(pkcs12_path) = &config.pkcs12 {
        match fs::read(pkcs12_path) {
            Ok(pkcs12_file) => {
                let pkcs12 = ::openssl::pkcs12::Pkcs12::from_der(pkcs12_file.as_ref())?
                    .parse2(config.passphrase.as_ref().unwrap_or(&String::from("")))?;

                if let Some(pkey) = pkcs12.pkey {
                    context_builder.set_private_key(&pkey)?;
                }

                if let Some(cert) = pkcs12.cert {
                    context_builder.set_certificate(&cert)?;
                }

                if let Some(ca) = pkcs12.ca {
                    for cert in ca {
                        context_builder.add_extra_chain_cert(cert)?;
                    }
                }
            }
            Err(io) => return Err(ConfigError::IoFile(pkcs12_path.to_string(), io)),
        }
    } else if let (Some(cert_path), Some(key_path)) = (&config.cert, &config.key) {
        // The certificate followed by its intermediate CAs, all sent to the peer
        context_builder.set_certificate_chain_file(cert_path)?;

        match fs::read(key_path) {
            Ok(key_file) => {
                let pkey = if key_path.ends_with(".der") || key_path.ends_with(".cer") {
                    PKey::private_key_from_der(key_file.as_slice())?
                } else if let Some(passphrase) = &config.passphrase {
                    PKey::private_key_from_pem_passphrase(
                        key_file.as_slice(),
                        passphrase.as_bytes(),
                    )?
                } else {
                    PKey::private_key_from_pem(key_file.as_slice())?
                };

                context_builder.set_private_key(&pkey)?;
            }
            Err(io) => return Err(ConfigError::IoFile(key_path.to_string(), io)),
        }
    } else if is_server {
        let mut group = EcGroup::from_curve_name(Nid::SECP384R1)?;
        group.set_asn1_flag(Asn1Flag::NAMED_CURVE);
        let pkey = PKey::from_ec_key(EcKey::generate(&group)?)?;
        let cert = self_signed_certificate(&pkey, MessageDigest::sha384(), host)?;
        context_builder.set_private_key(&pkey)?;
        context_builder.set_certificate(&cert)?;

        // Write out the certificate if a path for it is specified
        if let Some(cert_path) = &config.cert {
            let content = if cert_path.ends_with(".der") || cert_path.ends_with(".cer") {
                cert.to_der()?
            } else {
                cert.to_pem()?
            };
            fs::write(cert_path, content).map_err(|e| ConfigError::IoFile(cert_path.clone(), e))?;
        }
    }

    // A certificate renewed before its key is a mismatch, it must fail rather than be served
    if is_server || config.pkcs12.is_some() || (config.cert.is_some() && config.key.is_some()) {
        context_builder.check_private_key()?;
    }

    if let Some(store) = &config.store {
        context_builder.set_cert_store(store.get_store()?);
        // A server with a store requires a client certificate, issued by one of its CAs
        if is_server {
            context_builder.set_verify(SslVerifyMode::PEER | SslVerifyMode::FAIL_IF_NO_PEER_CERT);
        }
    } else if is_server {
        context_builder.set_verify(SslVerifyMode::NONE);
    }

    if !config.alpn.is_empty() {
        if is_server {
            let alpn_list = config.alpn.clone();
            context_builder.set_alpn_select_callback(move |_ssl, client_alpn| {
                alpn_list
                    .iter()
                    .find_map(|alpn| {
                        alpn_protocols(client_alpn).find(|protocol| *protocol == alpn.as_bytes())
                    })
                    .ok_or(AlpnError::NOACK)
            });
        } else {
            let mut alpn_bytes = BytesMut::new();
            for alpn in &config.alpn {
                let len = u8::try_from(alpn.len())
                    .map_err(|_| ConfigError::WrongValue("alpn".into(), alpn.clone()))?;
                alpn_bytes.put_u8(len);
                alpn_bytes.put(alpn.as_bytes());
            }

            context_builder.set_alpn_protos(&alpn_bytes)?;
        }
    }

    Ok(context_builder)
}

/// Protocols of an ALPN wire list, each prefixed by its length. Stops at a truncated one
fn alpn_protocols(mut wire: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let (&len, rest) = wire.split_first()?;
        let (protocol, rest) = rest.split_at_checked(len as usize)?;
        wire = rest;
        Some(protocol)
    })
}

impl SslConfigContext<SslConnectorBuilder, SslAcceptorBuilder> for SslConfig {
    /// Method to init an OpenSSL context for a client socket
    ///
    /// ```
    /// use std::io;
    /// use std::pin::Pin;
    /// use tokio::net::TcpStream;
    /// use tokio_openssl::SslStream;
    /// use prosa_utils::config::ssl::{SslConfig, SslConfigContext};
    ///
    /// async fn client() -> Result<(), io::Error> {
    ///     let mut stream = TcpStream::connect("localhost:4443").await?;
    ///
    ///     let client_config = SslConfig::default();
    ///     if let Ok(mut ssl_context_builder) = client_config.init_tls_client_context() {
    ///         // Sends the name as SNI and verifies the server certificate against it
    ///         let ssl = ssl_context_builder.build().configure().unwrap().into_ssl("localhost").unwrap();
    ///         let mut stream = SslStream::new(ssl, stream).unwrap();
    ///         Pin::new(&mut stream)
    ///             .connect()
    ///             .await
    ///             .map_err(|e| io::Error::other(format!("Can't connect the client: {e}")))?;
    ///
    ///         // SSL stream ...
    ///     }
    ///
    ///     Ok(())
    /// }
    /// ```
    fn init_tls_client_context(&self) -> Result<openssl::ssl::SslConnectorBuilder, ConfigError> {
        let mut ssl_connector = openssl::ssl::SslConnector::builder(SslMethod::tls_client())?;
        match self.security {
            SslSecurity::Strict => {
                ssl_connector.set_min_proto_version(Some(SslVersion::TLS1_3))?;
                set_strict_algorithms(&mut ssl_connector)?;
            }
            SslSecurity::Modern => ssl_connector.set_min_proto_version(Some(SslVersion::TLS1_3))?,
            SslSecurity::Intermediate => {
                ssl_connector.set_min_proto_version(Some(SslVersion::TLS1_2))?;
                ssl_connector.set_cipher_list(INTERMEDIATE_CIPHERS)?;
            }
        }
        init_openssl_context(self, ssl_connector.deref_mut(), false, None)?;
        Ok(ssl_connector)
    }

    /// Method to init an OpenSSL context for a server socket
    ///
    /// ```
    /// use std::io;
    /// use std::pin::Pin;
    /// use tokio::net::TcpListener;
    /// use tokio_openssl::SslStream;
    /// use openssl::ssl::{Ssl, SslVerifyMode};
    /// use prosa_utils::config::ssl::{SslConfig, SslConfigContext};
    ///
    /// async fn server() -> Result<(), io::Error> {
    ///     let listener = TcpListener::bind("0.0.0.0:4443").await?;
    ///
    ///     let server_config = SslConfig::new_cert_key("cert.pem".into(), "cert.key".into(), Some("passphrase".into()));
    ///     if let Ok(mut ssl_context_builder) = server_config.init_tls_server_context(Some("localhost")) {
    ///         ssl_context_builder.set_verify(SslVerifyMode::NONE);
    ///         let ssl_context = ssl_context_builder.build();
    ///
    ///         loop {
    ///             let (stream, cli_addr) = listener.accept().await?;
    ///             let ssl = Ssl::new(&ssl_context.context()).unwrap();
    ///             let mut stream = SslStream::new(ssl, stream).unwrap();
    ///             if let Err(e) = Pin::new(&mut stream).accept().await {
    ///                 eprintln!("Can't accept the client {cli_addr}: {e}");
    ///                 continue;
    ///             }
    ///
    ///             // SSL stream ...
    ///         }
    ///     }
    ///
    ///     Ok(())
    /// }
    /// ```
    fn init_tls_server_context(
        &self,
        host: Option<&str>,
    ) -> Result<openssl::ssl::SslAcceptorBuilder, ConfigError> {
        let mut ssl_acceptor = match self.security {
            SslSecurity::Strict => {
                let mut ssl_acceptor = SslAcceptor::mozilla_modern_v5(SslMethod::tls_server())?;
                set_strict_algorithms(&mut ssl_acceptor)?;
                ssl_acceptor
            }
            SslSecurity::Modern => SslAcceptor::mozilla_modern_v5(SslMethod::tls_server())?,
            SslSecurity::Intermediate => {
                SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server())?
            }
        };
        init_openssl_context(self, ssl_acceptor.deref_mut(), true, host)?;
        Ok(ssl_acceptor)
    }
}

/// Method to write an X509 name (certificate subject or issuer) on one line, used as a metric
/// attribute.
///
/// Every entry is written as `<short name>=<value>`, in the order of the certificate, separated by
/// `, `. A repeated entry (several `OU` for example) is written once per value. The name:
///
/// ```text
/// C  = FR
/// O  = Worldline
/// OU = ProSA
/// CN = prosa.worldline.com
/// ```
///
/// is written `C=FR, O=Worldline, OU=ProSA, CN=prosa.worldline.com`.
///
/// An entry unknown to OpenSSL is keyed by its dotted OID (`1.2.3.4=value`), and a value that can't
/// be converted to UTF-8 is written from its raw bytes, invalid sequences replaced by `�`.
/// Values are not escaped, so a `,` or `=` in a value is written as is.
fn x509_name(name: &X509NameRef) -> String {
    name.entries()
        .map(|entry| {
            let object = entry.object();
            let key = object
                .nid()
                .short_name()
                .map_or_else(|_| object.to_string(), String::from);
            let value = entry
                .data()
                .to_string()
                .unwrap_or_else(|_| String::from_utf8_lossy(entry.data().as_slice()).into_owned());
            format!("{key}={value}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Method to describe a certificate, [`None`] if its expiration date or serial can't be read
fn certificate_info(kind: CertificateKind, cert: &X509Ref) -> Option<CertificateInfo> {
    let not_after = Asn1Time::from_unix(0).ok()?.diff(cert.not_after()).ok()?;
    Some(CertificateInfo {
        kind,
        subject: x509_name(cert.subject_name()),
        issuer: x509_name(cert.issuer_name()),
        serial: cert
            .serial_number()
            .to_bn()
            .ok()?
            .to_hex_str()
            .ok()?
            .to_string(),
        not_after: i64::from(not_after.days) * 86400 + i64::from(not_after.secs),
    })
}

/// Method to describe the certificates of a context: the presented one and the CAs of a
/// configured store. The system store is left out
fn context_certificates(
    context: &SslContextRef,
    #[cfg_attr(not(ossl300), allow(unused_variables))] config: &SslConfig,
) -> Vec<CertificateInfo> {
    let mut certificates = Vec::new();
    if let Some(cert) = context.certificate() {
        let kind = if cert.issued(cert) == X509VerifyResult::OK {
            CertificateKind::SelfSigned
        } else {
            CertificateKind::Certificate
        };
        certificates.extend(certificate_info(kind, cert));
    }

    #[cfg(ossl300)]
    if matches!(config.store, Some(Store::File { .. } | Store::Cert { .. })) {
        certificates.extend(
            context
                .cert_store()
                .all_certificates()
                .iter()
                .filter_map(|cert| certificate_info(CertificateKind::Store, cert)),
        );
    }

    certificates
}

impl SslContextBuild for openssl::ssl::SslConnector {
    fn build(config: &SslConfig, _host: Option<&str>) -> std::io::Result<Self> {
        let builder: openssl::ssl::SslConnectorBuilder = config.init_tls_client_context()?;
        Ok(builder.build())
    }

    fn certificates(&self, config: &SslConfig) -> Vec<CertificateInfo> {
        context_certificates(self.context(), config)
    }
}

impl SslContextBuild for openssl::ssl::SslAcceptor {
    fn build(config: &SslConfig, host: Option<&str>) -> std::io::Result<Self> {
        config
            .init_tls_server_context(host)
            .map(|builder: openssl::ssl::SslAcceptorBuilder| builder.build())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))
    }

    fn certificates(&self, config: &SslConfig) -> Vec<CertificateInfo> {
        context_certificates(self.context(), config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::{
        error::ErrorStack,
        ssl::SslConnector,
        x509::extension::{BasicConstraints, KeyUsage},
    };

    #[test]
    fn test_store() {
        let store_le_x1_x2 = Store::Cert {
            certs: vec![
                "-----BEGIN CERTIFICATE-----
MIIFazCCA1OgAwIBAgIRAIIQz7DSQONZRGPgu2OCiwAwDQYJKoZIhvcNAQELBQAw
TzELMAkGA1UEBhMCVVMxKTAnBgNVBAoTIEludGVybmV0IFNlY3VyaXR5IFJlc2Vh
cmNoIEdyb3VwMRUwEwYDVQQDEwxJU1JHIFJvb3QgWDEwHhcNMTUwNjA0MTEwNDM4
WhcNMzUwNjA0MTEwNDM4WjBPMQswCQYDVQQGEwJVUzEpMCcGA1UEChMgSW50ZXJu
ZXQgU2VjdXJpdHkgUmVzZWFyY2ggR3JvdXAxFTATBgNVBAMTDElTUkcgUm9vdCBY
MTCCAiIwDQYJKoZIhvcNAQEBBQADggIPADCCAgoCggIBAK3oJHP0FDfzm54rVygc
h77ct984kIxuPOZXoHj3dcKi/vVqbvYATyjb3miGbESTtrFj/RQSa78f0uoxmyF+
0TM8ukj13Xnfs7j/EvEhmkvBioZxaUpmZmyPfjxwv60pIgbz5MDmgK7iS4+3mX6U
A5/TR5d8mUgjU+g4rk8Kb4Mu0UlXjIB0ttov0DiNewNwIRt18jA8+o+u3dpjq+sW
T8KOEUt+zwvo/7V3LvSye0rgTBIlDHCNAymg4VMk7BPZ7hm/ELNKjD+Jo2FR3qyH
B5T0Y3HsLuJvW5iB4YlcNHlsdu87kGJ55tukmi8mxdAQ4Q7e2RCOFvu396j3x+UC
B5iPNgiV5+I3lg02dZ77DnKxHZu8A/lJBdiB3QW0KtZB6awBdpUKD9jf1b0SHzUv
KBds0pjBqAlkd25HN7rOrFleaJ1/ctaJxQZBKT5ZPt0m9STJEadao0xAH0ahmbWn
OlFuhjuefXKnEgV4We0+UXgVCwOPjdAvBbI+e0ocS3MFEvzG6uBQE3xDk3SzynTn
jh8BCNAw1FtxNrQHusEwMFxIt4I7mKZ9YIqioymCzLq9gwQbooMDQaHWBfEbwrbw
qHyGO0aoSCqI3Haadr8faqU9GY/rOPNk3sgrDQoo//fb4hVC1CLQJ13hef4Y53CI
rU7m2Ys6xt0nUW7/vGT1M0NPAgMBAAGjQjBAMA4GA1UdDwEB/wQEAwIBBjAPBgNV
HRMBAf8EBTADAQH/MB0GA1UdDgQWBBR5tFnme7bl5AFzgAiIyBpY9umbbjANBgkq
hkiG9w0BAQsFAAOCAgEAVR9YqbyyqFDQDLHYGmkgJykIrGF1XIpu+ILlaS/V9lZL
ubhzEFnTIZd+50xx+7LSYK05qAvqFyFWhfFQDlnrzuBZ6brJFe+GnY+EgPbk6ZGQ
3BebYhtF8GaV0nxvwuo77x/Py9auJ/GpsMiu/X1+mvoiBOv/2X/qkSsisRcOj/KK
NFtY2PwByVS5uCbMiogziUwthDyC3+6WVwW6LLv3xLfHTjuCvjHIInNzktHCgKQ5
ORAzI4JMPJ+GslWYHb4phowim57iaztXOoJwTdwJx4nLCgdNbOhdjsnvzqvHu7Ur
TkXWStAmzOVyyghqpZXjFaH3pO3JLF+l+/+sKAIuvtd7u+Nxe5AW0wdeRlN8NwdC
jNPElpzVmbUq4JUagEiuTDkHzsxHpFKVK7q4+63SM1N95R1NbdWhscdCb+ZAJzVc
oyi3B43njTOQ5yOf+1CceWxG1bQVs5ZufpsMljq4Ui0/1lvh+wjChP4kqKOJ2qxq
4RgqsahDYVvTH9w7jXbyLeiNdd8XM2w9U/t7y0Ff/9yi0GE44Za4rF2LN9d11TPA
mRGunUHBcnWEvgJBQl9nJEiU0Zsnvgc/ubhPgXRR4Xq37Z0j4r7g1SgEEzwxA57d
emyPxgcYxn/eR44/KJ4EBs+lVDR3veyJm+kXQ99b21/+jh5Xos1AnX5iItreGCc=
-----END CERTIFICATE-----"
                    .to_string(),
                "-----BEGIN CERTIFICATE-----
MIICGzCCAaGgAwIBAgIQQdKd0XLq7qeAwSxs6S+HUjAKBggqhkjOPQQDAzBPMQsw
CQYDVQQGEwJVUzEpMCcGA1UEChMgSW50ZXJuZXQgU2VjdXJpdHkgUmVzZWFyY2gg
R3JvdXAxFTATBgNVBAMTDElTUkcgUm9vdCBYMjAeFw0yMDA5MDQwMDAwMDBaFw00
MDA5MTcxNjAwMDBaME8xCzAJBgNVBAYTAlVTMSkwJwYDVQQKEyBJbnRlcm5ldCBT
ZWN1cml0eSBSZXNlYXJjaCBHcm91cDEVMBMGA1UEAxMMSVNSRyBSb290IFgyMHYw
EAYHKoZIzj0CAQYFK4EEACIDYgAEzZvVn4CDCuwJSvMWSj5cz3es3mcFDR0HttwW
+1qLFNvicWDEukWVEYmO6gbf9yoWHKS5xcUy4APgHoIYOIvXRdgKam7mAHf7AlF9
ItgKbppbd9/w+kHsOdx1ymgHDB/qo0IwQDAOBgNVHQ8BAf8EBAMCAQYwDwYDVR0T
AQH/BAUwAwEB/zAdBgNVHQ4EFgQUfEKWrt5LSDv6kviejM9ti6lyN5UwCgYIKoZI
zj0EAwMDaAAwZQIwe3lORlCEwkSHRhtFcP9Ymd70/aTSVaYgLXTWNLxBo1BfASdW
tL4ndQavEi51mI38AjEAi/V3bNTIZargCyzuFJ0nN6T5U6VR5CmD1/iQMVtCnwr1
/q4AaOeMSQ+2b1tbFfLn
-----END CERTIFICATE-----"
                    .to_string(),
            ],
        };

        let certs: HashMap<String, ::openssl::x509::X509> = store_le_x1_x2
            .get_certs()
            .expect("Certificates should be retrieved");
        assert!(!certs.is_empty());

        let ossl_store: ::openssl::x509::store::X509Store = store_le_x1_x2
            .get_store()
            .expect("Certificates store should be retrieved");
        assert!(!ossl_store.all_certificates().is_empty())
    }

    #[cfg(ossl300)]
    #[test]
    fn test_system_store() {
        let certs_map: HashMap<String, X509> = Store::System
            .get_certs()
            .expect("System certificates should be retrieved");
        assert!(!certs_map.is_empty());
    }

    #[test]
    fn test_tls_server_context() {
        let ssl_config = SslConfig::default();
        let ssl_acceptor_builder: ::openssl::ssl::SslAcceptorBuilder = ssl_config
            .init_tls_server_context(None)
            .expect("The TLS server context should be init");
        let ssl_acceptor = ssl_acceptor_builder.build();

        // Check for self signed certificate
        assert!(ssl_acceptor.context().private_key().is_some());
        assert!(ssl_acceptor.context().certificate().is_some());
    }

    #[test]
    fn describes_self_signed_certificate() -> Result<(), Box<dyn std::error::Error>> {
        let now = time::UNIX_EPOCH.elapsed()?.as_secs() as i64;
        let config = SslConfig::default();
        let acceptor = <SslAcceptor as SslContextBuild>::build(&config, None)?;
        let certificates = acceptor.certificates(&config);
        assert_eq!(1, certificates.len());
        assert_eq!(CertificateKind::SelfSigned, certificates[0].kind);
        assert!(certificates[0].subject.ends_with("CN=ProSA"));
        assert_eq!(certificates[0].subject, certificates[0].issuer);
        assert!((certificates[0].not_after - (now + 1461 * 86400)).abs() < 60);

        // No certificate presented by a client without one, nor its implicit system store
        let connector = <openssl::ssl::SslConnector as SslContextBuild>::build(&config, None)?;
        assert!(connector.certificates(&config).is_empty());
        Ok(())
    }

    #[test]
    fn describes_issued_certificate() -> Result<(), Box<dyn std::error::Error>> {
        let ca = SslConfig::default().init_tls_server_context(None)?.build();
        let ca_cert = ca.context().certificate().expect("CA certificate");
        let ca_key = ca.context().private_key().expect("CA key");

        let group = EcGroup::from_curve_name(Nid::SECP384R1)?;
        let key = PKey::from_ec_key(EcKey::generate(&group)?)?;
        let serial = Asn1Integer::from_bn(BigNum::from_u32(0x3D65CDB0)?.as_ref())?;
        let not_after = Asn1Time::from_unix(1_919_260_479)?;
        let mut subject = X509NameBuilder::new()?;
        for (field, value) in [
            ("C", "FR"),
            ("O", "Worldline"),
            ("OU", "ProSA"),
            ("CN", "prosa.worldline.com"),
        ] {
            subject.append_entry_by_text(field, value)?;
        }
        let mut cert = X509::builder()?;
        cert.set_version(2)?;
        cert.set_serial_number(&serial)?;
        cert.set_pubkey(&key)?;
        cert.set_subject_name(&subject.build())?;
        cert.set_issuer_name(ca_cert.subject_name())?;
        cert.set_not_after(&not_after)?;
        cert.sign(ca_key, MessageDigest::sha384())?;

        let mut acceptor = SslAcceptor::mozilla_modern(SslMethod::tls_server())?;
        acceptor.set_certificate(&cert.build())?;
        acceptor.set_private_key(&key)?;
        let certificates = acceptor.build().certificates(&SslConfig::default());

        assert_eq!(
            vec![CertificateInfo {
                kind: CertificateKind::Certificate,
                subject: "C=FR, O=Worldline, OU=ProSA, CN=prosa.worldline.com".to_string(),
                issuer: x509_name(ca_cert.subject_name()),
                serial: "3D65CDB0".to_string(),
                not_after: 1_919_260_479,
            }],
            certificates
        );
        Ok(())
    }

    #[test]
    fn describes_certificate_and_store() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "prosa-describe-certificates-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let signed = SslConfig::default().init_tls_server_context(None)?.build();
        let cert = dir.join("cert.pem");
        let key = dir.join("key.pem");
        fs::write(
            &cert,
            signed
                .context()
                .certificate()
                .expect("certificate")
                .to_pem()?,
        )?;
        fs::write(
            &key,
            signed
                .context()
                .private_key()
                .expect("key")
                .private_key_to_pem_pkcs8()?,
        )?;
        let mut config = SslConfig::new_cert_key(
            cert.to_string_lossy().into_owned(),
            key.to_string_lossy().into_owned(),
            None,
        );
        config.set_store(Store::File {
            path: cert.to_string_lossy().into_owned(),
        });
        let acceptor = <SslAcceptor as SslContextBuild>::build(&config, None)?;
        let certificates = acceptor.certificates(&config);
        fs::remove_dir_all(dir)?;

        assert_eq!(CertificateKind::SelfSigned, certificates[0].kind);
        #[cfg(ossl300)]
        {
            assert_eq!(2, certificates.len());
            assert_eq!(CertificateKind::Store, certificates[1].kind);
            assert_eq!(certificates[0].serial, certificates[1].serial);
        }
        Ok(())
    }

    #[test]
    fn rejects_mismatched_certificate_and_key() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "prosa-mismatched-key-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let first = SslConfig::default().init_tls_server_context(None)?.build();
        let second = SslConfig::default().init_tls_server_context(None)?.build();
        let cert = dir.join("cert.pem");
        let key = dir.join("key.pem");
        fs::write(
            &cert,
            first
                .context()
                .certificate()
                .expect("certificate")
                .to_pem()?,
        )?;
        fs::write(
            &key,
            second
                .context()
                .private_key()
                .expect("key")
                .private_key_to_pem_pkcs8()?,
        )?;
        let config = SslConfig::new_cert_key(
            cert.to_string_lossy().into_owned(),
            key.to_string_lossy().into_owned(),
            None,
        );
        let result = config.init_tls_server_context(None);
        fs::remove_dir_all(dir)?;
        assert!(result.is_err());
        Ok(())
    }

    /// Certificate of `cn` signed by `issuer`, by itself without. A CA, or a server of `localhost`
    fn issue(
        cn: &str,
        issuer: Option<(&X509Ref, &PKeyRef<Private>)>,
        ca: bool,
    ) -> Result<(X509, PKey<Private>), ErrorStack> {
        let key = PKey::from_ec_key(EcKey::generate(
            EcGroup::from_curve_name(Nid::SECP384R1)?.as_ref(),
        )?)?;
        let mut name = X509NameBuilder::new()?;
        name.append_entry_by_text("CN", cn)?;
        let name = name.build();
        let mut serial = BigNum::new()?;
        serial.pseudo_rand(64, MsbOption::MAYBE_ZERO, true)?;

        let mut cert = X509::builder()?;
        cert.set_version(2)?;
        cert.set_serial_number(Asn1Integer::from_bn(&serial)?.as_ref())?;
        cert.set_pubkey(&key)?;
        cert.set_subject_name(&name)?;
        cert.set_issuer_name(issuer.map_or(name.as_ref(), |(cert, _)| cert.subject_name()))?;
        cert.set_not_before(Asn1Time::days_from_now(0)?.as_ref())?;
        cert.set_not_after(Asn1Time::days_from_now(1)?.as_ref())?;
        if ca {
            cert.append_extension(BasicConstraints::new().critical().ca().build()?)?;
            cert.append_extension(KeyUsage::new().critical().key_cert_sign().build()?)?;
        } else {
            let san = SubjectAlternativeName::new()
                .dns("localhost")
                .build(&cert.x509v3_context(issuer.map(|(cert, _)| cert), None))?;
            cert.append_extension(san)?;
        }
        cert.sign(
            issuer.map_or(key.as_ref(), |(_, key)| key),
            MessageDigest::sha384(),
        )?;
        Ok((cert.build(), key))
    }

    /// Results of a handshake: of the server, and of the client with the certificates it was served
    type Handshake = (Result<(), String>, Result<Vec<X509>, String>);

    /// Handshake of a client with a server of `localhost` on the loopback, then a byte sent by the
    /// client
    fn handshake(
        server: &SslConfig,
        client: SslConnector,
    ) -> Result<Handshake, Box<dyn std::error::Error>> {
        let acceptor = server.init_tls_server_context(Some("localhost"))?.build();
        handshake_with(acceptor, client)
    }

    /// Handshake of a client with an acceptor on the loopback, then a byte sent by the client
    fn handshake_with(
        acceptor: SslAcceptor,
        client: SslConnector,
    ) -> Result<Handshake, Box<dyn std::error::Error>> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let server = std::thread::spawn(move || -> Result<(), String> {
            let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
            let mut stream = acceptor.accept(stream).map_err(|e| e.to_string())?;
            // A client is rejected after its handshake in TLS 1.3, on the first read
            stream
                .ssl_read(&mut [0; 1])
                .map(|_| ())
                .map_err(|e| e.to_string())
        });

        let client = client
            .connect("localhost", std::net::TcpStream::connect(addr)?)
            .map_err(|e| e.to_string())
            .and_then(|mut stream| {
                stream.ssl_write(b"P").map_err(|e| e.to_string())?;
                Ok(stream
                    .ssl()
                    .peer_cert_chain()
                    .map(|chain| chain.iter().map(X509Ref::to_owned).collect())
                    .unwrap_or_default())
            });
        let server = server.join().map_err(|_| "The server panicked")?;
        Ok((server, client))
    }

    #[test]
    fn server_with_store_requires_client_certificate() -> Result<(), Box<dyn std::error::Error>> {
        let (ca, ca_key) = issue("Client CA", None, true)?;
        let mut server = SslConfig::default();
        server.set_store(Store::Cert {
            certs: vec![String::from_utf8(ca.to_pem()?)?],
        });
        let client = |cert: Option<(&X509, &PKey<Private>)>| -> Result<_, ErrorStack> {
            let mut client = SslConnector::builder(SslMethod::tls_client())?;
            client.set_verify(SslVerifyMode::NONE);
            if let Some((cert, key)) = cert {
                client.set_certificate(cert)?;
                client.set_private_key(key)?;
            }
            Ok(client.build())
        };

        let (accepted, _) = handshake(&server, client(None)?)?;
        assert!(
            accepted.is_err(),
            "A client without certificate is rejected"
        );

        let (cert, key) = issue("Stranger", None, false)?;
        let (accepted, _) = handshake(&server, client(Some((&cert, &key)))?)?;
        assert!(accepted.is_err(), "A certificate of another CA is rejected");

        let (cert, key) = issue("Client", Some((&ca, &ca_key)), false)?;
        let (accepted, connected) = handshake(&server, client(Some((&cert, &key)))?)?;
        assert_eq!(Ok(()), accepted);
        assert!(connected.is_ok());
        Ok(())
    }

    #[test]
    fn server_sends_its_certificate_chain() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "prosa-certificate-chain-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir_all(&dir)?;
        let (root, root_key) = issue("Root CA", None, true)?;
        let (intermediate, intermediate_key) =
            issue("Intermediate CA", Some((&root, &root_key)), true)?;
        let (cert, key) = issue("localhost", Some((&intermediate, &intermediate_key)), false)?;
        let (chain_path, key_path) = (dir.join("fullchain.pem"), dir.join("key.pem"));
        fs::write(
            &chain_path,
            [cert.to_pem()?, intermediate.to_pem()?].concat(),
        )?;
        fs::write(&key_path, key.private_key_to_pem_pkcs8()?)?;
        let server = SslConfig::new_cert_key(
            chain_path.to_string_lossy().into_owned(),
            key_path.to_string_lossy().into_owned(),
            None,
        );

        // The client only trusts the root, it needs the intermediate CA from the server
        let mut client = SslConfig::default();
        client.set_store(Store::Cert {
            certs: vec![String::from_utf8(root.to_pem()?)?],
        });
        let result = handshake(&server, client.init_tls_client_context()?.build());
        fs::remove_dir_all(dir)?;
        let (accepted, connected) = result?;

        assert_eq!(Ok(()), accepted);
        let served: Vec<_> = connected?
            .iter()
            .map(|cert| x509_name(cert.subject_name()))
            .collect();
        assert_eq!(vec!["CN=localhost", "CN=Intermediate CA"], served);
        Ok(())
    }

    #[test]
    fn self_signed_certificate_names_an_ipv6_host_by_its_ip()
    -> Result<(), Box<dyn std::error::Error>> {
        let acceptor = SslConfig::default()
            .init_tls_server_context(Some("[2001:db8::1]"))?
            .build();
        let names = acceptor
            .context()
            .certificate()
            .and_then(X509Ref::subject_alt_names)
            .ok_or("The certificate should have a subject alternative name")?;

        assert_eq!(1, names.len());
        assert_eq!(
            Some("2001:db8::1".parse::<IpAddr>()?),
            names[0]
                .ipaddress()
                .and_then(|ip| { <[u8; 16]>::try_from(ip).ok().map(IpAddr::from) })
        );
        Ok(())
    }

    /// Configuration of a security profile
    fn profile_config(security: SslSecurity) -> SslConfig {
        SslConfig {
            security,
            ..Default::default()
        }
    }

    /// Client of a security profile, that doesn't verify the server
    fn profile_client(security: SslSecurity) -> Result<SslConnector, ConfigError> {
        let mut client = profile_config(security).init_tls_client_context()?;
        client.set_verify(SslVerifyMode::NONE);
        Ok(client.build())
    }

    /// Client with OpenSSL defaults restricted by `setup`, that doesn't verify the server
    fn raw_client(
        setup: impl FnOnce(&mut SslConnectorBuilder) -> Result<(), ErrorStack>,
    ) -> Result<SslConnector, ErrorStack> {
        let mut client = SslConnector::builder(SslMethod::tls_client())?;
        client.set_verify(SslVerifyMode::NONE);
        setup(&mut client)?;
        Ok(client.build())
    }

    /// Signature algorithm of the certificate a client was served
    fn served_signature(connected: Result<Vec<X509>, String>) -> Result<String, String> {
        connected?
            .first()
            .map(|cert| cert.signature_algorithm().object().to_string())
            .ok_or_else(|| "No certificate served".to_string())
    }

    #[test]
    fn modern_and_intermediate_profiles_negotiate_their_versions()
    -> Result<(), Box<dyn std::error::Error>> {
        let tls12_client = || raw_client(|c| c.set_max_proto_version(Some(SslVersion::TLS1_2)));

        // Servers
        let (accepted, _) = handshake(&profile_config(SslSecurity::Modern), tls12_client()?)?;
        assert!(accepted.is_err(), "A modern server refuses TLS 1.2");
        let (accepted, connected) =
            handshake(&profile_config(SslSecurity::Intermediate), tls12_client()?)?;
        assert_eq!(Ok(()), accepted);
        assert!(connected.is_ok());

        // Clients
        let tls12_server = || -> Result<SslAcceptor, ConfigError> {
            let mut server =
                profile_config(SslSecurity::Intermediate).init_tls_server_context(None)?;
            server.set_max_proto_version(Some(SslVersion::TLS1_2))?;
            Ok(server.build())
        };
        let (_, connected) = handshake_with(tls12_server()?, profile_client(SslSecurity::Modern)?)?;
        assert!(connected.is_err(), "A modern client refuses TLS 1.2");
        let (accepted, connected) =
            handshake_with(tls12_server()?, profile_client(SslSecurity::Intermediate)?)?;
        assert_eq!(Ok(()), accepted);
        assert!(connected.is_ok());
        Ok(())
    }

    #[test]
    fn strict_profile_refuses_p256_and_falls_back_to_classic_key_exchange()
    -> Result<(), Box<dyn std::error::Error>> {
        let strict = profile_config(SslSecurity::Strict);

        let (accepted, connected) = handshake(&strict, profile_client(SslSecurity::Strict)?)?;
        assert_eq!(Ok(()), accepted);
        assert_eq!("ecdsa-with-SHA384", served_signature(connected)?);

        // A client without post-quantum key exchange uses a classic one
        let classic = raw_client(|c| c.set_groups_list("X25519:secp384r1"))?;
        assert_eq!(Ok(()), handshake(&strict, classic)?.0);

        // X448, P-384 and P-521 are accepted, P-256 isn't
        for group in ["X448", "secp384r1", "secp521r1"] {
            let client = raw_client(|c| c.set_groups_list(group))?;
            assert_eq!(Ok(()), handshake(&strict, client)?.0, "{group} is accepted");
        }
        let p256 = raw_client(|c| {
            c.set_groups_list("secp256r1")?;
            c.set_sigalgs_list("ecdsa_secp256r1_sha256")
        })?;
        assert!(handshake(&strict, p256)?.0.is_err(), "P-256 is refused");

        // A strict client refuses a server with a P-256 certificate, others accept it
        let p256_server = || -> Result<SslAcceptor, ConfigError> {
            let key = PKey::from_ec_key(EcKey::generate(
                EcGroup::from_curve_name(Nid::X9_62_PRIME256V1)?.as_ref(),
            )?)?;
            let cert = self_signed_certificate(&key, MessageDigest::sha256(), Some("localhost"))?;
            let mut server = SslAcceptor::mozilla_modern_v5(SslMethod::tls_server())?;
            server.set_private_key(&key)?;
            server.set_certificate(&cert)?;
            Ok(server.build())
        };
        let (_, connected) = handshake_with(p256_server()?, profile_client(SslSecurity::Strict)?)?;
        assert!(connected.is_err(), "A strict client refuses P-256");
        let (_, connected) = handshake_with(p256_server()?, profile_client(SslSecurity::Modern)?)?;
        assert!(connected.is_ok());
        Ok(())
    }

    #[cfg(ossl350)]
    #[test]
    fn strict_profile_is_hybrid_post_quantum() -> Result<(), Box<dyn std::error::Error>> {
        let strict = profile_config(SslSecurity::Strict);
        for group in ["X25519MLKEM768", "SecP384r1MLKEM1024"] {
            let client = raw_client(|c| c.set_groups_list(group))?;
            assert_eq!(Ok(()), handshake(&strict, client)?.0, "{group} is accepted");
        }
        let ml_kem = raw_client(|c| c.set_groups_list("MLKEM768"))?;
        assert!(
            handshake(&strict, ml_kem)?.0.is_err(),
            "A post-quantum only key exchange is refused"
        );

        // Signatures stay classic, a post-quantum only certificate is refused
        let mut seed = [0; 32];
        openssl::rand::rand_bytes(&mut seed)?;
        let key =
            PKey::private_key_from_seed(None, openssl::pkey::KeyType::ML_DSA_65, None, &seed)?;
        let cert = self_signed_certificate(&key, MessageDigest::null(), Some("localhost"))?;
        let ml_dsa_server = || -> Result<SslAcceptor, ErrorStack> {
            let mut server = SslAcceptor::mozilla_modern_v5(SslMethod::tls_server())?;
            server.set_private_key(&key)?;
            server.set_certificate(&cert)?;
            Ok(server.build())
        };
        let (_, connected) =
            handshake_with(ml_dsa_server()?, profile_client(SslSecurity::Strict)?)?;
        assert!(connected.is_err(), "A strict client refuses ML-DSA only");
        let (_, connected) =
            handshake_with(ml_dsa_server()?, profile_client(SslSecurity::Modern)?)?;
        assert!(connected.is_ok());
        Ok(())
    }

    #[test]
    fn store_loads_every_certificate_of_a_bundle() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!(
            "prosa-store-bundle-{}-{}.pem",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let first = SslConfig::default().init_tls_server_context(None)?.build();
        let second = SslConfig::default().init_tls_server_context(None)?.build();
        let mut pem = first
            .context()
            .certificate()
            .expect("certificate")
            .to_pem()?;
        pem.extend(
            second
                .context()
                .certificate()
                .expect("certificate")
                .to_pem()?,
        );
        fs::write(&path, pem)?;
        let certs = Store::get_file_certificates(&path)?;
        assert_eq!(2, certs.len());

        // A file caught half written is no store
        fs::write(&path, "half written")?;
        assert!(Store::get_file_certificates(&path).is_err());
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn alpn_protocols_are_checked() {
        assert_eq!(
            vec![b"h2".as_slice(), b"\xff".as_slice()],
            alpn_protocols(b"\x02h2\x01\xff\x06trunc").collect::<Vec<_>>()
        );

        // A client can't send an empty protocol, nor one too long for its length byte
        for alpn in [String::new(), "a".repeat(300)] {
            let mut ssl_config = SslConfig::default();
            ssl_config.set_alpn(vec!["h2".into(), alpn]);
            assert!(ssl_config.init_tls_client_context().is_err());
        }
    }
}
