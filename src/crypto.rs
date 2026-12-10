// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! The cryptographic primitives scripts use (`apdustudio/crypto`): DES, TDES and AES in ECB and
//! CBC, the MACs of ISO/IEC 9797-1 (algorithms 1 and 3) and CMAC, SHA-1 and SHA-2, HMAC,
//! random bytes. Primitives only: no padding is added (the caller pads), and session keys,
//! derivations and secure channels are the libraries' work.

use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};
use des::{Des, TdesEde2, TdesEde3};
use sha1::Sha1;
use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};

/// A block cipher family; the key's length picks the variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cipher {
    /// DES, 8-byte keys.
    Des,
    /// TDES (EDE), 16-byte (two keys) or 24-byte (three keys) keys.
    Tdes,
    /// AES, 16, 24 or 32-byte keys.
    Aes,
}

impl Cipher {
    pub fn parse(name: &str) -> Result<Cipher, String> {
        match name.to_ascii_lowercase().as_str() {
            "des" => Ok(Cipher::Des),
            "tdes" | "3des" | "des3" => Ok(Cipher::Tdes),
            "aes" => Ok(Cipher::Aes),
            _ => Err(format!("unknown cipher \"{name}\": des, tdes or aes")),
        }
    }

    pub fn block_size(self) -> usize {
        match self {
            Cipher::Des | Cipher::Tdes => 8,
            Cipher::Aes => 16,
        }
    }
}

/// The two modes; the caller chains anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Ecb,
    Cbc,
}

/// A cipher with its key set.
enum Keyed {
    Des(Box<Des>),
    Tdes2(Box<TdesEde2>),
    Tdes3(Box<TdesEde3>),
    Aes128(Box<Aes128>),
    Aes192(Box<Aes192>),
    Aes256(Box<Aes256>),
}

fn block<C: BlockCipherEncrypt + BlockCipherDecrypt>(c: &C, data: &mut [u8], encrypt: bool) {
    let mut b = aes::cipher::Block::<C>::default();
    b.copy_from_slice(data);
    if encrypt {
        c.encrypt_block(&mut b);
    } else {
        c.decrypt_block(&mut b);
    }
    data.copy_from_slice(&b);
}

impl Keyed {
    fn new(cipher: Cipher, key: &[u8]) -> Result<Keyed, String> {
        let bad = || match cipher {
            Cipher::Des => format!("a DES key is 8 bytes, not {}", key.len()),
            Cipher::Tdes => format!("a TDES key is 16 or 24 bytes, not {}", key.len()),
            Cipher::Aes => format!("an AES key is 16, 24 or 32 bytes, not {}", key.len()),
        };
        let k = match (cipher, key.len()) {
            (Cipher::Des, 8) => Des::new_from_slice(key).map(|c| Keyed::Des(Box::new(c))),
            (Cipher::Tdes, 16) => TdesEde2::new_from_slice(key).map(|c| Keyed::Tdes2(Box::new(c))),
            (Cipher::Tdes, 24) => TdesEde3::new_from_slice(key).map(|c| Keyed::Tdes3(Box::new(c))),
            (Cipher::Aes, 16) => Aes128::new_from_slice(key).map(|c| Keyed::Aes128(Box::new(c))),
            (Cipher::Aes, 24) => Aes192::new_from_slice(key).map(|c| Keyed::Aes192(Box::new(c))),
            (Cipher::Aes, 32) => Aes256::new_from_slice(key).map(|c| Keyed::Aes256(Box::new(c))),
            _ => return Err(bad()),
        };
        k.map_err(|_| bad())
    }

    /// Encrypts or decrypts one block in place.
    fn block(&self, data: &mut [u8], encrypt: bool) {
        match self {
            Keyed::Des(c) => block(c.as_ref(), data, encrypt),
            Keyed::Tdes2(c) => block(c.as_ref(), data, encrypt),
            Keyed::Tdes3(c) => block(c.as_ref(), data, encrypt),
            Keyed::Aes128(c) => block(c.as_ref(), data, encrypt),
            Keyed::Aes192(c) => block(c.as_ref(), data, encrypt),
            Keyed::Aes256(c) => block(c.as_ref(), data, encrypt),
        }
    }
}

fn check_blocks(cipher: Cipher, what: &str, data: &[u8]) -> Result<(), String> {
    let n = cipher.block_size();
    if !data.len().is_multiple_of(n) {
        return Err(format!(
            "{what} is {} bytes, not a multiple of the {n}-byte block: pad it first",
            data.len()
        ));
    }
    Ok(())
}

