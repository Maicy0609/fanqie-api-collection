//! ECDH (secp256r1) chapter-content key exchange.
//!
//! Reverse-engineered from the Fanqie Android app 7.4.7.32
//! (`com/bytedance/novel/encrypt/ecdh/ECDH`, `fc1/b` in that build; see
//! Maicy0609/fanqie-apk `ecdh-content-findings.md`). The app picks this
//! route over classic DH when the server-pushed setting
//! `novel_encrypt_config.advanced` (`EncryptSetting.useECDH`) is true and
//! signals it with the `advanced=1` query parameter on
//! `api/novel/book/reader/content/v1`.
//!
//! Wire format mirrors the DH route: the client public key travels in the
//! `y` header as `base64(iv + AES-128-CBC-PKCS7(pubkey, dh_aes_token, iv))`,
//! except the public key is the 65-byte uncompressed SEC1 point
//! `04 || X || Y` instead of a DH `BigInteger`. The server answers with
//! header `c: 1` and its own uncompressed point (plain base64) in `y`;
//! the content is `base64(iv16 || AES-256-CBC-PKCS7(plaintext))` keyed by
//! the 32-byte ECDH shared secret (leading-zero handling identical to the
//! DH route in `dh.rs`).
//!
//! P-256 arithmetic is implemented on `num-bigint` (already a dependency
//! for DH/CM) to avoid a new crypto dependency for one curve. Affine
//! double-and-add is not constant-time; the private key is ephemeral per
//! request and the peer point is validated on-curve before use, matching
//! the threat model of the existing DH path.

use base64::Engine as _;
use num_bigint::{BigInt, BigUint, Sign};
use num_traits::Zero;
use once_cell::sync::OnceCell;
use rand::Rng;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

fn p256_p() -> &'static BigUint {
    static P: OnceCell<BigUint> = OnceCell::new();
    P.get_or_init(|| {
        BigUint::parse_bytes(
            b"ffffffff00000001000000000000000000000000ffffffffffffffffffffffff",
            16,
        )
        .expect("p256 prime")
    })
}

fn p256_b() -> &'static BigUint {
    static B: OnceCell<BigUint> = OnceCell::new();
    B.get_or_init(|| {
        BigUint::parse_bytes(
            b"5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b",
            16,
        )
        .expect("p256 b")
    })
}

fn p256_n() -> &'static BigUint {
    static N: OnceCell<BigUint> = OnceCell::new();
    N.get_or_init(|| {
        BigUint::parse_bytes(
            b"ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
            16,
        )
        .expect("p256 order")
    })
}

fn generator() -> (BigUint, BigUint) {
    (
        BigUint::parse_bytes(
            b"6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
            16,
        )
        .expect("p256 gx"),
        BigUint::parse_bytes(
            b"4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
            16,
        )
        .expect("p256 gy"),
    )
}

type Point = Option<(BigUint, BigUint)>; // None = infinity

fn mod_norm(v: &BigInt) -> BigUint {
    let p = BigInt::from_biguint(Sign::Plus, p256_p().clone());
    let r = v % &p;
    let r = if r.sign() == Sign::Minus { r + &p } else { r };
    r.to_biguint().expect("normalized residue is non-negative")
}

fn mod_inv(v: &BigUint) -> BigUint {
    // Fermat: v^(p-2) mod p (p is prime, v != 0 for valid points).
    v.modpow(&(p256_p() - BigUint::from(2u32)), p256_p())
}

fn point_add(p1: &Point, p2: &Point) -> Point {
    let (x1, y1) = match p1 {
        None => return p2.clone(),
        Some(pt) => pt,
    };
    let (x2, y2) = match p2 {
        None => return p1.clone(),
        Some(pt) => pt,
    };
    let p = p256_p();
    let lambda = if x1 == x2 {
        if (y1 + y2) % p == BigUint::zero() {
            return None;
        }
        // lambda = (3*x1^2 - 3) / (2*y1), a = -3 for P-256.
        let num = mod_norm(
            &(BigInt::from_biguint(Sign::Plus, BigUint::from(3u32) * x1 * x1) - BigInt::from(3)),
        );
        &num * &mod_inv(&((BigUint::from(2u32) * y1) % p)) % p
    } else {
        let num = mod_norm(
            &(BigInt::from_biguint(Sign::Plus, y2.clone())
                - BigInt::from_biguint(Sign::Plus, y1.clone())),
        );
        let den = mod_norm(
            &(BigInt::from_biguint(Sign::Plus, x2.clone())
                - BigInt::from_biguint(Sign::Plus, x1.clone())),
        );
        &num * &mod_inv(&den) % p
    };
    let x3 = mod_norm(
        &(BigInt::from_biguint(Sign::Plus, &lambda * &lambda)
            - BigInt::from_biguint(Sign::Plus, x1.clone())
            - BigInt::from_biguint(Sign::Plus, x2.clone())),
    );
    let y3 = mod_norm(
        &(BigInt::from_biguint(
            Sign::Plus,
            &lambda
                * &mod_norm(
                    &(BigInt::from_biguint(Sign::Plus, x1.clone())
                        - BigInt::from_biguint(Sign::Plus, x3.clone())),
                ),
        ) - BigInt::from_biguint(Sign::Plus, y1.clone())),
    );
    Some((x3, y3))
}

