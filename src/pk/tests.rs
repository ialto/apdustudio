// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

use super::*;

include!("fixtures.rs");

fn h(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

fn b(v: &[u8]) -> Arg {
    Arg::Bytes(v.to_vec())
}

fn t(s: &str) -> Arg {
    Arg::Text(s.into())
}

fn args(pairs: Vec<(&str, Arg)>) -> Args {
    pairs
        .into_iter()
        .fold(Args::default(), |a, (n, v)| a.with(n, v))
}

fn run(op: &str, pairs: Vec<(&str, Arg)>) -> Result<Out, String> {
    call(op, &args(pairs))
}

fn bytes(o: Result<Out, String>) -> Vec<u8> {
    match o {
        Ok(Out::Bytes(b)) => b,
        other => panic!("bytes expected: {other:?}"),
    }
}

fn yes(o: Result<Out, String>) -> bool {
    match o {
        Ok(Out::Bool(b)) => b,
        other => panic!("a boolean expected: {other:?}"),
    }
}

fn key(o: Result<Out, String>) -> HashMap<&'static str, Part> {
    match o {
        Ok(Out::Key(parts)) => parts.into_iter().collect(),
        other => panic!("a key expected: {other:?}"),
    }
}

fn part(k: &HashMap<&'static str, Part>, name: &str) -> Vec<u8> {
    match k.get(name) {
        Some(Part::Bytes(b)) => b.clone(),
        other => panic!("{name}: {other:?}"),
    }
}

/// A key's parts as arguments.
fn with_key<'a>(
    k: &'a HashMap<&'static str, Part>,
    mut pairs: Vec<(&'a str, Arg)>,
) -> Vec<(&'a str, Arg)> {
    for (name, p) in k {
        pairs.push((
            name,
            match p {
                Part::Bytes(b) => Arg::Bytes(b.clone()),
                Part::Text(t) => Arg::Text(t.clone()),
            },
        ));
    }
    pairs
}

#[test]
fn rsa_reads_openssl_keys_and_agrees_with_its_signatures_and_ciphertexts() {
    let k = key(run("rsa.fromPkcs8", vec![("der", b(&h(RSA_P8)))]));
    let n = part(&k, "n");
    assert_eq!(n.len(), 128);
    assert_eq!(part(&k, "e"), [0x01, 0x00, 0x01]);
    for p in ["d", "p", "q", "dp", "dq", "qinv"] {
        assert!(k.contains_key(p), "{p}");
    }
    let public = key(run("rsa.fromSpki", vec![("der", b(&h(RSA_SPKI)))]));
    assert_eq!(part(&public, "n"), n);
    assert_eq!(
        bytes(run("rsa.toSpki", with_key(&public, vec![]))),
        h(RSA_SPKI)
    );
    let again = bytes(run("rsa.toPkcs8", with_key(&k, vec![])));
    assert_eq!(
        part(&key(run("rsa.fromPkcs8", vec![("der", b(&again))])), "d"),
        part(&k, "d")
    );

    let msg = b"sample".to_vec();
    let verify = |scheme: &str, sig: &[u8], salt: Option<f64>, data: &[u8]| {
        let mut a = vec![
            ("scheme", t(scheme)),
            ("hash", t("sha256")),
            ("data", b(data)),
            ("signature", b(sig)),
        ];
        if let Some(s) = salt {
            a.push(("salt", Arg::Number(s)));
        }
        yes(run("rsa.verify", with_key(&public, a)))
    };
    assert!(verify("pkcs1", &h(RSA_PKCS1_SIG), None, &msg));
    assert!(!verify("pkcs1", &h(RSA_PKCS1_SIG), None, b"Sample"));
    assert!(verify("pss", &h(RSA_PSS_SIG), None, &msg));
    assert!(verify("pss", &h(RSA_PSS_SIG), Some(32.0), &msg));
    assert!(!verify("pss", &h(RSA_PSS_SIG), Some(20.0), &msg));

    // PKCS#1 v1.5 is deterministic: the same signature as OpenSSL's.
    let sig = bytes(run(
        "rsa.sign",
        with_key(
            &k,
            vec![
                ("scheme", t("pkcs1")),
                ("hash", t("sha256")),
                ("data", b(&msg)),
            ],
        ),
    ));
    assert_eq!(sig, h(RSA_PKCS1_SIG));
    // The hash given instead of the data.
    let digest = crypto::digest(Hash::Sha256, &msg);
    let sig = bytes(run(
        "rsa.sign",
        with_key(
            &k,
            vec![
                ("scheme", t("pkcs1")),
                ("hash", t("sha256")),
                ("data", b(&digest)),
                ("hashed", Arg::Bool(true)),
            ],
        ),
    ));
    assert_eq!(sig, h(RSA_PKCS1_SIG));
    let pss = bytes(run(
        "rsa.sign",
        with_key(
            &k,
            vec![
                ("scheme", t("pss")),
                ("hash", t("sha256")),
                ("data", b(&msg)),
            ],
        ),
    ));
    assert!(verify("pss", &pss, Some(32.0), &msg));

    let clear = bytes(run(
        "rsa.decrypt",
        with_key(&k, vec![("hash", t("sha256")), ("data", b(&h(RSA_OAEP)))]),
    ));
    assert_eq!(clear, msg);
    let sealed = bytes(run(
        "rsa.encrypt",
        with_key(&public, vec![("data", b(b"a secret"))]),
    ));
    assert_eq!(
        bytes(run("rsa.decrypt", with_key(&k, vec![("data", b(&sealed))]))),
        b"a secret"
    );

    // The raw operations, both ways.
    let n_e = |x: &str, data: &[u8]| {
        vec![
            ("n", b(&n)),
            (if x == "e" { "e" } else { "d" }, b(&part(&k, x))),
            ("data", b(data)),
        ]
    };
    assert_eq!(bytes(run("rsa.public", n_e("e", &h(RAW_OUT)))), h(RAW_IN));
    assert_eq!(bytes(run("rsa.private", n_e("d", &h(RAW_IN)))), h(RAW_OUT));
    let too_big = run("rsa.public", n_e("e", &[0xFF; 128])).unwrap_err();
    assert!(too_big.contains("not below the modulus"), "{too_big}");
}

