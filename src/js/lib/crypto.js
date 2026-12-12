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
  const most = mode === "cbc" ? 2 : 1;
  if (rest.length > most) {
    throw new TypeError(`${name}.${mode} takes ${mode === "cbc" ? "(key, iv, data) or (key, data)" : "(key, data)"}: ${rest.length + 1} arguments given`);
  }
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

// ---------------------------------------------------------------- RSA and elliptic curves

// The parts `names` of `key` (bytes, or the curve's name), and those of `optional` it has.
function parts(what, key, names, optional = []) {
  if (key === null || typeof key !== "object" || key instanceof Uint8Array || Array.isArray(key)) {
    throw new TypeError(`${what}: the key is an object with ${names.join(", ")}`);
  }
  const out = {};
  for (const n of [...names, ...optional]) {
    const v = key[n];
    if (v === undefined || v === null) {
      if (names.includes(n)) throw new TypeError(`${what}: the key has no ${n}`);
      continue;
    }
    out[n] = n === "curve" ? String(v) : bytes(v);
  }
  return out;
}

// The options of `what`, each of `allowed`; an unknown one is an error, not a silent default.
function options(what, given, allowed) {
  if (given === undefined || given === null) return {};
  if (typeof given !== "object") throw new TypeError(`${what}: the options are an object`);
  const out = {};
  for (const [k, v] of Object.entries(given)) {
    if (!allowed.includes(k)) throw new TypeError(`${what}: unknown option ${k} (${allowed.join(", ")})`);
    if (v !== undefined && v !== null) out[k] = k === "label" ? bytes(v) : v;
  }
  return out;
}

/**
 * RSA. Keys are objects of bytes: public `{ n, e }`, private `{ n, e, d, p, q, dp, dq, qinv }`.
 * sign and verify: PKCS#1 v1.5 (`scheme: "pkcs1"`, the default) or PSS, SHA-256 unless `hash`.
 */
export const rsa = {
  /** A new key pair: `bits` from 1024 to 8192, `e` 65537 unless given. */
  generate: (bits = 2048, e = 65537) => native.pk("rsa.generate", { bits, e }),
  /** `data` ^ e mod n, the raw operation (EMV's certificates): `data` is a number below n. */
  public: (key, data) => native.pk("rsa.public", { ...parts("rsa.public", key, ["n", "e"]), data: bytes(data) }),
  /** `data` ^ d mod n, the raw operation. */
  private: (key, data) => native.pk("rsa.private", { ...parts("rsa.private", key, ["n", "d"]), data: bytes(data) }),
  /** A signature of `data`; options: scheme ("pkcs1", "pss"), hash, hashed (data is the hash), salt (PSS, bytes). */
  sign(key, data, opts) {
    const o = options("rsa.sign", opts, ["scheme", "hash", "hashed", "salt"]);
    return native.pk("rsa.sign", { ...parts("rsa.sign", key, ["n", "e", "d"], ["p", "q"]), data: bytes(data), ...o });
  },
  /** Whether `signature` signs `data` (the same options as sign; PSS finds the salt's length unless given). */
  verify(key, data, signature, opts) {
    const o = options("rsa.verify", opts, ["scheme", "hash", "hashed", "salt"]);
    const k = parts("rsa.verify", key, ["n", "e"]);
    return native.pk("rsa.verify", { ...k, data: bytes(data), signature: bytes(signature), ...o });
  },
  /** OAEP; options: hash (SHA-256 unless given, for the label and MGF1), label. */
  encrypt(key, data, opts) {
    const o = options("rsa.encrypt", opts, ["hash", "label"]);
    return native.pk("rsa.encrypt", { ...parts("rsa.encrypt", key, ["n", "e"]), data: bytes(data), ...o });
  },
  decrypt(key, data, opts) {
    const o = options("rsa.decrypt", opts, ["hash", "label"]);
    return native.pk("rsa.decrypt", { ...parts("rsa.decrypt", key, ["n", "e", "d"], ["p", "q"]), data: bytes(data), ...o });
  },
  /** A public key from its SubjectPublicKeyInfo (DER). */
  fromSpki: (der) => native.pk("rsa.fromSpki", { der: bytes(der) }),
  toSpki: (key) => native.pk("rsa.toSpki", parts("rsa.toSpki", key, ["n", "e"])),
  /** A private key from PKCS#8 (DER, not encrypted). */
  fromPkcs8: (der) => native.pk("rsa.fromPkcs8", { der: bytes(der) }),
  toPkcs8: (key) => native.pk("rsa.toPkcs8", parts("rsa.toPkcs8", key, ["n", "e", "d"], ["p", "q"])),
};

