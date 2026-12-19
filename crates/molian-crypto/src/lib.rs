use std::sync::atomic::{AtomicU64, Ordering};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Nonce,
};
use rand::rngs::OsRng;
use thiserror::Error;
use x25519_dalek::{PublicKey, StaticSecret};

const SESSION_CONTEXT_INITIATOR: &str = "molian-v1-initiator-to-responder";
const SESSION_CONTEXT_RESPONDER: &str = "molian-v1-responder-to-initiator";

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("invalid base64 key")]
    InvalidBase64,
    #[error("invalid key length: expected 32 bytes, got {0}")]
    InvalidKeyLength(usize),
    #[error("encryption failed")]
    EncryptFailed,
    #[error("decryption failed or authentication tag mismatch")]
    DecryptFailed,
    #[error("replayed or out-of-window nonce: {0}")]
    ReplayDetected(u64),
}

/// 持久化设备身份密钥对 (X25519)
pub struct IdentityKeypair {
    secret: StaticSecret,
    public: PublicKey,
}

impl IdentityKeypair {
    pub fn generate() -> Self {
        let secret = StaticSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&secret);
        Self { secret, public }
    }

    pub fn from_secret_bytes(bytes: [u8; 32]) -> Self {
        let secret = StaticSecret::from(bytes);
        let public = PublicKey::from(&secret);
        Self { secret, public }
    }

    pub fn secret_bytes(&self) -> [u8; 32] {
        self.secret.to_bytes()
    }

    pub fn public_bytes(&self) -> [u8; 32] {
        self.public.to_bytes()
    }

    pub fn public_b64(&self) -> String {
        B64.encode(self.public_bytes())
    }

    pub fn decode_public_b64(encoded: &str) -> Result<PublicKey, CryptoError> {
        let raw = B64
            .decode(encoded.trim())
            .map_err(|_| CryptoError::InvalidBase64)?;
        if raw.len() != 32 {
            return Err(CryptoError::InvalidKeyLength(raw.len()));
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&raw);
        Ok(PublicKey::from(arr))
    }

    pub fn diffie_hellman(&self, peer_public: &PublicKey) -> [u8; 32] {
        self.secret.diffie_hellman(peer_public).to_bytes()
    }
}

/// 64-bit 滑动防重放窗口
#[derive(Debug, Default)]
pub struct ReplayWindow {
    highest: u64,
    bitmap: u64,
}

impl ReplayWindow {
    pub fn check_and_record(&mut self, nonce: u64) -> bool {
        if nonce == 0 {
            return false;
        }
        if nonce > self.highest {
            let shift = nonce - self.highest;
            if shift >= 64 {
                self.bitmap = 1;
            } else {
                self.bitmap = (self.bitmap << shift) | 1;
            }
            self.highest = nonce;
            return true;
        }
        let diff = self.highest - nonce;
        if diff >= 64 {
            return false;
        }
        let mask = 1u64 << diff;
        if (self.bitmap & mask) != 0 {
            return false;
        }
        self.bitmap |= mask;
        true
    }
}

/// 点对点端到端加密会话 (ChaCha20-Poly1305)
pub struct SessionCipher {
    tx_cipher: ChaCha20Poly1305,
    rx_cipher: ChaCha20Poly1305,
    tx_nonce: AtomicU64,
}

impl SessionCipher {
    /// 通过 ECDH 共享密钥派生双向独立会话密钥。
    /// `is_initiator` 保证双方发送/接收方向互补。
    pub fn from_shared_secret(shared_secret: &[u8; 32], is_initiator: bool) -> Self {
        let k_i2r = blake3::derive_key(SESSION_CONTEXT_INITIATOR, shared_secret);
        let k_r2i = blake3::derive_key(SESSION_CONTEXT_RESPONDER, shared_secret);
        let (tx_key, rx_key) = if is_initiator {
            (&k_i2r, &k_r2i)
        } else {
            (&k_r2i, &k_i2r)
        };
        Self {
            tx_cipher: ChaCha20Poly1305::new(tx_key.into()),
            rx_cipher: ChaCha20Poly1305::new(rx_key.into()),
            tx_nonce: AtomicU64::new(1),
        }
    }

    pub fn from_keypairs(
        local: &IdentityKeypair,
        peer_public: &PublicKey,
        is_initiator: bool,
    ) -> Self {
        let shared = local.diffie_hellman(peer_public);
        Self::from_shared_secret(&shared, is_initiator)
    }