#[test]
fn rsa_raw_takes_any_key_emv_uses() {
    // n = 3233 = 61 x 53, e = 17, d = 2753: the textbook key, far below any size limit.
    let n = [0x0C, 0xA1];
    let m = [0x00, 0x41];
    let c = bytes(run(
        "rsa.public",
        vec![("n", b(&n)), ("e", b(&[17])), ("data", b(&m))],
    ));
    assert_eq!(c, [0x0A, 0xE6]); // 65^17 mod 3233 = 2790
    let back = bytes(run(
        "rsa.private",
        vec![("n", b(&n)), ("d", b(&[0x0A, 0xC1])), ("data", b(&c))],
    ));
    assert_eq!(back, m);
    let even = run(
        "rsa.public",
        vec![("n", b(&[0x0C, 0xA2])), ("e", b(&[3])), ("data", b(&[1]))],
    );
    assert!(even.unwrap_err().contains("odd"));
    let huge = [vec![0xFF; 2049], vec![1]].concat();
    let e = run(
        "rsa.public",
        vec![("n", b(&huge)), ("e", b(&[3])), ("data", b(&[1]))],
    );
    assert!(e.unwrap_err().contains("at most 16384 bits"));
    let e = run(
        "rsa.private",
        vec![("n", b(&n)), ("d", b(&[1, 0, 0])), ("data", b(&[1]))],
    );
    assert!(e.unwrap_err().contains("longer than the modulus"));
}

struct Openssl {
    curve: &'static str,
    a_p8: &'static str,
    b_spki: &'static str,
    sig: &'static str,
    ecdh: &'static str,
}

const OPENSSL: [Openssl; 3] = [
    Openssl {
        curve: "brainpoolP256r1",
        a_p8: BP256_A_P8,
        b_spki: BP256_B_SPKI,
        sig: BP256_SIG,
        ecdh: BP256_ECDH,
    },
    Openssl {
        curve: "P-256",
        a_p8: P256_A_P8,
        b_spki: P256_B_SPKI,
        sig: P256_SIG,
        ecdh: P256_ECDH,
    },
    Openssl {
        curve: "P-384",
        a_p8: P384_A_P8,
        b_spki: P384_B_SPKI,
        sig: P384_SIG,
        ecdh: P384_ECDH,
    },
];

