// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The link's encryption: TLS 1.3 only, with rustls and its default provider, aws-lc-rs, and
//! its default key exchange groups. Both ends are authenticated by the SHA-256 fingerprint of
//! their certificate, exchanged when they pair: no certificate authority, no password.
//!
//! ApduStudio makes its key and its certificate once (`Identity`), kept in a file of their own
//! in the person's local folder (`key_folder`), apart from the settings: on Windows in
//! `%LOCALAPPDATA%`, which a domain doesn't copy to its servers, protected for the person by
//! the system (DPAPI); elsewhere readable by the person only (mode 600). The key makes the PC
//! for every paired phone: nothing of it goes to the log, `--json`, scripts or agents, and
//! **New identity** makes another (`Identity::renew`). A phone's certificate is accepted when its fingerprint is a paired phone's, or while a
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

/// The file that keeps ApduStudio's key and certificate for the link.
pub const IDENTITY_FILE: &str = "phone-link.key";

/// The person's local folder for ApduStudio's key: `%LOCALAPPDATA%\ApduStudio` on Windows (not
/// the roaming profile the settings are in), `~/Library/Application Support/ApduStudio` on
/// macOS, `$XDG_DATA_HOME/apdu-studio` (else `~/.local/share/apdu-studio`) elsewhere. None
/// without the system's variables.
pub fn key_folder() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    Some(if cfg!(windows) {
        var("LOCALAPPDATA")?.join("ApduStudio")
    } else if cfg!(target_os = "macos") {
        var("HOME")?
            .join("Library")
            .join("Application Support")
            .join("ApduStudio")
    } else {
        var("XDG_DATA_HOME")
            .or_else(|| var("HOME").map(|h| h.join(".local").join("share")))?
            .join("apdu-studio")
    })
}

/// Where ApduStudio keeps its identity for the settings file `settings`: in the person's local
/// folder (`key_folder`) for their settings (`settings::default_path`), beside any other
/// settings file (the tests').
pub fn identity_path(settings: &Path) -> PathBuf {
    match (crate::settings::default_path(), key_folder()) {
        (Some(theirs), Some(folder)) if theirs == settings => folder.join(IDENTITY_FILE),
        _ => settings.with_file_name(IDENTITY_FILE),
    }
}

// ---------------------------------------------------------------------- fingerprint

/// What names a key (§3.4): the SHA-256 of the DER encoding of a certificate's
/// SubjectPublicKeyInfo. It stays the same when the certificate is made again on the same key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// The fingerprint of a certificate in DER; None for bytes that aren't one.
    pub fn of(cert: &[u8]) -> Option<Fingerprint> {
        spki(cert).map(|k| Fingerprint(Sha256::digest(k).into()))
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
        .and_then(|c| Fingerprint::of(c))
}

/// A certificate's SubjectPublicKeyInfo, its whole DER encoding (RFC 5280, §4.1): the seventh
/// element of the TBSCertificate, after its version, serial number, signature algorithm,
/// issuer, validity and subject. None for bytes that aren't a certificate's DER.
fn spki(cert: &[u8]) -> Option<&[u8]> {
    let (0x30, certificate, _) = der(cert)? else {
        return None;
    };
    let (0x30, tbs, _) = der(certificate)? else {
        return None;
    };
    let mut rest = tbs;
    // The version, [0] EXPLICIT, is absent from a version 1 certificate.
    if rest.first() == Some(&0xA0) {
        rest = der(rest)?.2;
    }
    // The serial number, the signature algorithm, the issuer, the validity, the subject.
    for tag in [0x02, 0x30, 0x30, 0x30, 0x30] {
        let (t, _, after) = der(rest)?;
        if t != tag {
            return None;
        }
        rest = after;
    }
    match der(rest)? {
        (0x30, _, after) => Some(&rest[..rest.len() - after.len()]),
        _ => None,
    }
}