fn scalar_mul(k: &BigUint, point: &(BigUint, BigUint)) -> Point {
    let mut result: Point = None;
    let mut addend: Point = Some(point.clone());
    let bits = k.bits();
    for i in 0..bits {
        if k.bit(i) {
            result = point_add(&result, &addend);
        }
        addend = point_add(&addend, &addend);
    }
    result
}

fn on_curve(x: &BigUint, y: &BigUint) -> bool {
    let p = p256_p();
    if x >= p || y >= p {
        return false;
    }
    // y^2 == x^3 - 3x + b (mod p)
    let lhs = (y * y) % p;
    let rhs = mod_norm(
        &(BigInt::from_biguint(Sign::Plus, (x * x % p) * x % p)
            - BigInt::from_biguint(Sign::Plus, BigUint::from(3u32) * x)
            + BigInt::from_biguint(Sign::Plus, p256_b().clone())),
    );
    lhs == rhs
}

fn to_32(n: &BigUint) -> [u8; 32] {
    let b = n.to_bytes_be();
    let mut out = [0u8; 32];
    out[32 - b.len()..].copy_from_slice(&b);
    out
}

/// Ephemeral ECDH private key for one content request.
#[derive(Debug, Clone, Zeroize, ZeroizeOnDrop)]
pub struct EcdhState {
    private_key: Zeroizing<Vec<u8>>,
}

/// Builds the `y` request header plus the state for the decrypt step,
/// mirroring [`super::dh::generate_y`] with an EC public key.
pub fn generate_y() -> Result<(String, EcdhState), String> {
    let mut rng = rand::thread_rng();
    // Rejection-sample into [1, n-1]; practically one iteration.
    let mut priv_bytes: [u8; 32] = rng.gen();
    let private = loop {
        let k = BigUint::from_bytes_be(&priv_bytes);
        if !k.is_zero() && &k < p256_n() {
            break k;
        }
        priv_bytes = rng.gen();
    };
    let (x, y) = scalar_mul(&private, &generator()).ok_or("ecdh public key is infinity")?;
    let mut pub_bytes = Vec::with_capacity(65);
    pub_bytes.push(0x04);
    pub_bytes.extend_from_slice(&to_32(&x));
    pub_bytes.extend_from_slice(&to_32(&y));

    let iv: [u8; 16] = rng.gen();
    let padded = crate::crypto::pkcs7_pad(&pub_bytes, 16);
    let ct = crate::crypto::aes_cbc_encrypt(&padded, &super::dh::dh_req_key(), &iv);
    let mut blob = iv.to_vec();
    blob.extend_from_slice(&ct);
    Ok((
        base64::engine::general_purpose::STANDARD.encode(blob),
        EcdhState {
            private_key: Zeroizing::new(priv_bytes.to_vec()),
        },
    ))
}

/// Decrypts ECDH content given the server `y` header (base64 uncompressed
/// point) and the base64 `iv || ciphertext` content.
pub fn decrypt_ecdh_content(
    server_y_b64: &str,
    content_b64: &str,
    st: &EcdhState,
) -> Result<Vec<u8>, String> {
    let server = base64::engine::general_purpose::STANDARD
        .decode(server_y_b64)
        .map_err(|e| format!("decode server y: {e}"))?;
    if server.len() != 65 || server[0] != 0x04 {
        return Err(format!(
            "server y is not an uncompressed P-256 point: {} bytes",
            server.len()
        ));
    }
    let x = BigUint::from_bytes_be(&server[1..33]);
    let y = BigUint::from_bytes_be(&server[33..65]);
    if !on_curve(&x, &y) {
        return Err("server y point is not on secp256r1".to_string());
    }
    let private = BigUint::from_bytes_be(&st.private_key);
    let (sx, _sy) = scalar_mul(&private, &(x, y)).ok_or("ecdh shared secret is infinity")?;
    // Same leading-zero slicing as the app and the DH route: skip leading
    // zero bytes of the secret, then take 32 bytes as the AES-256 key.
    let secret = to_32(&sx);
    let leading_zeros = secret.iter().take_while(|b| **b == 0).count();
    let start = if leading_zeros + 31 < secret.len() {
        leading_zeros
    } else {
        secret.len() - 32
    };
    let key = &secret[start..start + 32];

    let content = base64::engine::general_purpose::STANDARD
        .decode(content_b64)
        .map_err(|e| format!("decode content: {e}"))?;
    if content.len() < 16 {
        return Err(format!("content too short: {}", content.len()));
    }
    let (iv, ct) = content.split_at(16);
    if ct.len() % 16 != 0 {
        return Err(format!("content not block-aligned: {}", ct.len()));
    }
    let pt = crate::crypto::aes_cbc_decrypt(ct, key, iv);
    Ok(crate::crypto::pkcs7_unpad_strict(&pt, 16)?.to_vec())
}