#[test]
fn curves_read_openssl_keys_and_agree_with_its_signatures_and_secrets() {
    for o in &OPENSSL {
        let a = key(run("ec.fromPkcs8", vec![("der", b(&h(o.a_p8)))]));
        assert_eq!(
            a.get("curve"),
            Some(&Part::Text(o.curve.into())),
            "{}",
            o.curve
        );
        let bk = key(run("ec.fromSpki", vec![("der", b(&h(o.b_spki)))]));
        assert_eq!(bk.get("curve"), Some(&Part::Text(o.curve.into())));
        let c = || ("curve", t(o.curve));
        let (d, q, qb) = (part(&a, "d"), part(&a, "Q"), part(&bk, "Q"));
        assert_eq!(q[0], 0x04);

        assert_eq!(
            bytes(run("ec.ecdh", vec![c(), ("d", b(&d)), ("Q", b(&qb))])),
            h(o.ecdh),
            "{}",
            o.curve
        );
        let verify = |sig: &[u8], data: &[u8], format: &str| {
            yes(run(
                "ec.verify",
                vec![
                    c(),
                    ("Q", b(&q)),
                    ("hash", t("sha256")),
                    ("data", b(data)),
                    ("signature", b(sig)),
                    ("format", t(format)),
                ],
            ))
        };
        assert!(verify(&h(o.sig), b"sample", "der"), "{}", o.curve);
        assert!(!verify(&h(o.sig), b"Sample", "der"));
        for format in ["raw", "der"] {
            let sig = bytes(run(
                "ec.sign",
                vec![
                    c(),
                    ("d", b(&d)),
                    ("hash", t("sha256")),
                    ("data", b(b"sample")),
                    ("format", t(format)),
                ],
            ));
            if format == "raw" {
                assert_eq!(sig.len(), 2 * (q.len() - 1) / 2);
            }
            assert!(verify(&sig, b"sample", format), "{} {format}", o.curve);
        }

        assert_eq!(bytes(run("ec.public", vec![c(), ("d", b(&d))])), q);
        assert_eq!(bytes(run("ec.mul", vec![c(), ("k", b(&d))])), q);
        let doubled = bytes(run("ec.add", vec![c(), ("P", b(&q)), ("Q", b(&q))]));
        assert_eq!(
            bytes(run("ec.mul", vec![c(), ("k", b(&[2])), ("P", b(&q))])),
            doubled
        );
        let compressed = bytes(run(
            "ec.point",
            vec![c(), ("P", b(&q)), ("compressed", Arg::Bool(true))],
        ));
        assert_eq!(compressed.len(), 1 + (q.len() - 1) / 2);
        assert_eq!(bytes(run("ec.point", vec![c(), ("P", b(&compressed))])), q);

        assert_eq!(
            bytes(run("ec.toSpki", vec![c(), ("Q", b(&qb))])),
            h(o.b_spki)
        );
        let p8 = bytes(run("ec.toPkcs8", vec![c(), ("d", b(&d))]));
        assert_eq!(
            part(&key(run("ec.fromPkcs8", vec![("der", b(&p8))])), "d"),
            d
        );
    }
}

#[test]
fn every_curve_makes_keys_signs_and_agrees_on_a_secret() {
    for curve in Curve::ALL {
        let c = || ("curve", t(curve.name()));
        let a = key(run("ec.generate", vec![c()]));
        let bk = key(run("ec.generate", vec![c()]));
        let ab = bytes(run(
            "ec.ecdh",
            vec![c(), ("d", b(&part(&a, "d"))), ("Q", b(&part(&bk, "Q")))],
        ));
        let ba = bytes(run(
            "ec.ecdh",
            vec![c(), ("d", b(&part(&bk, "d"))), ("Q", b(&part(&a, "Q")))],
        ));
        assert_eq!(ab, ba, "{}", curve.name());
        let sig = bytes(run(
            "ec.sign",
            vec![
                c(),
                ("d", b(&part(&a, "d"))),
                ("hash", t("sha384")),
                ("data", b(b"x")),
            ],
        ));
        assert!(yes(run(
            "ec.verify",
            vec![
                c(),
                ("Q", b(&part(&a, "Q"))),
                ("hash", t("sha384")),
                ("data", b(b"x")),
                ("signature", b(&sig)),
            ],
        )));
        let order = bytes(run("ec.order", vec![c()]));
        let beyond = run("ec.mul", vec![c(), ("k", b(&order))]).unwrap_err();
        assert!(beyond.contains("not below the order"), "{beyond}");
    }
}

#[test]
fn ecdsa_signs_as_rfc_6979_says() {
    // RFC 6979, A.2.5: P-256, SHA-256, the message "sample".
    let d = h("C9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721");
    let sig = bytes(run(
        "ec.sign",
        vec![
            ("curve", t("P-256")),
            ("d", b(&d)),
            ("hash", t("sha256")),
            ("data", b(b"sample")),
        ],
    ));
    assert_eq!(
        sig,
        h(
            "EFD48B2AACB6A8FD1140DD9CD45E81D69D2C877B56AAF991C34D0EA84EAF3716\
           F7CB1C942D657C41D436C7A1B6E29F65F3E900DBB9AFF4064DC4AB2F843ACDA8"
        )
    );
    let q = bytes(run("ec.public", vec![("curve", t("P-256")), ("d", b(&d))]));
    assert_eq!(
        q,
        h(
            "04 60FED4BA255A9D31C961EB74C6356D68C049B8923B61FA6CE669622E60F29FB6\
              7903FE1008B8BC99A41AE9E95628BC64F2F1B20C2D7E9F5177A3C294D4462299"
        )
    );
}