fn check_iv(cipher: Cipher, iv: &[u8]) -> Result<(), String> {
    let n = cipher.block_size();
    if iv.len() != n {
        return Err(format!("the IV is {} bytes, not {n}", iv.len()));
    }
    Ok(())
}

/// Encrypts (`encrypt`) or decrypts `data`, a whole number of blocks. `iv` is CBC's initial
/// vector (zeros when None).
pub fn cipher(
    cipher: Cipher,
    mode: Mode,
    encrypt: bool,
    key: &[u8],
    iv: Option<&[u8]>,
    data: &[u8],
) -> Result<Vec<u8>, String> {
    let k = Keyed::new(cipher, key)?;
    check_blocks(cipher, "the data", data)?;
    let n = cipher.block_size();
    let mut chain = match iv {
        Some(iv) => {
            check_iv(cipher, iv)?;
            iv.to_vec()
        }
        None => vec![0; n],
    };
    let mut out = data.to_vec();
    for b in out.chunks_mut(n) {
        match (mode, encrypt) {
            (Mode::Ecb, _) => k.block(b, encrypt),
            (Mode::Cbc, true) => {
                xor_into(b, &chain);
                k.block(b, true);
                chain.copy_from_slice(b);
            }
            (Mode::Cbc, false) => {
                let saved = b.to_vec();
                k.block(b, false);
                xor_into(b, &chain);
                chain = saved;
            }
        }
    }
    Ok(out)
}

fn xor_into(a: &mut [u8], b: &[u8]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x ^= y;
    }
}

/// ISO/IEC 9797-1 MAC algorithm 1 (CBC-MAC): the last block of `data` (already padded)
/// encrypted in CBC.
pub fn cbc_mac(c: Cipher, key: &[u8], data: &[u8], iv: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let n = c.block_size();
    if data.is_empty() {
        return Err("the data is empty: pad it first".into());
    }
    let e = cipher(c, Mode::Cbc, true, key, iv, data)?;
    Ok(e[e.len() - n..].to_vec())
}

/// ISO/IEC 9797-1 MAC algorithm 3 with DES (the retail MAC): CBC with K over `data` (already
/// padded), then the last block decrypted with K' and encrypted with K again. `key` is K and K'
/// (16 bytes), or K, K' and K'' (24 bytes: K'' encrypts the last block).
pub fn retail_mac(key: &[u8], data: &[u8], iv: Option<&[u8]>) -> Result<Vec<u8>, String> {
    if key.len() != 16 && key.len() != 24 {
        return Err(format!(
            "a retail MAC key is 16 or 24 bytes, not {}",
            key.len()
        ));
    }
    let k1 = &key[..8];
    let k2 = &key[8..16];
    let k3 = if key.len() == 24 { &key[16..] } else { k1 };
    let mut last = cbc_mac(Cipher::Des, k1, data, iv)?;
    Keyed::new(Cipher::Des, k2)?.block(&mut last, false);
    Keyed::new(Cipher::Des, k3)?.block(&mut last, true);
    Ok(last)
}

/// CMAC (NIST SP 800-38B), with AES or TDES: the whole tag (16 or 8 bytes); a protocol that
/// keeps part of it truncates it.
pub fn cmac(c: Cipher, key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if c == Cipher::Des {
        return Err("CMAC is defined for AES and TDES, not DES".into());
    }
    let k = Keyed::new(c, key)?;
    let n = c.block_size();
    let rb = if n == 16 { 0x87 } else { 0x1B };
    let double = |b: &[u8]| -> Vec<u8> {
        let mut d: Vec<u8> = b
            .iter()
            .enumerate()
            .map(|(i, x)| (x << 1) | b.get(i + 1).map_or(0, |y| y >> 7))
            .collect();
        if b[0] & 0x80 != 0 {
            d[n - 1] ^= rb;
        }
        d
    };
    let mut l = vec![0u8; n];
    k.block(&mut l, true);
    let k1 = double(&l);
    let k2 = double(&k1);
    let full = !data.is_empty() && data.len().is_multiple_of(n);
    let blocks = if data.is_empty() {
        1
    } else {
        data.len().div_ceil(n)
    };
    let mut last = data[(blocks - 1) * n..].to_vec();
    if full {
        xor_into(&mut last, &k1);
    } else {
        last.push(0x80);
        last.resize(n, 0);
        xor_into(&mut last, &k2);
    }
    let mut x = vec![0u8; n];
    for b in data[..(blocks - 1) * n].chunks(n) {
        xor_into(&mut x, b);
        k.block(&mut x, true);
    }
    xor_into(&mut x, &last);
    k.block(&mut x, true);
    Ok(x)
}

