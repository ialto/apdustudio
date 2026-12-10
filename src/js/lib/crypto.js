// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

// The "apdustudio/crypto" module: cryptographic primitives. Session keys, derivations and
// secure channels are the libraries' work. See docs/js-api.md.

import * as native from "apdustudio:native";
import { bytes, concat } from "apdustudio";

/** `n` random bytes, from the system's generator. */
export function random(n) {
  return native.random(n);
}

function blockCipher(name) {
  const mode = (m) => ({
    /** Encrypts `data`, a whole number of blocks (pad it first). */
    encrypt: (key, ...rest) => run(name, m, true, key, rest),
    /** Decrypts `data`, a whole number of blocks. */
    decrypt: (key, ...rest) => run(name, m, false, key, rest),
  });
  return { ecb: mode("ecb"), cbc: mode("cbc") };
}

// ECB: (key, data). CBC: (key, iv, data), or (key, data) with a zero IV.
function run(name, mode, encrypt, key, rest) {
  let iv = null;
  let data;
  if (mode === "cbc" && rest.length >= 2) [iv, data] = rest;
  else [data] = rest;
  if (data === undefined) throw new TypeError(`${name}.${mode}: data is missing`);
  return native.cipher(name, mode, encrypt, bytes(key), iv === null || iv === undefined ? null : bytes(iv), bytes(data));
}

/** DES, 8-byte keys: des.ecb.encrypt(key, data), des.cbc.decrypt(key, iv, data). */
export const des = blockCipher("des");
/** TDES (EDE), 16-byte (two keys) or 24-byte (three keys) keys. */
export const tdes = blockCipher("tdes");
/** AES, 16, 24 or 32-byte keys. */
export const aes = blockCipher("aes");

/** Padding: ISO/IEC 9797-1 methods 1 and 2, PKCS#7, and their removal. */
export const pad = {
  /** Method 1: zeros up to a whole block (none after a whole block; a block of zeros for empty data). */
  iso9797m1(data, block = 8) {
    const d = bytes(data);
    const n = d.length === 0 ? block : (block - (d.length % block)) % block;
    return concat(d, new Uint8Array(n));
  },
  /** Method 2 (ISO/IEC 7816-4): 80, then zeros up to a whole block. */
  iso9797m2(data, block = 8) {
    const d = bytes(data);
    const n = (block - ((d.length + 1) % block)) % block;
    return concat(d, Uint8Array.of(0x80), new Uint8Array(n));
  },
  /** PKCS#7: n bytes of value n, from 1 to the block's size. */
  pkcs7(data, block = 16) {
    const d = bytes(data);
    const n = block - (d.length % block);
    return concat(d, new Uint8Array(n).fill(n));
  },
};

/** The padding's removal: unpad.iso9797m2(data), unpad.pkcs7(data). */
export const unpad = {
  iso9797m2(data) {
    const d = bytes(data);
    let i = d.length - 1;
    while (i >= 0 && d[i] === 0) i--;
    if (i < 0 || d[i] !== 0x80) throw new RangeError("no ISO/IEC 9797-1 method 2 padding (80 00 ...)");
    return d.slice(0, i);
  },
  pkcs7(data) {
    const d = bytes(data);
    const n = d[d.length - 1];
    if (!n || n > d.length || !d.subarray(d.length - n).every((x) => x === n)) throw new RangeError("no PKCS#7 padding");
    return d.slice(0, d.length - n);
  },
};

/** CMAC (NIST SP 800-38B): cmac.aes(key, data), cmac.tdes(key, data); 16 or 8 bytes. */
export const cmac = {
  aes: (key, data) => native.cmac("aes", bytes(key), bytes(data)),
  tdes: (key, data) => native.cmac("tdes", bytes(key), bytes(data)),
};

/**
 * ISO/IEC 9797-1 MACs over data already padded (pad.iso9797m2 first).
 * mac.alg1(cipher, key, data, iv?): CBC-MAC, the last block. mac.alg3(key, data, iv?): the
 * retail MAC, DES then TDES on the last block, with a 16 or 24-byte key.
 */
export const mac = {
  alg1: (cipher, key, data, iv) => native.cbcMac(cipher, bytes(key), bytes(data), iv === undefined ? null : bytes(iv)),
  alg3: (key, data, iv) => native.retailMac(bytes(key), bytes(data), iv === undefined ? null : bytes(iv)),
};

function hasher(name) {
  return (data) => native.digest(name, bytes(data));
}

/** Hashes: sha256(data). */
export const sha1 = hasher("sha1");
export const sha224 = hasher("sha224");
export const sha256 = hasher("sha256");
export const sha384 = hasher("sha384");
export const sha512 = hasher("sha512");

/** HMAC (RFC 2104): hmac("sha256", key, data). */
export function hmac(hash, key, data) {
  return native.hmac(hash, bytes(key), bytes(data));
}