/// The DER element that `bytes` starts with: its tag (one byte), its contents, and what
/// follows it. None when it is cut short or its length isn't DER's: DER writes a length in
/// the fewest bytes (X.690, 10.1), so a long form for less than 128, or one that starts with a
/// zero byte, isn't.
fn der(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = bytes.split_first()?;
    if tag & 0x1F == 0x1F {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7F);
        if n == 0 || n > 3 || rest.len() < n || rest[0] == 0 {
            return None;
        }
        let len = rest[..n]
            .iter()
            .fold(0usize, |len, &b| len << 8 | usize::from(b));
        if len < 0x80 {
            return None;
        }
        (len, &rest[n..])
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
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
        Identity::from_der(cert.der().to_vec(), key.serialize_der())
    }

    fn from_der(cert: Vec<u8>, key: Vec<u8>) -> Result<Identity, String> {
        Ok(Identity {
            fingerprint: Fingerprint::of(&cert)
                .ok_or("its certificate can't be read as X.509's DER")?,
            cert: CertificateDer::from(cert),
            key: PrivatePkcs8KeyDer::from(key),
        })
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
        let kept = std::fs::read(path).map_err(|e| e.to_string())?;
        let text = String::from_utf8(unprotect(&kept)?)
            .map_err(|_| "it doesn't hold a certificate and its key".to_string())?;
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
                Identity::from_der(c, k)
            }
            _ => Err("it doesn't hold a certificate and its key".into()),
        }
    }

    /// Writes the certificate and the key for the person only: protected by the system for
    /// them on Windows (DPAPI), readable by them only elsewhere (mode 600, its folder 700).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            let mut b = std::fs::DirBuilder::new();
            b.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            b.create(dir).map_err(|e| e.to_string())?;
            // The person's own folder for the key, made before with a looser mode: theirs only.
            #[cfg(unix)]
            if key_folder().as_deref() == Some(dir) {
                owner_only(dir)?;
            }
        }
        let text = protect(self.pem()?.as_bytes())?;
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".tmp");
        let tmp = path.with_file_name(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options.open(&tmp).and_then(|mut f| {
            std::io::Write::write_all(&mut f, &text)?;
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

    /// A new identity, kept in `path` in place of the last: every phone paired with the last
    /// must pair again. For a key that may have leaked, or a file that can't be read.
    pub fn renew(path: &Path) -> Result<Identity, String> {
        let id = Identity::generate(crate::app::APP_NAME)?;
        id.save(path)
            .map_err(|e| format!("{} could not be written: {e}", path.display()))?;
        Ok(id)
    }

    fn key_der(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.key.clone_key())
    }
}

// ------------------------------------------------------------------------ protection

/// A folder readable by its owner only (700), if it was looser; left alone otherwise.
#[cfg(unix)]
fn owner_only(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(dir)
        .map_err(|e| e.to_string())?
        .permissions()
        .mode();
    if mode & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{} can't be made yours only: {e}", dir.display()))?;
    }
    Ok(())
}

/// The identity's bytes as the file keeps them: on Windows encrypted for the person by the
/// system (DPAPI, `CryptProtectData`), which only they, logged on to this PC, can read back;
/// elsewhere as they are, the file's mode keeping others out.
#[cfg(windows)]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(data, true)
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(data, false).map_err(|e| {
        format!(
            "Windows can't decrypt it ({e}): it was written for another user or on another PC. \
             New identity (in the Phones dialog, or apdustudio-cli phone new-identity) makes \
             another"
        )
    })
}

#[cfg(not(windows))]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

#[cfg(not(windows))]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