#[test]
fn errors_say_what_is_wrong() {
    let e = run("ec.generate", vec![("curve", t("P-999"))]).unwrap_err();
    assert!(e.contains("unknown curve \"P-999\""), "{e}");
    let e = run(
        "ec.mul",
        vec![
            ("curve", t("P-256")),
            ("k", b(&[1])),
            ("P", b(&[0x04, 1, 2])),
        ],
    )
    .unwrap_err();
    assert!(e.contains("is not a point of P-256"), "{e}");
    let e = run(
        "ec.sign",
        vec![
            ("curve", t("P-256")),
            ("d", b(&[1])),
            ("hash", t("sha256")),
            ("data", b(&[1, 2])),
            ("hashed", Arg::Bool(true)),
        ],
    )
    .unwrap_err();
    assert!(e.contains("a SHA-256 hash is 32 bytes, not 2"), "{e}");
    let e = run("ec.fromSpki", vec![("der", b(&[0x30, 0x00]))]).unwrap_err();
    assert!(
        e.contains("not an elliptic curve public key in SPKI"),
        "{e}"
    );
    let e = run("rsa.sign", vec![("scheme", t("x9.31"))]).unwrap_err();
    assert!(
        e.contains("unknown signature scheme x9.31: pkcs1 or pss"),
        "{e}"
    );
}

#[test]
fn rsa_makes_keys_that_sign_and_go_through_pkcs8() {
    let k = key(run("rsa.generate", vec![("bits", Arg::Number(1024.0))]));
    assert_eq!(part(&k, "n").len(), 128);
    assert_eq!(part(&k, "e"), [0x01, 0x00, 0x01]);
    let sig = bytes(run(
        "rsa.sign",
        with_key(
            &k,
            vec![("scheme", t("pss")), ("hash", t("sha1")), ("data", b(b"x"))],
        ),
    ));
    let public = vec![("n", b(&part(&k, "n"))), ("e", b(&part(&k, "e")))];
    let mut a = public.clone();
    a.extend([
        ("scheme", t("pss")),
        ("hash", t("sha1")),
        ("data", b(b"x")),
        ("signature", b(&sig)),
    ]);
    assert!(yes(run("rsa.verify", a)));
    // Without p and q, they are found again from n, e and d.
    let bare = vec![
        ("n", b(&part(&k, "n"))),
        ("e", b(&part(&k, "e"))),
        ("d", b(&part(&k, "d"))),
    ];
    let p8 = bytes(run("rsa.toPkcs8", bare));
    assert_eq!(
        part(&key(run("rsa.fromPkcs8", vec![("der", b(&p8))])), "d"),
        part(&k, "d")
    );
    let e = run("rsa.generate", vec![("bits", Arg::Number(1000.0))]).unwrap_err();
    assert!(e.contains("multiple of 8"), "{e}");
    // An exponent that isn't a whole odd number: the search for primes would never end.
    for e in [f64::NAN, f64::INFINITY, 3.5, 4.0, 1.0] {
        let why = run(
            "rsa.generate",
            vec![("bits", Arg::Number(1024.0)), ("e", Arg::Number(e))],
        )
        .unwrap_err();
        assert!(why.contains("e is an odd number"), "{e}: {why}");
    }
}

#[test]
fn defaults_are_pkcs1_sha_256_and_the_curve_s_own_hash() {
    let k = key(run("rsa.fromPkcs8", vec![("der", b(&h(RSA_P8)))]));
    let sig = bytes(run("rsa.sign", with_key(&k, vec![("data", b(b"sample"))])));
    assert_eq!(sig, h(RSA_PKCS1_SIG));
    // P-384 hashes with SHA-384 unless told otherwise.
    let a = key(run("ec.fromPkcs8", vec![("der", b(&h(P384_A_P8)))]));
    let sig = bytes(run("ec.sign", with_key(&a, vec![("data", b(b"x"))])));
    let check = |hash: &str| {
        yes(run(
            "ec.verify",
            with_key(
                &a,
                vec![("hash", t(hash)), ("data", b(b"x")), ("signature", b(&sig))],
            ),
        ))
    };
    assert!(check("sha384"));
    assert!(!check("sha256"));
}