    fn make_nonce(counter: u64) -> Nonce {
        let mut bytes = [0u8; 12];
        bytes[4..12].copy_from_slice(&counter.to_be_bytes());
        *Nonce::from_slice(&bytes)
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<(u64, Vec<u8>), CryptoError> {
        let counter = self.tx_nonce.fetch_add(1, Ordering::Relaxed);
        let nonce = Self::make_nonce(counter);
        let ciphertext = self
            .tx_cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| CryptoError::EncryptFailed)?;
        Ok((counter, ciphertext))
    }

    pub fn decrypt(
        &self,
        nonce_counter: u64,
        ciphertext: &[u8],
        replay: &mut ReplayWindow,
    ) -> Result<Vec<u8>, CryptoError> {
        if !replay.check_and_record(nonce_counter) {
            return Err(CryptoError::ReplayDetected(nonce_counter));
        }
        let nonce = Self::make_nonce(nonce_counter);
        self.rx_cipher
            .decrypt(&nonce, ciphertext)
            .map_err(|_| CryptoError::DecryptFailed)
    }
}

/// 使用机器派生密钥加密任意字节（用于本地配置文件防拷贝、防明文泄露）
pub fn seal_with_key(key: &[u8; 32], plaintext: &[u8]) -> Result<String, CryptoError> {
    use rand::RngCore;
    let cipher = ChaCha20Poly1305::new(key.into());
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| CryptoError::EncryptFailed)?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(format!("MLENC1:{}", B64.encode(out)))
}

/// 解密由 `seal_with_key` 生成的密文（密钥不匹配或内容被篡改时返回 DecryptFailed）
pub fn open_with_key(key: &[u8; 32], envelope: &str) -> Result<Vec<u8>, CryptoError> {
    let encoded = envelope
        .trim()
        .strip_prefix("MLENC1:")
        .ok_or(CryptoError::DecryptFailed)?;
    let raw = B64
        .decode(encoded)
        .map_err(|_| CryptoError::InvalidBase64)?;
    if raw.len() < 12 + 16 {
        return Err(CryptoError::DecryptFailed);
    }
    let (nonce_bytes, ct) = raw.split_at(12);
    let cipher = ChaCha20Poly1305::new(key.into());
    let nonce = Nonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, ct)
        .map_err(|_| CryptoError::DecryptFailed)
}

/// 根据机器指纹材料派生 256-bit 加密密钥
pub fn derive_machine_key(fingerprint: &str) -> [u8; 32] {
    blake3::derive_key("molian-v1-local-config-machine-bind", fingerprint.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e2ee_roundtrip_and_replay_protection() {
        let alice_kp = IdentityKeypair::generate();
        let bob_kp = IdentityKeypair::generate();

        let alice = SessionCipher::from_keypairs(&alice_kp, &bob_kp.public, true);
        let bob = SessionCipher::from_keypairs(&bob_kp, &alice_kp.public, false);
        let mut bob_replay = ReplayWindow::default();

        let (nonce, ct) = alice.encrypt(b"molian secret packet").expect("encrypt");
        let pt = bob.decrypt(nonce, &ct, &mut bob_replay).expect("decrypt");
        assert_eq!(pt, b"molian secret packet");

        let replay_err = bob.decrypt(nonce, &ct, &mut bob_replay);
        assert!(matches!(replay_err, Err(CryptoError::ReplayDetected(_))));

        let mut tampered = ct.clone();
        tampered[0] ^= 0xAA;
        let (nonce2, _) = alice.encrypt(b"another").expect("encrypt");
        let _ = nonce2;
        let bad = bob.decrypt(99, &tampered, &mut bob_replay);
        assert!(matches!(bad, Err(CryptoError::DecryptFailed)));
    }

    #[test]
    fn machine_bound_config_encryption() {
        let key_a = derive_machine_key("win|guid-111|pc-a");
        let key_b = derive_machine_key("win|guid-222|pc-b");
        let sealed = seal_with_key(&key_a, b"{\"token\":\"secret\"}").expect("seal");
        assert!(sealed.starts_with("MLENC1:"));
        let opened = open_with_key(&key_a, &sealed).expect("open on same machine");
        assert_eq!(opened, b"{\"token\":\"secret\"}");
        assert!(open_with_key(&key_b, &sealed).is_err());
    }
}
