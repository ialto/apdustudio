// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! Public-key cryptography for scripts (`apdustudio/crypto`'s `rsa` and `ec`): RSA's raw
//! operations, PKCS#1 v1.5 and PSS signatures and OAEP; on NIST P-256, P-384, P-521,
//! brainpoolP256r1 and brainpoolP384r1, keys, ECDH, ECDSA and the points' arithmetic; keys in
//! SPKI and PKCS#8. Primitives only, as in `crypto`: protocols (PACE, SCP11, a card's
//! certificates) are the libraries' work.
//!
//! Scripts reach it through one call, `call(op, args)`: an operation's name and its arguments
//! by name, so the bindings stay one function and the rules live here, with their tests.

use std::collections::HashMap;

use getrandom::rand_core::UnwrapErr;
use getrandom::SysRng;
use rsa::hazmat::rsa_encrypt;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BoxedUint, Oaep, Pkcs1v15Sign, PrivateKey, Pss, PublicKey};

use crate::crypto::{self, Hash};

/// An argument a script gives, by name.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Bytes(Vec<u8>),
    Text(String),
    Number(f64),
    Bool(bool),
}

/// The arguments of an operation.
#[derive(Clone, Debug, Default)]
pub struct Args(pub HashMap<String, Arg>);

impl Args {
    pub fn with(mut self, name: &str, a: Arg) -> Args {
        self.0.insert(name.into(), a);
        self
    }

    /// The option `name` when given: Err when it is of another type than `kind` (a script's
    /// `{ hashed: 1 }` is a mistake to say, not to ignore).
    fn given(&self, name: &str, kind: &str) -> Result<Option<&Arg>, String> {
        match self.0.get(name) {
            None => Ok(None),
            Some(a) if a.kind() == kind => Ok(Some(a)),
            Some(a) => Err(format!("{name} is {kind}, not {}", a.kind())),
        }
    }

    fn opt_bytes(&self, name: &str) -> Result<Option<&[u8]>, String> {
        Ok(match self.given(name, "bytes")? {
            Some(Arg::Bytes(b)) => Some(b),
            _ => None,
        })
    }

    fn bytes(&self, name: &str) -> Result<&[u8], String> {
        self.opt_bytes(name)?
            .ok_or_else(|| format!("{name} is missing (bytes)"))
    }

    fn opt_text(&self, name: &str) -> Result<Option<&str>, String> {
        Ok(match self.given(name, "text")? {
            Some(Arg::Text(t)) => Some(t),
            _ => None,
        })
    }

    fn text(&self, name: &str) -> Result<&str, String> {
        self.opt_text(name)?
            .ok_or_else(|| format!("{name} is missing (text)"))
    }

    fn opt_number(&self, name: &str) -> Result<Option<f64>, String> {
        Ok(match self.given(name, "a number")? {
            Some(Arg::Number(n)) => Some(*n),
            _ => None,
        })
    }

    fn flag(&self, name: &str) -> Result<bool, String> {
        Ok(matches!(
            self.given(name, "true or false")?,
            Some(Arg::Bool(true))
        ))
    }
}

impl Arg {
    /// What it is, as an error says it.
    fn kind(&self) -> &'static str {
        match self {
            Arg::Bytes(_) => "bytes",
            Arg::Text(_) => "text",
            Arg::Number(_) => "a number",
            Arg::Bool(_) => "true or false",
        }
    }
}

/// A part of a key: bytes, or a name (the curve).
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Bytes(Vec<u8>),
    Text(String),
}

