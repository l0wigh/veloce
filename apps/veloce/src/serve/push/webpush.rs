//! Web Push: message encryption (RFC 8291, `aes128gcm` of RFC 8188) and
//! server identification (VAPID, RFC 8292). The primitives are those of the
//! library TLS already uses.

use aws_lc_rs::rand::{SystemRandom, fill};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use aws_lc_rs::{aead, agreement, hkdf};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// Size of the only record; the messages are far smaller.
const RECORD: u32 = 4096;

pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Base64url, with or without padding.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

struct Length(usize);

impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive<const N: usize>(salt: &[u8], secret: &[u8], info: &[&[u8]]) -> Option<[u8; N]> {
    let key = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret);
    let mut out = [0; N];
    key.expand(info, Length(N)).ok()?.fill(&mut out).ok()?;
    Some(out)
}

/// The body of a push message for the browser holding `receiver` and `auth`.
pub fn encrypt(plain: &[u8], receiver: &[u8], auth: &[u8]) -> Option<Vec<u8>> {
    let sender = agreement::PrivateKey::generate(&agreement::ECDH_P256).ok()?;
    let mut salt = [0; 16];
    fill(&mut salt).ok()?;
    seal(plain, receiver, auth, &sender, salt)
}

fn seal(
    plain: &[u8],
    receiver: &[u8],
    auth: &[u8],
    sender: &agreement::PrivateKey,
    salt: [u8; 16],
) -> Option<Vec<u8>> {
    if plain.len() + 17 > RECORD as usize {
        return None;
    }
    let public = sender.compute_public_key().ok()?;
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, receiver);
    let secret = agreement::agree(sender, peer, (), |s| Ok(s.to_vec())).ok()?;
    let info: [&[u8]; 3] = [b"WebPush: info\0", receiver, public.as_ref()];
    let input: [u8; 32] = derive(auth, &secret, &info)?;
    let key: [u8; 16] = derive(&salt, &input, &[b"Content-Encoding: aes128gcm\0"])?;
    let nonce: [u8; 12] = derive(&salt, &input, &[b"Content-Encoding: nonce\0"])?;
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).ok()?);
    let mut record = plain.to_vec();
    // Marks the last record.
    record.push(2);
    let nonce = aead::Nonce::assume_unique_for_key(nonce);
    key.seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut record)
        .ok()?;
    let mut body = salt.to_vec();
    body.extend_from_slice(&RECORD.to_be_bytes());
    body.push(u8::try_from(public.as_ref().len()).ok()?);
    body.extend_from_slice(public.as_ref());
    body.extend(record);
    Some(body)
}

/// The key pair of this server, as PKCS#8.
pub fn new_key() -> Option<Vec<u8>> {
    let random = SystemRandom::new();
    let document = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random);
    Some(document.ok()?.as_ref().to_vec())
}

pub struct Vapid(EcdsaKeyPair);

impl Vapid {
    pub fn new(pkcs8: &[u8]) -> Option<Self> {
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8)
            .ok()
            .map(Self)
    }

    /// What browsers subscribe with.
    pub fn public(&self) -> String {
        encode(self.0.public_key().as_ref())
    }

    /// `Authorization` of a request to the push service at `origin`.
    pub fn authorization(&self, origin: &str, subject: &str, expires: u64) -> Option<String> {
        let header = encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = serde_json::json!({"aud": origin, "exp": expires, "sub": subject});
        let signed = format!("{header}.{}", encode(claims.to_string().as_bytes()));
        let signature = self.0.sign(&SystemRandom::new(), signed.as_bytes()).ok()?;
        let token = format!("{signed}.{}", encode(signature.as_ref()));
        Some(format!("vapid t={token}, k={}", self.public()))
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

    use super::*;

    fn bytes(text: &str) -> Vec<u8> {
        decode(text).unwrap()
    }

    /// Appendix A of RFC 8291.
    #[test]
    fn matches_the_vector_of_rfc_8291() {
        let sender = agreement::PrivateKey::from_private_key(
            &agreement::ECDH_P256,
            &bytes("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"),
        )
        .unwrap();
        let body = seal(
            b"When I grow up, I want to be a watermelon",
            &bytes(
                "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            ),
            &bytes("BTBZMqHH6r4Tts7J_aSIgg"),
            &sender,
            bytes("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap(),
        )
        .unwrap();
        assert_eq!(
            encode(&body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn the_vapid_signature_verifies_with_the_public_key() {
        let vapid = Vapid::new(&new_key().unwrap()).unwrap();
        let header = vapid
            .authorization("https://push.example.org", "https://v.example.org", 42)
            .unwrap();
        let (token, key) = header
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(key, vapid.public());
        let (signed, signature) = token.rsplit_once('.').unwrap();
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, bytes(key))
            .verify(signed.as_bytes(), &bytes(signature))
            .unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&bytes(signed.split_once('.').unwrap().1)).unwrap();
        assert_eq!(claims["aud"], "https://push.example.org");
        assert_eq!(claims["exp"], 42);
        assert_eq!(claims["sub"], "https://v.example.org");
    }
}