/// [decrypt_ecdh_content] on the blocking pool, like the DH route.
pub async fn decrypt_ecdh_content_off_thread(
    server_y_b64: &str,
    content_b64: &str,
    st: &EcdhState,
) -> Result<Vec<u8>, String> {
    let server_y_b64 = server_y_b64.to_owned();
    let content_b64 = content_b64.to_owned();
    let state = st.clone();
    match tokio::task::spawn_blocking(move || {
        decrypt_ecdh_content(&server_y_b64, &content_b64, &state)
    })
    .await
    {
        Ok(result) => result,
        Err(error) => Err(format!("ecdh decrypt task failed: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_traits::One;

    #[test]
    fn generator_times_one_is_generator() {
        let (x, y) = scalar_mul(&BigUint::one(), &generator()).unwrap();
        assert_eq!((x, y), generator());
    }

    #[test]
    fn generator_times_two_matches_known_vector() {
        // 2G for P-256 (SEC 2 / RFC 5903 test vectors).
        let (x, y) = scalar_mul(&BigUint::from(2u32), &generator()).unwrap();
        assert_eq!(
            hex::encode(to_32(&x)),
            "7cf27b188d034f7e8a52380304b51ac3c08969e277f21b35a60b48fc47669978"
        );
        assert_eq!(
            hex::encode(to_32(&y)),
            "07775510db8ed040293d9ac69f7430dbba7dade63ce982299e04b79d227873d1"
        );
    }

    #[test]
    fn order_times_generator_is_infinity() {
        assert!(scalar_mul(p256_n(), &generator()).is_none());
    }

    #[test]
    fn roundtrip_decrypts_content() {
        // Server side: fixed private key 2, encrypt like the upstream.
        let (y_header, state) = generate_y().unwrap();
        assert!(!y_header.is_empty());
        // Recover client point from the y header to build the shared secret.
        let blob = base64::engine::general_purpose::STANDARD
            .decode(&y_header)
            .unwrap();
        let pt = crate::crypto::aes_cbc_decrypt(
            &blob[16..],
            &super::super::dh::dh_req_key(),
            &blob[..16],
        );
        let pub_bytes = crate::crypto::pkcs7_unpad_strict(&pt, 16).unwrap();
        assert_eq!(pub_bytes.len(), 65);
        assert_eq!(pub_bytes[0], 0x04);
        let cx = BigUint::from_bytes_be(&pub_bytes[1..33]);
        let cy = BigUint::from_bytes_be(&pub_bytes[33..65]);
        assert!(on_curve(&cx, &cy));
        let (sx, _) = scalar_mul(&BigUint::from(2u32), &(cx, cy)).unwrap();
        let secret = to_32(&sx);
        let iv = [7u8; 16];
        let plain = "第一章 空屋 正文".as_bytes();
        let ct = crate::crypto::aes_cbc_encrypt(&crate::crypto::pkcs7_pad(plain, 16), &secret, &iv);
        let mut content = iv.to_vec();
        content.extend_from_slice(&ct);
        // Server public key = 2G.
        let (gx, gy) = scalar_mul(&BigUint::from(2u32), &generator()).unwrap();
        let mut server_pub = vec![0x04];
        server_pub.extend_from_slice(&to_32(&gx));
        server_pub.extend_from_slice(&to_32(&gy));
        let got = decrypt_ecdh_content(
            &base64::engine::general_purpose::STANDARD.encode(server_pub),
            &base64::engine::general_purpose::STANDARD.encode(content),
            &state,
        )
        .unwrap();
        assert_eq!(got, plain);
    }

    #[test]
    fn rejects_off_curve_server_point() {
        let (_y, state) = generate_y().unwrap();
        let mut bad = vec![0x04];
        bad.extend_from_slice(&[1u8; 64]);
        let err = decrypt_ecdh_content(
            &base64::engine::general_purpose::STANDARD.encode(bad),
            &base64::engine::general_purpose::STANDARD.encode([0u8; 32]),
            &state,
        )
        .unwrap_err();
        assert!(err.contains("not on secp256r1"), "{err}");
    }
}