/// What an operation gives back.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Bytes(Vec<u8>),
    Bool(bool),
    /// A key, its parts by name.
    Key(Vec<(&'static str, Part)>),
}

/// Runs `op` ("rsa.sign", "ec.ecdh"...) on `a`.
pub fn call(op: &str, a: &Args) -> Result<Out, String> {
    match op {
        "rsa.generate" => rsa_generate(a),
        "rsa.public" => {
            let out = raw(a.bytes("n")?, a.bytes("e")?, a.bytes("data")?)?;
            Ok(Out::Bytes(out))
        }
        "rsa.private" => {
            let out = raw(a.bytes("n")?, a.bytes("d")?, a.bytes("data")?)?;
            Ok(Out::Bytes(out))
        }
        "rsa.sign" => rsa_sign(a),
        "rsa.verify" => rsa_verify(a),
        "rsa.encrypt" => rsa_encrypt_oaep(a),
        "rsa.decrypt" => rsa_decrypt_oaep(a),
        "rsa.fromSpki" => {
            let k = PublicKey::from_public_key_der(a.bytes("der")?)
                .map_err(|e| format!("not an RSA public key in SPKI: {e}"))?;
            Ok(Out::Key(rsa_public_parts(&k)))
        }
        "rsa.toSpki" => {
            let der = public_key(a)?
                .to_public_key_der()
                .map_err(|e| format!("the key can't be written in SPKI: {e}"))?;
            Ok(Out::Bytes(der.as_bytes().to_vec()))
        }
        "rsa.fromPkcs8" => {
            let k = PrivateKey::from_pkcs8_der(a.bytes("der")?)
                .map_err(|e| format!("not an RSA private key in PKCS#8: {e}"))?;
            Ok(Out::Key(rsa_private_parts(&k)))
        }
        "rsa.toPkcs8" => {
            let der = private_key(a)?
                .to_pkcs8_der()
                .map_err(|e| format!("the key can't be written in PKCS#8: {e}"))?;
            Ok(Out::Bytes(der.as_bytes().to_vec()))
        }
        "ec.fromSpki" | "ec.fromPkcs8" => {
            let der = a.bytes("der")?;
            Curve::ALL
                .iter()
                .find_map(|c| c.dispatch(op, a).ok())
                .ok_or_else(|| {
                    let what = if op == "ec.fromSpki" {
                        "public key in SPKI"
                    } else {
                        "private key in PKCS#8"
                    };
                    format!(
                        "not an elliptic curve {what} on {} ({} bytes)",
                        Curve::NAMES,
                        der.len()
                    )
                })
        }
        _ if op.starts_with("ec.") => Curve::parse(a.text("curve")?)?.dispatch(op, a),
        _ => Err(format!("unknown operation {op}")),
    }
}

// ------------------------------------------------------------------------------------- RSA

/// The integer of big-endian `b`, at least `bits` wide.
fn uint(b: &[u8]) -> BoxedUint {
    BoxedUint::from_be_slice_vartime(strip(b))
}

/// `b` without its leading zeros.
fn strip(b: &[u8]) -> &[u8] {
    let i = b.iter().position(|&x| x != 0).unwrap_or(b.len());
    &b[i..]
}

/// `n` in `len` big-endian bytes (its own length if longer).
fn be(n: &BoxedUint, len: usize) -> Vec<u8> {
    let b = n.to_be_bytes();
    let s = strip(&b);
    let mut out = vec![0u8; len.saturating_sub(s.len())];
    out.extend_from_slice(s);
    out
}

/// `data` ^ `x` mod `n`: RSA's raw operation, with the public exponent or the private one.
/// `data` is a number below `n`; the result has `n`'s length.
fn raw(n: &[u8], x: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    let n_s = strip(n);
    if n_s.is_empty() || n_s[n_s.len() - 1] & 1 == 0 {
        return Err("an RSA modulus is odd".into());
    }
    if n_s.len() > 2048 {
        return Err(format!(
            "an RSA modulus is at most 16384 bits, not {}",
            n_s.len() * 8
        ));
    }
    if strip(x).is_empty() {
        return Err("the exponent is zero".into());
    }
    if strip(x).len() > n_s.len() {
        return Err("the exponent is longer than the modulus".into());
    }
    let d = strip(data);
    if d.len() > n_s.len() || (d.len() == n_s.len() && d >= n_s) {
        return Err(format!(
            "the data ({} bytes) is not below the modulus ({} bytes): an RSA operation works \
             on a number smaller than n",
            data.len(),
            n_s.len()
        ));
    }
    let nb = uint(n_s);
    let m = BoxedUint::from_be_slice(d, nb.bits_precision())
        .map_err(|e| format!("the data can't be read as a number: {e}"))?;
    let key = PublicKey::new_unchecked(nb, uint(x));
    let r = rsa_encrypt(&key, &m).map_err(|e| e.to_string())?;
    Ok(be(&r, n_s.len()))
}

/// The modulus sizes accepted outside the raw operations, in bits: older cards' keys too.
const RSA_BITS: std::ops::RangeInclusive<usize> = 512..=16384;

fn public_key(a: &Args) -> Result<PublicKey, String> {
    PublicKey::new_with_size_limits(uint(a.bytes("n")?), uint(a.bytes("e")?), RSA_BITS)
        .map_err(|e| format!("not an RSA public key: {e}"))
}

fn private_key(a: &Args) -> Result<PrivateKey, String> {
    // The same sizes as the public keys'.
    public_key(a)?;
    let primes = match (a.opt_bytes("p")?, a.opt_bytes("q")?) {
        (Some(p), Some(q)) => vec![uint(p), uint(q)],
        _ => Vec::new(),
    };
    PrivateKey::from_components(
        uint(a.bytes("n")?),
        uint(a.bytes("e")?),
        uint(a.bytes("d")?),
        primes,
    )
    .map_err(|e| {
        format!(
            "not an RSA private key: {e} (without p and q, they are found again only for an \
             exponent e of 65537 or more; rsa.private works on any key)"
        )
    })
}

fn rsa_public_parts(k: &impl PublicKeyParts) -> Vec<(&'static str, Part)> {
    let len = k.size();
    vec![
        ("n", Part::Bytes(be(k.n().as_ref(), len))),
        ("e", Part::Bytes(be(k.e(), 0))),
    ]
}

fn rsa_private_parts(k: &PrivateKey) -> Vec<(&'static str, Part)> {
    let len = k.size();
    let half = len.div_ceil(2);
    let mut parts = rsa_public_parts(k);
    parts.push(("d", Part::Bytes(be(k.d(), len))));
    if let [p, q] = k.primes() {
        parts.push(("p", Part::Bytes(be(p.as_ref(), half))));
        parts.push(("q", Part::Bytes(be(q.as_ref(), half))));
    }
    if let (Some(dp), Some(dq), Some(qinv)) = (k.dp(), k.dq(), k.qinv()) {
        parts.push(("dp", Part::Bytes(be(dp, half))));
        parts.push(("dq", Part::Bytes(be(dq, half))));
        parts.push(("qinv", Part::Bytes(be(&qinv.retrieve(), half))));
    }
    parts
}

fn rsa_generate(a: &Args) -> Result<Out, String> {
    let bits = a.opt_number("bits")?.unwrap_or(2048.0);
    if !(1024.0..=8192.0).contains(&bits) || bits % 8.0 != 0.0 {
        return Err(format!(
            "an RSA key is from 1024 to 8192 bits, a multiple of 8, not {bits}"
        ));
    }
    let e = a.opt_number("e")?.unwrap_or(65537.0);
    // NaN too: no key has an exponent that isn't a number, and the search would never end.
    if !(3.0..=f64::from(u32::MAX)).contains(&e) || e.fract() != 0.0 || e % 2.0 == 0.0 {
        return Err(format!("e is an odd number from 3 to 2^32 - 1, not {e}"));
    }
    let k = PrivateKey::new_with_exp(&mut SysRng, bits as usize, BoxedUint::from(e as u64))
        .map_err(|e| format!("no key: {e}"))?;
    Ok(Out::Key(rsa_private_parts(&k)))
}

/// Runs `$e` with `$D` the digest type of `$h`.
macro_rules! by_hash {
    ($h:expr, $D:ident => $e:expr) => {
        match $h {
            Hash::Sha1 => {
                type $D = sha1::Sha1;
                $e
            }
            Hash::Sha224 => {
                type $D = sha2::Sha224;
                $e
            }
            Hash::Sha256 => {
                type $D = sha2::Sha256;
                $e
            }
            Hash::Sha384 => {
                type $D = sha2::Sha384;
                $e
            }
            Hash::Sha512 => {
                type $D = sha2::Sha512;
                $e
            }
        }
    };
}

/// The hash a signature covers: `data` hashed, or `data` itself with `hashed`.
fn hashed(h: Hash, a: &Args) -> Result<Vec<u8>, String> {
    let data = a.bytes("data")?;
    if a.flag("hashed")? {
        let n = crypto::digest(h, b"").len();
        if data.len() != n {
            return Err(format!(
                "a {} hash is {n} bytes, not {} (hashed: true)",
                h.name(),
                data.len()
            ));
        }
        Ok(data.to_vec())
    } else {
        Ok(crypto::digest(h, data))
    }
}

/// The hash an RSA signature uses: SHA-256 unless given.
fn hash_of(a: &Args) -> Result<Hash, String> {
    match a.opt_text("hash")? {
        Some(t) => Hash::parse(t),
        None => Ok(Hash::Sha256),
    }
}

/// PKCS#1 v1.5 unless given.
fn scheme(a: &Args) -> Result<&str, String> {
    match a.opt_text("scheme")?.unwrap_or("pkcs1") {
        s @ ("pkcs1" | "pss") => Ok(s),
        s => Err(format!("unknown signature scheme {s}: pkcs1 or pss")),
    }
}

fn salt(a: &Args) -> Result<Option<usize>, String> {
    match a.opt_number("salt")? {
        None => Ok(None),
        Some(n) if (0.0..=1024.0).contains(&n) && n.fract() == 0.0 => Ok(Some(n as usize)),
        Some(n) => Err(format!("salt is a length in bytes, not {n}")),
    }
}

fn rsa_sign(a: &Args) -> Result<Out, String> {
    let scheme = scheme(a)?;
    let h = hash_of(a)?;
    let digest = hashed(h, a)?;
    let key = private_key(a)?;
    let salt = salt(a)?;
    let sig = match scheme {
        "pkcs1" => by_hash!(h, D => key.sign(Pkcs1v15Sign::new::<D>(), &digest)),
        _ => by_hash!(h, D => {
            let len = salt.unwrap_or(digest.len());
            key.sign(Pss::<D>::new_with_salt(len), &digest)
        }),
    };
    sig.map(Out::Bytes)
        .map_err(|e| format!("no signature: {e}"))
}

fn rsa_verify(a: &Args) -> Result<Out, String> {
    let scheme = scheme(a)?;
    let h = hash_of(a)?;
    let digest = hashed(h, a)?;
    let key = public_key(a)?;
    let sig = a.bytes("signature")?;
    let salt = salt(a)?;
    let ok = match scheme {
        "pkcs1" => by_hash!(h, D => key.verify(Pkcs1v15Sign::new::<D>(), &digest, sig)),
        _ => by_hash!(h, D => {
            let mut s = Pss::<D>::new();
            s.salt_len = salt;
            key.verify(s, &digest, sig)
        }),
    };
    Ok(Out::Bool(ok.is_ok()))
}

fn rsa_encrypt_oaep(a: &Args) -> Result<Out, String> {
    let h = hash_of(a)?;
    let key = public_key(a)?;
    let data = a.bytes("data")?;
    let label = a.opt_bytes("label")?.map(<[u8]>::to_vec);
    let out = by_hash!(h, D => match label {
        Some(l) => key.encrypt(&mut SysRng, Oaep::<D>::new_with_label(l), data),
        None => key.encrypt(&mut SysRng, Oaep::<D>::new(), data),
    });
    out.map(Out::Bytes)
        .map_err(|e| format!("not encrypted: {e}"))
}

fn rsa_decrypt_oaep(a: &Args) -> Result<Out, String> {
    let h = hash_of(a)?;
    let key = private_key(a)?;
    let data = a.bytes("data")?;
    let label = a.opt_bytes("label")?.map(<[u8]>::to_vec);
    let out = by_hash!(h, D => match label {
        Some(l) => key.decrypt(Oaep::<D>::new_with_label(l), data),
        None => key.decrypt(Oaep::<D>::new(), data),
    });
    out.map(Out::Bytes)
        .map_err(|e| format!("not decrypted: {e}"))
}

// --------------------------------------------------------------------------- elliptic curves

/// The curves scripts reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    P256,
    P384,
    P521,
    Bp256,
    Bp384,
}

