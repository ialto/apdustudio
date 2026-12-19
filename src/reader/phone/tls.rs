// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The link's encryption: TLS 1.3 only, with rustls and its default provider, aws-lc-rs, and
//! its default key exchange groups. Both ends are authenticated by the SHA-256 fingerprint of
//! their certificate, exchanged when they pair: no certificate authority, no password.
//!
//! ApduStudio makes its key and its certificate once (`Identity`), kept beside its settings.
//! A phone's certificate is accepted when its fingerprint is a paired phone's, or while a
//! pairing is open (`listener`, which then asks for the pairing's token), and only once the
//! handshake proved the phone holds its key.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, ServerConfig,
    SignatureScheme,
};
use sha2::{Digest, Sha256};

/// The file beside the settings that keeps ApduStudio's key and certificate for the link.
pub const IDENTITY_FILE: &str = "ApduStudio-phone-link.pem";

/// Where ApduStudio's identity is kept, beside the settings file `settings`.
pub fn identity_path(settings: &Path) -> PathBuf {
    settings.with_file_name(IDENTITY_FILE)
}

// ---------------------------------------------------------------------- fingerprint

/// The SHA-256 of a certificate (its DER encoding).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    pub fn of(cert: &[u8]) -> Fingerprint {
        Fingerprint(Sha256::digest(cert).into())
    }

    /// Its 64 hex digits, as the settings keep it.
    pub fn hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02X}")).collect()
    }

    /// Reads 64 hex digits, spaces and colons left aside.
    pub fn parse(text: &str) -> Option<Fingerprint> {
        let digits: Vec<u8> = text.bytes().filter(|b| !matches!(b, b' ' | b':')).collect();
        if digits.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, pair) in digits.chunks(2).enumerate() {
            out[i] = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        Some(Fingerprint(out))
    }

    /// Its first eight bytes in groups of two, for a person to compare: "9F86 D081 884C 7D65".
    pub fn short(&self) -> String {
        self.0[..8]
            .chunks(2)
            .map(|c| format!("{:02X}{:02X}", c[0], c[1]))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({})", self.hex())
    }
}

impl fmt::Display for Fingerprint {
    /// Colon-separated, as certificate tools show it: "9F:86:D0:...".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.0.iter().map(|b| format!("{b:02X}")).collect();
        f.write_str(&parts.join(":"))
    }
}

/// The fingerprint of the certificate the other end presented, once the handshake is done.
pub fn peer_fingerprint(conn: &rustls::CommonState) -> Option<Fingerprint> {
    conn.peer_certificates()
        .and_then(|c| c.first())
        .map(|c| Fingerprint::of(c))
}

// ------------------------------------------------------------------------ identity

/// A key and its self-signed certificate: ApduStudio's, made once and kept; a test phone's.
pub struct Identity {
    pub cert: CertificateDer<'static>,
    key: PrivatePkcs8KeyDer<'static>,
    pub fingerprint: Fingerprint,
}