/**
 * Elliptic curves: P-256, P-384, P-521, brainpoolP256r1, brainpoolP384r1. Keys are
 * `{ curve, d, Q }`: d the private scalar, Q the public point (SEC1, 04 x y). Points are SEC1
 * bytes, compressed (02 or 03 x) or not.
 */
export const ec = {
  curves: Object.freeze(["P-256", "P-384", "P-521", "brainpoolP256r1", "brainpoolP384r1"]),
  /** A new key pair on `curve`. */
  generate: (curve) => native.pk("ec.generate", { curve: String(curve) }),
  /** Q of a private key `{ curve, d }`; option compressed. */
  public(key, opts) {
    const o = options("ec.public", opts, ["compressed"]);
    return native.pk("ec.public", { ...parts("ec.public", key, ["curve", "d"]), ...o });
  },
  /** The shared secret of ECDH (the x coordinate) between `key` and the other party's Q (or key). */
  ecdh(key, other) {
    const Q = other !== null && typeof other === "object" && !(other instanceof Uint8Array) && !Array.isArray(other) ? other.Q : other;
    if (Q === undefined || Q === null) throw new TypeError("ec.ecdh: the other party's Q is missing");
    return native.pk("ec.ecdh", { ...parts("ec.ecdh", key, ["curve", "d"]), Q: bytes(Q) });
  },
  /**
   * An ECDSA signature of `data`, r and s (format "raw", the default) or DER; options: hash (the
   * curve's size unless given: SHA-256, SHA-384, SHA-512 for P-521), hashed (data is the hash), format.
   */
  sign(key, data, opts) {
    const o = options("ec.sign", opts, ["hash", "hashed", "format"]);
    return native.pk("ec.sign", { ...parts("ec.sign", key, ["curve", "d"]), data: bytes(data), ...o });
  },
  /** Whether `signature` signs `data` (the same options as sign). */
  verify(key, data, signature, opts) {
    const o = options("ec.verify", opts, ["hash", "hashed", "format"]);
    const k = parts("ec.verify", key, ["curve", "Q"]);
    return native.pk("ec.verify", { ...k, data: bytes(data), signature: bytes(signature), ...o });
  },
  /** k × P, or k × G without P (PACE's mappings, a protocol's own derivations). */
  mul: (curve, k, P) => native.pk("ec.mul", { curve: String(curve), k: bytes(k), P: P === undefined || P === null ? undefined : bytes(P) }),
  /** P + Q. */
  add: (curve, P, Q) => native.pk("ec.add", { curve: String(curve), P: bytes(P), Q: bytes(Q) }),
  /** The point `P` checked and written again, uncompressed or (option compressed) compressed. */
  point(curve, P, opts) {
    const o = options("ec.point", opts, ["compressed"]);
    return native.pk("ec.point", { curve: String(curve), P: bytes(P), ...o });
  },
  /** The curve's order n. */
  order: (curve) => native.pk("ec.order", { curve: String(curve) }),
  /** A public key `{ curve, Q }` from its SubjectPublicKeyInfo (DER). */
  fromSpki: (der) => native.pk("ec.fromSpki", { der: bytes(der) }),
  toSpki: (key) => native.pk("ec.toSpki", parts("ec.toSpki", key, ["curve", "Q"])),
  /** A private key `{ curve, d, Q }` from PKCS#8 (DER, not encrypted). */
  fromPkcs8: (der) => native.pk("ec.fromPkcs8", { der: bytes(der) }),
  toPkcs8: (key) => native.pk("ec.toPkcs8", parts("ec.toPkcs8", key, ["curve", "d"])),
};