impl Curve {
    const ALL: [Curve; 5] = [
        Curve::P256,
        Curve::P384,
        Curve::P521,
        Curve::Bp256,
        Curve::Bp384,
    ];
    const NAMES: &'static str = "P-256, P-384, P-521, brainpoolP256r1 or brainpoolP384r1";

    pub fn parse(name: &str) -> Result<Curve, String> {
        let n = name.to_ascii_lowercase().replace(['-', '_'], "");
        match n.as_str() {
            "p256" | "secp256r1" | "prime256v1" | "nistp256" => Ok(Curve::P256),
            "p384" | "secp384r1" | "nistp384" => Ok(Curve::P384),
            "p521" | "secp521r1" | "nistp521" => Ok(Curve::P521),
            "brainpoolp256r1" | "bp256" => Ok(Curve::Bp256),
            "brainpoolp384r1" | "bp384" => Ok(Curve::Bp384),
            _ => Err(format!("unknown curve \"{name}\": {}", Curve::NAMES)),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Curve::P256 => "P-256",
            Curve::P384 => "P-384",
            Curve::P521 => "P-521",
            Curve::Bp256 => "brainpoolP256r1",
            Curve::Bp384 => "brainpoolP384r1",
        }
    }

    fn dispatch(self, op: &str, a: &Args) -> Result<Out, String> {
        match self {
            Curve::P256 => p256_ops::call(op, a),
            Curve::P384 => p384_ops::call(op, a),
            Curve::P521 => p521_ops::call(op, a),
            Curve::Bp256 => bp256_ops::call(op, a),
            Curve::Bp384 => bp384_ops::call(op, a),
        }
    }
}