/// A hash function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    pub fn parse(name: &str) -> Result<Hash, String> {
        match name.to_ascii_lowercase().replace('-', "").as_str() {
            "sha1" => Ok(Hash::Sha1),
            "sha224" => Ok(Hash::Sha224),
            "sha256" => Ok(Hash::Sha256),
            "sha384" => Ok(Hash::Sha384),
            "sha512" => Ok(Hash::Sha512),
            _ => Err(format!(
                "unknown hash \"{name}\": sha1, sha224, sha256, sha384 or sha512"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Hash::Sha1 => "SHA-1",
            Hash::Sha224 => "SHA-224",
            Hash::Sha256 => "SHA-256",
            Hash::Sha384 => "SHA-384",
            Hash::Sha512 => "SHA-512",
        }
    }

    fn block_size(self) -> usize {
        match self {
            Hash::Sha1 | Hash::Sha224 | Hash::Sha256 => 64,
            Hash::Sha384 | Hash::Sha512 => 128,
        }
    }
}

pub fn digest(h: Hash, data: &[u8]) -> Vec<u8> {
    match h {
        Hash::Sha1 => Sha1::digest(data).to_vec(),
        Hash::Sha224 => Sha224::digest(data).to_vec(),
        Hash::Sha256 => Sha256::digest(data).to_vec(),
        Hash::Sha384 => Sha384::digest(data).to_vec(),
        Hash::Sha512 => Sha512::digest(data).to_vec(),
    }
}

/// HMAC (RFC 2104).
pub fn hmac(h: Hash, key: &[u8], data: &[u8]) -> Vec<u8> {
    let n = h.block_size();
    let mut k = if key.len() > n {
        digest(h, key)
    } else {
        key.to_vec()
    };
    k.resize(n, 0);
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(data);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5C).collect();
    outer.extend_from_slice(&digest(h, &inner));
    digest(h, &outer)
}