/// DPAPI for the current user, without any window (`CRYPTPROTECT_UI_FORBIDDEN`).
#[cfg(windows)]
fn dpapi(data: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let len = u32::try_from(data.len()).map_err(|_| "too long".to_string())?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: `input` points to `data`, which outlives the call and which it only reads; the
    // call fills `out` with a buffer of its own, copied then freed with LocalFree as its
    // documentation says. No prompt, no entropy, no description.
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: on success `out` holds `cbData` bytes at `pbData`, ours to free.
    let bytes = unsafe {
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        bytes
    };
    Ok(bytes)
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
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![identity.cert.clone()], identity.key_der())
        .map_err(|e| e.to_string())?;
    // No resumption: a resumed session skips the phone's certificate, so a phone forgotten
    // since its last link would get through. Every handshake is a full one, checked against
    // the phones paired now; and no early data.
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    config.max_early_data_size = 0;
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
        if Fingerprint::of(end_entity).is_some_and(|f| (self.accept)(&f)) {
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
        if Fingerprint::of(end_entity) == Some(self.pc) {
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A file of the transcripts' folder, `tests/phone-link`.
    pub(crate) fn link_file(name: &str) -> String {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/phone-link")
            .join(name);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// A certificate of the transcripts' folder, in DER.
    pub(crate) fn link_cert(name: &str) -> Vec<u8> {
        pem_rfc7468::decode_vec(link_file(name).trim().as_bytes())
            .expect("a PEM certificate")
            .1
    }

    /// The vectors of one kind.
    pub(crate) fn link_vectors(kind: &str) -> Vec<serde_json::Value> {
        link_file("vectors.jsonl")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("a vector"))
            .filter(|v| v["vector"] == kind)
            .collect()
    }

    fn hex_bytes(text: &str) -> Vec<u8> {
        text.split(' ')
            .map(|b| u8::from_str_radix(b, 16).expect("hex"))
            .collect()
    }

    /// The fingerprint is the SHA-256 of the certificate's SubjectPublicKeyInfo (§3.4).
    #[test]
    fn der_lengths_are_read_in_their_shortest_form_only() {
        let long = |head: &[u8]| {
            let mut v = head.to_vec();
            v.extend(vec![0xAB; 200]);
            v
        };
        // Short form, and long forms of the fewest bytes.
        assert_eq!(
            der(&[0x04, 0x02, 0x01, 0x02, 0x05]),
            Some((0x04, &[1, 2][..], &[5][..]))
        );
        assert_eq!(
            der(&long(&[0x04, 0x81, 0xC8])).map(|d| d.1.len()),
            Some(200)
        );
        // Not DER's: a long form for less than 128, a long form starting with a zero, the
        // indefinite form, a tag of more than one byte, a length past the end.
        assert_eq!(der(&[0x04, 0x81, 0x02, 0x01, 0x02]), None);
        assert_eq!(der(&long(&[0x04, 0x82, 0x00, 0xC8])), None);
        assert_eq!(der(&[0x30, 0x80, 0x00, 0x00]), None);
        assert_eq!(der(&[0x1F, 0x01, 0x00]), None);
        assert_eq!(der(&[0x04, 0x03, 0x01]), None);
    }

    #[test]
    fn the_fingerprint_vectors() {
        let all = link_vectors("fingerprint");
        assert!(all.len() >= 4);
        for v in all {
            let cert = link_cert(v["certificate"].as_str().unwrap());
            assert_eq!(
                spki(&cert),
                Some(hex_bytes(v["spki"].as_str().unwrap()).as_slice()),
                "{v}"
            );
            assert_eq!(
                Fingerprint::of(&cert),
                Fingerprint::parse(v["sha256"].as_str().unwrap()),
                "{v}"
            );
        }
        // An identity's fingerprint names its key: a certificate made again on the same key
        // keeps it.
        let id = Identity::generate("ApduStudio").unwrap();
        assert_eq!(Fingerprint::of(&id.cert), Some(id.fingerprint));
        // Bytes that aren't a certificate have none.
        let bad: [&[u8]; 4] = [b"", b"\x30", b"\x30\x03\x02\x01\x01", b"ApduStudio"];
        for bad in bad {
            assert_eq!(Fingerprint::of(bad), None, "{bad:?}");
        }
        let cert = link_cert("pc-cert.pem");
        for cut in [1, 10, 100, cert.len() / 2] {
            assert_eq!(Fingerprint::of(&cert[..cut]), None, "cut at {cut}");
        }
    }

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("apdustudio-identity-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// The identity is made once and read back the same; the file never holds the key in
    /// clear on Windows, and only its owner may read it elsewhere. New identity makes another.
    #[test]
    fn the_identity_is_kept_for_the_person_only_and_renewed() {
        let dir = folder("kept");
        let path = dir.join("keys").join(IDENTITY_FILE);
        let (made, new) = Identity::load_or_create(&path).unwrap();
        assert!(new);
        let (read, new) = Identity::load_or_create(&path).unwrap();
        assert!(!new);
        assert_eq!(read.fingerprint, made.fingerprint);
        assert_eq!(read.key.secret_pkcs8_der(), made.key.secret_pkcs8_der());
        let kept = std::fs::read(&path).unwrap();
        #[cfg(windows)]
        {
            let text = String::from_utf8_lossy(&kept);
            assert!(!text.contains("PRIVATE KEY"), "encrypted by DPAPI");
            assert!(!kept
                .windows(made.cert.len())
                .any(|w| w == made.cert.as_ref()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(path.parent().unwrap()), 0o700);
            assert!(String::from_utf8_lossy(&kept).contains("PRIVATE KEY"));
        }
        let renewed = Identity::renew(&path).unwrap();
        assert_ne!(renewed.fingerprint, made.fingerprint);
        assert_eq!(
            Identity::load(&path).unwrap().fingerprint,
            renewed.fingerprint
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file that isn't an identity, or (on Windows) one written for another user, is said,
    /// and isn't written over.
    #[test]
    fn an_identity_that_can_t_be_read_is_said_and_kept() {
        let dir = folder("bad");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(IDENTITY_FILE);
        std::fs::write(&path, b"not an identity").unwrap();
        let e = Identity::load_or_create(&path).unwrap_err();
        assert!(e.contains("can't be read"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), b"not an identity");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A key folder that exists with a looser mode is made its owner's only.
    #[cfg(unix)]
    #[test]
    fn a_looser_key_folder_is_made_the_owner_s_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("loose");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        owner_only(&dir).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The person's own settings keep the key in their local folder; any other settings file
    /// (the tests') keeps it beside itself.
    #[test]
    fn the_key_is_apart_from_the_person_s_settings() {
        let elsewhere = std::env::temp_dir().join("ApduStudio.toml");
        assert_eq!(
            identity_path(&elsewhere),
            std::env::temp_dir().join(IDENTITY_FILE)
        );
        if let (Some(theirs), Some(folder)) = (crate::settings::default_path(), key_folder()) {
            assert_eq!(identity_path(&theirs), folder.join(IDENTITY_FILE));
            #[cfg(windows)]
            assert_ne!(folder.parent(), theirs.parent().and_then(Path::parent));
        }
    }
}