/// The operations on one curve, with its concrete types.
macro_rules! curve_ops {
    ($m:ident, $curve:expr, $C:ty) => {
        mod $m {
            use super::*;
            use ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier};
            use elliptic_curve::group::Group as _;
            use elliptic_curve::ff::PrimeField as _;
            use elliptic_curve::Generate as _;
            use elliptic_curve::sec1::{FromSec1Point as _, ToSec1Point as _};

            type C = $C;
            type SecretKey = elliptic_curve::SecretKey<C>;
            type PublicKey = elliptic_curve::PublicKey<C>;
            type Affine = elliptic_curve::AffinePoint<C>;
            type Projective = elliptic_curve::ProjectivePoint<C>;
            type Scalar = elliptic_curve::Scalar<C>;
            type FieldBytes = elliptic_curve::FieldBytes<C>;
            type Signature = ecdsa::Signature<C>;
            type SigningKey = ecdsa::SigningKey<C>;
            type VerifyingKey = ecdsa::VerifyingKey<C>;

            const CURVE: Curve = $curve;

            fn field_len() -> usize {
                FieldBytes::default().len()
            }

            /// `b` in the field's length, zeros before.
            fn field_bytes(b: &[u8], what: &str) -> Result<FieldBytes, String> {
                let s = strip(b);
                let n = field_len();
                if s.len() > n {
                    return Err(format!(
                        "{what} is {} bytes on {}, at most {n}",
                        b.len(),
                        CURVE.name()
                    ));
                }
                let mut fb = FieldBytes::default();
                fb[n - s.len()..].copy_from_slice(s);
                Ok(fb)
            }

            fn secret(b: &[u8]) -> Result<SecretKey, String> {
                SecretKey::from_bytes(&field_bytes(b, "d")?).map_err(|_| {
                    format!(
                        "d is not a private key on {}: from 1 to the curve's order minus 1",
                        CURVE.name()
                    )
                })
            }

            fn point(b: &[u8], what: &str) -> Result<Affine, String> {
                Option::from(Affine::from_sec1_bytes(b).ok()).ok_or_else(|| {
                    format!(
                        "{what} is not a point of {} (SEC1: 04 x y, or 02 or 03 x; {} bytes)",
                        CURVE.name(),
                        b.len()
                    )
                })
            }

            fn public(b: &[u8], what: &str) -> Result<PublicKey, String> {
                PublicKey::from_affine(point(b, what)?)
                    .map_err(|_| format!("{what} is the point at infinity"))
            }

            fn encode(p: &Affine, compress: bool) -> Vec<u8> {
                p.to_sec1_point(compress).as_bytes().to_vec()
            }

            fn finite(p: Projective, compress: bool) -> Result<Vec<u8>, String> {
                if bool::from(p.is_identity()) {
                    return Err("the result is the point at infinity".into());
                }
                Ok(encode(&p.to_affine(), compress))
            }

            fn scalar(b: &[u8]) -> Result<Scalar, String> {
                let fb = field_bytes(b, "the scalar")?;
                Option::from(Scalar::from_repr(fb)).ok_or_else(|| {
                    format!(
                        "the scalar is not below the order of {}",
                        CURVE.name()
                    )
                })
            }

            fn key_parts(sk: &SecretKey) -> Vec<(&'static str, Part)> {
                vec![
                    ("curve", Part::Text(CURVE.name().into())),
                    ("d", Part::Bytes(sk.to_bytes().to_vec())),
                    ("Q", Part::Bytes(encode(sk.public_key().as_affine(), false))),
                ]
            }

            /// What ECDSA signs: `data` hashed, with the hash of the curve's size unless
            /// given; with `hashed`, `data` itself.
            fn prehash(a: &Args) -> Result<Vec<u8>, String> {
                let h = match a.opt_text("hash")? {
                    Some(t) => Hash::parse(t)?,
                    None if a.flag("hashed")? => return Ok(a.bytes("data")?.to_vec()),
                    None => match field_len() {
                        0..=32 => Hash::Sha256,
                        33..=48 => Hash::Sha384,
                        _ => Hash::Sha512,
                    },
                };
                hashed(h, a)
            }

            fn der_format(a: &Args) -> Result<bool, String> {
                match a.opt_text("format")? {
                    None | Some("raw") => Ok(false),
                    Some("der") => Ok(true),
                    Some(f) => Err(format!("unknown signature format {f}: raw (r s) or der")),
                }
            }

            pub fn call(op: &str, a: &Args) -> Result<Out, String> {
                let compress = a.flag("compressed")?;
                match op {
                    "ec.generate" => {
                        let sk = SecretKey::generate_from_rng(&mut UnwrapErr(SysRng));
                        Ok(Out::Key(key_parts(&sk)))
                    }
                    "ec.public" => {
                        let sk = secret(a.bytes("d")?)?;
                        Ok(Out::Bytes(encode(sk.public_key().as_affine(), compress)))
                    }
                    "ec.ecdh" => {
                        let sk = secret(a.bytes("d")?)?;
                        let peer = public(a.bytes("Q")?, "the other party's Q")?;
                        let shared = elliptic_curve::ecdh::diffie_hellman(
                            sk.to_nonzero_scalar(),
                            peer.as_affine(),
                        );
                        Ok(Out::Bytes(shared.raw_secret_bytes().to_vec()))
                    }
                    "ec.sign" => {
                        let key = SigningKey::from(&secret(a.bytes("d")?)?);
                        let s: Signature = key
                            .sign_prehash(&prehash(a)?)
                            .map_err(|e| format!("no signature: {e}"))?;
                        Ok(Out::Bytes(if der_format(a)? {
                            s.to_der().to_bytes().to_vec()
                        } else {
                            s.to_bytes().to_vec()
                        }))
                    }
                    "ec.verify" => {
                        let key = VerifyingKey::from(&public(a.bytes("Q")?, "Q")?);
                        let b = a.bytes("signature")?;
                        let s = if der_format(a)? {
                            Signature::from_der(b)
                        } else {
                            Signature::from_slice(b)
                        };
                        let ok = match s {
                            Ok(s) => key.verify_prehash(&prehash(a)?, &s).is_ok(),
                            Err(_) => false,
                        };
                        Ok(Out::Bool(ok))
                    }
                    "ec.mul" => {
                        let k = scalar(a.bytes("k")?)?;
                        let p = match a.opt_bytes("P")? {
                            Some(b) => Projective::from(point(b, "P")?),
                            None => Projective::generator(),
                        };
                        Ok(Out::Bytes(finite(p * k, compress)?))
                    }
                    "ec.add" => {
                        let p = Projective::from(point(a.bytes("P")?, "P")?);
                        let q = Projective::from(point(a.bytes("Q")?, "Q")?);
                        Ok(Out::Bytes(finite(p + q, compress)?))
                    }
                    "ec.point" => {
                        let p = point(a.bytes("P")?, "P")?;
                        Ok(Out::Bytes(encode(&p, compress)))
                    }
                    "ec.order" => {
                        let n = <C as elliptic_curve::Curve>::ORDER;
                        let b = n.to_be_bytes();
                        Ok(Out::Bytes(strip(b.as_ref()).to_vec()))
                    }
                    "ec.fromSpki" => {
                        let k = PublicKey::from_public_key_der(a.bytes("der")?)
                            .map_err(|e| e.to_string())?;
                        Ok(Out::Key(vec![
                            ("curve", Part::Text(CURVE.name().into())),
                            ("Q", Part::Bytes(encode(k.as_affine(), false))),
                        ]))
                    }
                    "ec.toSpki" => {
                        let der = public(a.bytes("Q")?, "Q")?
                            .to_public_key_der()
                            .map_err(|e| format!("the key can't be written in SPKI: {e}"))?;
                        Ok(Out::Bytes(der.as_bytes().to_vec()))
                    }
                    "ec.fromPkcs8" => {
                        let k = SecretKey::from_pkcs8_der(a.bytes("der")?)
                            .map_err(|e| e.to_string())?;
                        Ok(Out::Key(key_parts(&k)))
                    }
                    "ec.toPkcs8" => {
                        let der = secret(a.bytes("d")?)?
                            .to_pkcs8_der()
                            .map_err(|e| format!("the key can't be written in PKCS#8: {e}"))?;
                        Ok(Out::Bytes(der.as_bytes().to_vec()))
                    }
                    _ => Err(format!("unknown operation {op}")),
                }
            }
        }
    };
}

curve_ops!(p256_ops, Curve::P256, p256::NistP256);
curve_ops!(p384_ops, Curve::P384, p384::NistP384);
curve_ops!(p521_ops, Curve::P521, p521::NistP521);
curve_ops!(bp256_ops, Curve::Bp256, bp256::BrainpoolP256r1);
curve_ops!(bp384_ops, Curve::Bp384, bp384::BrainpoolP384r1);

#[cfg(test)]
mod tests;