/// `n` random bytes from the system's generator.
pub fn random(n: usize) -> Result<Vec<u8>, String> {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).map_err(|e| format!("no random bytes from the system: {e}"))?;
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::parse_hex;

    fn h(s: &str) -> Vec<u8> {
        parse_hex(s).ok().expect("hex")
    }

    #[test]
    fn aes_matches_fips_197_and_sp_800_38a() {
        // FIPS 197, appendix C.1.
        let key = h("000102030405060708090a0b0c0d0e0f");
        let ct = cipher(
            Cipher::Aes,
            Mode::Ecb,
            true,
            &key,
            None,
            &h("00112233445566778899aabbccddeeff"),
        );
        assert_eq!(ct.unwrap(), h("69c4e0d86a7b0430d8cdb78070b4c55a"));
        // SP 800-38A, F.2.1 and F.2.2 (CBC-AES128), first two blocks.
        let key = h("2b7e151628aed2a6abf7158809cf4f3c");
        let iv = h("000102030405060708090a0b0c0d0e0f");
        let pt = h("6bc1bee22e409f96e93d7e117393172a ae2d8a571e03ac9c9eb76fac45af8e51");
        let ct = h("7649abac8119b246cee98e9b12e9197d 5086cb9b507219ee95db113a917678b2");
        assert_eq!(
            cipher(Cipher::Aes, Mode::Cbc, true, &key, Some(&iv), &pt).unwrap(),
            ct
        );
        assert_eq!(
            cipher(Cipher::Aes, Mode::Cbc, false, &key, Some(&iv), &ct).unwrap(),
            pt
        );
    }

    #[test]
    fn des_and_tdes_encrypt_and_decrypt() {
        let key = h("133457799BBCDFF1");
        let ct = cipher(
            Cipher::Des,
            Mode::Ecb,
            true,
            &key,
            None,
            &h("0123456789ABCDEF"),
        )
        .unwrap();
        assert_eq!(ct, h("85E813540F0AB405"));
        // TDES with K1 = K2 (= K3) is DES.
        let k2 = [key.clone(), key.clone()].concat();
        let k3 = [key.clone(), key.clone(), key.clone()].concat();
        for k in [&k2, &k3] {
            let t = cipher(
                Cipher::Tdes,
                Mode::Ecb,
                true,
                k,
                None,
                &h("0123456789ABCDEF"),
            );
            assert_eq!(t.unwrap(), ct);
        }
        let back = cipher(Cipher::Des, Mode::Ecb, false, &key, None, &ct).unwrap();
        assert_eq!(back, h("0123456789ABCDEF"));
    }

    #[test]
    fn tdes_cbc_and_the_retail_mac_match_icao_9303_bac() {
        // ICAO Doc 9303 part 11, appendix D.3 (Basic Access Control), the IFD's side.
        let k_enc = h("AB94FDECF2674FDFB9B391F85D7F76F2");
        let k_mac = h("7962D9ECE03D1ACD4C76089DCE131543");
        let s = h("781723860C06C2264608F919887022120B795240CB7049B01C19B33E32804F0B");
        let e = cipher(Cipher::Tdes, Mode::Cbc, true, &k_enc, None, &s).unwrap();
        assert_eq!(
            e,
            h("72C29C2371CC9BDB65B779B8E8D37B29ECC154AA56A8799FAE2F498F76ED92F2")
        );
        let mut padded = e.clone();
        padded.push(0x80);
        padded.resize(40, 0);
        assert_eq!(
            retail_mac(&k_mac, &padded, None).unwrap(),
            h("5F1448EEA8AD90A7")
        );
    }

    #[test]
    fn cmac_matches_rfc_4493_and_sp_800_38b() {
        // RFC 4493, section 4 (AES-128).
        let key = h("2b7e151628aed2a6abf7158809cf4f3c");
        let m = h(
            "6bc1bee22e409f96e93d7e117393172a ae2d8a571e03ac9c9eb76fac45af8e51
                   30c81c46a35ce411e5fbc1191a0a52ef f69f2445df4f9b17ad2b417be66c3710",
        );
        for (len, tag) in [
            (0, "bb1d6929e95937287fa37d129b756746"),
            (16, "070a16b46b4d4144f79bdd9dd04a287c"),
            (40, "dfa66747de9ae63030ca32611497c827"),
            (64, "51f0bebf7e3b9d92fc49741779363cfe"),
        ] {
            assert_eq!(
                cmac(Cipher::Aes, &key, &m[..len]).unwrap(),
                h(tag),
                "{len} bytes"
            );
        }
        // SP 800-38B, appendix D.4 (three-key TDES).
        let key = h("8aa83bf8cbda1062 0bc1bf19fbb6cd58 bc313d4a371ca8b5");
        assert_eq!(
            cmac(Cipher::Tdes, &key, &[]).unwrap(),
            h("b7a688e122ffaf95")
        );
        assert_eq!(
            cmac(Cipher::Tdes, &key, &m[..8]).unwrap(),
            h("8e8f293136283797")
        );
    }

    #[test]
    fn hashes_and_hmac_match_their_standards() {
        for (hash, d) in [
            (Hash::Sha1, "a9993e364706816aba3e25717850c26c9cd0d89d"),
            (
                Hash::Sha224,
                "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7",
            ),
            (
                Hash::Sha256,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                Hash::Sha384,
                "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
                 8086072ba1e7cc2358baeca134c825a7",
            ),
            (
                Hash::Sha512,
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                 2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            ),
        ] {
            assert_eq!(digest(hash, b"abc"), h(d), "{hash:?}");
        }
        // RFC 2202 and RFC 4231, test case 1.
        let key = [0x0b; 20];
        assert_eq!(
            hmac(Hash::Sha1, &key, b"Hi There"),
            h("b617318655057264e28bc0b6fb378c8ef146be00")
        );
        assert_eq!(
            hmac(Hash::Sha256, &key, b"Hi There"),
            h("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
        );
    }

    #[test]
    fn mistakes_are_named() {
        let e = cipher(Cipher::Aes, Mode::Ecb, true, &[0; 15], None, &[0; 16]);
        assert_eq!(e.unwrap_err(), "an AES key is 16, 24 or 32 bytes, not 15");
        let e = cipher(Cipher::Des, Mode::Cbc, true, &[0; 8], None, &[0; 7]);
        assert!(e
            .unwrap_err()
            .contains("not a multiple of the 8-byte block"));
        let e = cipher(
            Cipher::Des,
            Mode::Cbc,
            true,
            &[0; 8],
            Some(&[0; 16]),
            &[0; 8],
        );
        assert_eq!(e.unwrap_err(), "the IV is 16 bytes, not 8");
        assert!(cmac(Cipher::Des, &[0; 8], &[]).is_err());
        assert_eq!(random(12).unwrap().len(), 12);
        assert!(Cipher::parse("rc4").is_err());
        assert!(Hash::parse("md5").is_err());
    }
}
