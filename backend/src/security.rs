use std::{env, fs, path::Path, sync::LazyLock};

use anyhow::{Context, Result, bail};
use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{SaltString, rand_core::OsRng},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, AeadCore, KeyInit},
};
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::config::Config;

pub struct SecretVault {
    cipher: XChaCha20Poly1305,
}

impl SecretVault {
    pub fn from_key_file(path: &Path) -> Result<Self> {
        let key = Zeroizing::new(parse_key_file(path)?);
        let cipher = XChaCha20Poly1305::new_from_slice(&key)
            .map_err(|_| anyhow::anyhow!("master key must decode to exactly 32 bytes"))?;
        Ok(Self { cipher })
    }

    pub fn ephemeral() -> Self {
        Self {
            cipher: XChaCha20Poly1305::new(&XChaCha20Poly1305::generate_key(&mut OsRng)),
        }
    }

    pub fn load(config: &Config) -> Result<Self> {
        let key = load_master_key(&config.master_key_file, &config.data_dir)?;
        let cipher = XChaCha20Poly1305::new_from_slice(&key[..]).expect("32-byte key");
        Ok(Self { cipher })
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| anyhow::anyhow!("secret encryption failed"))?;
        Ok((nonce.to_vec(), ciphertext))
    }

    pub fn decrypt(&self, nonce: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        if nonce.len() != 24 {
            bail!("invalid secret nonce");
        }
        let plaintext = self
            .cipher
            .decrypt(XNonce::from_slice(nonce), ciphertext)
            .map_err(|_| anyhow::anyhow!("secret decryption failed"))?;
        Ok(Zeroizing::new(plaintext))
    }
}

fn load_master_key(configured: &Path, data_dir: &Path) -> Result<Zeroizing<[u8; 32]>> {
    let raw = if let Ok(encoded) = env::var("DEPLJ_MASTER_KEY") {
        tracing::warn!(
            "using DEPLJ_MASTER_KEY environment fallback; a mounted secret file is safer"
        );
        STANDARD
            .decode(encoded.trim())
            .context("DEPLJ_MASTER_KEY is not valid base64")?
    } else if configured.exists() {
        parse_key_file(configured)?
    } else {
        let local_path = data_dir.join("master.key");
        if local_path.exists() {
            parse_key_file(&local_path)?
        } else {
            fs::create_dir_all(data_dir)?;
            let mut key = [0u8; 32];
            rand::thread_rng().fill_bytes(&mut key);
            fs::write(&local_path, STANDARD.encode(key))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&local_path, fs::Permissions::from_mode(0o600))?;
            }
            tracing::warn!(path = %local_path.display(), "generated a local development master key; back it up or mount a production secret");
            key.to_vec()
        }
    };
    raw.try_into()
        .map(Zeroizing::new)
        .map_err(|_| anyhow::anyhow!("master key must decode to exactly 32 bytes"))
}

fn parse_key_file(path: &Path) -> Result<Vec<u8>> {
    let bytes = fs::read(path).with_context(|| format!("reading master key {}", path.display()))?;
    if bytes.len() == 32 {
        return Ok(bytes);
    }
    STANDARD
        .decode(String::from_utf8_lossy(&bytes).trim())
        .context("master-key file must contain 32 raw bytes or base64")
}

pub fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(Into::into)
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).ok().is_some_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

static DUMMY_PASSWORD_HASH: LazyLock<String> = LazyLock::new(|| {
    hash_password("deplj-dummy-password-never-used")
        .expect("dummy password hash generation must succeed")
});

pub fn verify_dummy_password(password: &str) {
    let _ = verify_password(&DUMMY_PASSWORD_HASH, password);
}

pub fn random_token(bytes: usize) -> String {
    let mut value = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut value);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value)
}

pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn redact(message: &str, secrets: &[String]) -> String {
    secrets
        .iter()
        .filter(|s| !s.is_empty())
        .fold(message.to_owned(), |out, secret| {
            let encoded = STANDARD.encode(secret.as_bytes());
            out.replace(secret, "[REDACTED]")
                .replace(&encoded, "[REDACTED]")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_verified() {
        let hash = hash_password("a strong passphrase").unwrap();
        assert!(verify_password(&hash, "a strong passphrase"));
        assert!(!verify_password(&hash, "wrong"));
    }

    #[test]
    fn logs_are_redacted_in_plain_and_base64_forms() {
        let value = "high-entropy-secret";
        let input = format!("token={value} encoded={}", STANDARD.encode(value));
        let output = redact(&input, &[value.into()]);
        assert!(!output.contains(value));
        assert_eq!(output.matches("[REDACTED]").count(), 2);
    }
}