impl Clone for Identity {
    fn clone(&self) -> Identity {
        Identity {
            cert: self.cert.clone(),
            key: self.key.clone_key(),
            fingerprint: self.fingerprint,
        }
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

impl Identity {
    /// A new key (ECDSA on P-256) and a certificate for it, named `name`, valid as long as
    /// rcgen's default allows: the fingerprint is what the other end checks.
    pub fn generate(name: &str) -> Result<Identity, String> {
        let key = rcgen::KeyPair::generate().map_err(|e| format!("making a key failed: {e}"))?;
        let mut params = rcgen::CertificateParams::default();
        let mut dn = rcgen::DistinguishedName::new();
        dn.push(rcgen::DnType::CommonName, name);
        params.distinguished_name = dn;
        let cert = params
            .self_signed(&key)
            .map_err(|e| format!("making a certificate failed: {e}"))?;
        Ok(Identity::from_der(cert.der().to_vec(), key.serialize_der()))
    }

    fn from_der(cert: Vec<u8>, key: Vec<u8>) -> Identity {
        Identity {
            fingerprint: Fingerprint::of(&cert),
            cert: CertificateDer::from(cert),
            key: PrivatePkcs8KeyDer::from(key),
        }
    }

    /// The certificate and the key as PEM text.
    fn pem(&self) -> Result<String, String> {
        let block = |label, der: &[u8]| {
            pem_rfc7468::encode_string(label, pem_rfc7468::LineEnding::LF, der)
                .map_err(|e| format!("writing {label} failed: {e}"))
        };
        Ok(format!(
            "{}{}",
            block("CERTIFICATE", self.cert.as_ref())?,
            block("PRIVATE KEY", self.key.secret_pkcs8_der())?
        ))
    }

    /// Reads an identity written by `save`.
    pub fn load(path: &Path) -> Result<Identity, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let (mut cert, mut key) = (None, None);
        let mut rest = text.as_str();
        // Each block, from its BEGIN line to the end of its END line.
        while let Some(start) = rest.find("-----BEGIN ") {
            let block = &rest[start..];
            let Some(end) = block.find("-----END ") else {
                break;
            };
            let Some(close) = block[end + 9..].find("-----") else {
                break;
            };
            let len = end + 9 + close + 5;
            if let Ok((label, der)) = pem_rfc7468::decode_vec(&block.as_bytes()[..len]) {
                match label {
                    "CERTIFICATE" => cert = Some(der),
                    "PRIVATE KEY" => key = Some(der),
                    _ => {}
                }
            }
            rest = &block[len..];
        }
        match (cert, key) {
            (Some(c), Some(k)) => {
                rcgen::KeyPair::try_from(k.as_slice())
                    .map_err(|e| format!("its key can't be read: {e}"))?;
                Ok(Identity::from_der(c, k))
            }
            _ => Err("it doesn't hold a certificate and its key".into()),
        }
    }

    /// Writes the certificate and the key, readable by the person only where the system says
    /// so (on Unix, mode 600; on Windows, the settings' folder is the person's own).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = self.pem()?;
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".tmp");
        let tmp = path.with_file_name(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options.open(&tmp).and_then(|mut f| {
            std::io::Write::write_all(&mut f, text.as_bytes())?;
            f.sync_all()
        });
        written
            .and_then(|_| std::fs::rename(&tmp, path))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                e.to_string()
            })
    }

    /// The identity kept in `path`, or a new one, made and kept there. True when it is new.
    pub fn load_or_create(path: &Path) -> Result<(Identity, bool), String> {
        match Identity::load(path) {
            Ok(id) => Ok((id, false)),
            Err(_) if !path.exists() => {
                let id = Identity::generate(crate::app::APP_NAME)?;
                id.save(path)
                    .map_err(|e| format!("{} could not be written: {e}", path.display()))?;
                Ok((id, true))
            }
            Err(e) => Err(format!("{} can't be read: {e}", path.display())),
        }
    }

    fn key_der(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.key.clone_key())
    }
}

// ------------------------------------------------------------------------ configs

/// rustls's default provider, aws-lc-rs, with its default groups and suites.
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// Says whether a phone's certificate, by its fingerprint, may finish the handshake.
pub type Accept = Arc<dyn Fn(&Fingerprint) -> bool + Send + Sync>;

/// ApduStudio's side: TLS 1.3 only, with `identity`; a phone must present a certificate whose
/// fingerprint `accept` takes.
pub fn server_config(identity: &Identity, accept: Accept) -> Result<Arc<ServerConfig>, String> {
    let provider = provider();
    let verifier = Arc::new(PinnedPhones {
        accept,
        algorithms: provider.signature_verification_algorithms,
    });
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![identity.cert.clone()], identity.key_der())
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(config))
}

/// A phone's side, as the tests' fake phone speaks it: TLS 1.3, with `identity`, to the PC
/// whose certificate has the fingerprint `pc`.
pub fn client_config(identity: &Identity, pc: Fingerprint) -> Result<Arc<ClientConfig>, String> {
    let provider = provider();
    let verifier = Arc::new(PinnedPc {
        pc,
        algorithms: provider.signature_verification_algorithms,
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(vec![identity.cert.clone()], identity.key_der())
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(config))
}

/// The name a phone gives the PC in its handshake: the link checks fingerprints, not names.
pub fn server_name() -> ServerName<'static> {
    ServerName::try_from("apdustudio.invalid").expect("a valid name")
}

/// Takes a phone's certificate by its fingerprint, once its handshake signature checks out.
struct PinnedPhones {
    accept: Accept,
    algorithms: WebPkiSupportedAlgorithms,
}

impl fmt::Debug for PinnedPhones {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PinnedPhones")
    }
}

/// What a certificate whose fingerprint isn't taken gets.
fn unknown() -> rustls::Error {
    rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)
}

impl ClientCertVerifier for PinnedPhones {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        if (self.accept)(&Fingerprint::of(end_entity)) {
            Ok(ClientCertVerified::assertion())
        } else {
            Err(unknown())
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        // TLS 1.3 only: never asked.
        Err(rustls::Error::General("TLS 1.2 isn't offered".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// Takes the PC's certificate only when its fingerprint is the one paired.
struct PinnedPc {
    pc: Fingerprint,
    algorithms: WebPkiSupportedAlgorithms,
}

impl fmt::Debug for PinnedPc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PinnedPc({:?})", self.pc)
    }
}

impl ServerCertVerifier for PinnedPc {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if Fingerprint::of(end_entity) == self.pc {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(unknown())
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 isn't offered".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}
