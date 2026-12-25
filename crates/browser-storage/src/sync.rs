use crate::{Bookmark, BrowserSettings, Note, SiteBoost, Storage, StorageError, UserScript, Workspace};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncBundle {
    pub exported_at: i64,
    pub bookmarks: Vec<Bookmark>,
    pub notes: Vec<Note>,
    pub user_scripts: Vec<UserScript>,
    #[serde(default)]
    pub site_boosts: Vec<SiteBoost>,
    pub settings: BrowserSettings,
    pub workspaces: Vec<Workspace>,
}

#[derive(Debug, Serialize, Deserialize)]
struct EncryptedEnvelope {
    version: u8,
    nonce_b64: String,
    ciphertext_b64: String,
}

fn derive_key_with_salt(salt: &[u8], passphrase: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(salt);
    hasher.update(passphrase.as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn derive_key(passphrase: &str) -> [u8; 32] {
    derive_key_with_salt(b"samarium-browser-sync-v1:", passphrase)
}

fn derive_legacy_key(passphrase: &str) -> [u8; 32] {
    derive_key_with_salt(b"aether-browser-sync-v1:", passphrase)
}

fn make_nonce(passphrase: &str, ts: u128) -> [u8; 12] {
    let mut hasher = Sha256::new();
    hasher.update(passphrase.as_bytes());
    hasher.update(ts.to_le_bytes());
    let digest = hasher.finalize();
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&digest[..12]);
    nonce
}

pub fn export_encrypted_sync(
    storage: &Storage,
    workspaces: &[Workspace],
    passphrase: &str,
    target_file: &Path,
) -> Result<usize, StorageError> {
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let settings = storage.load_settings()?;
    let bundle = SyncBundle {
        exported_at: (now_ns / 1_000_000_000) as i64,
        bookmarks: storage.list_bookmarks()?,
        notes: storage.list_notes()?,
        user_scripts: storage.list_user_scripts()?,
        site_boosts: settings.site_boosts.clone(),
        settings,
        workspaces: workspaces.to_vec(),
    };

    let plaintext = serde_json::to_vec(&bundle)?;
    let key = derive_key(passphrase);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| StorageError::Crypto("invalid key length".into()))?;
    let nonce_bytes = make_nonce(passphrase, now_ns);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_ref())
        .map_err(|_| StorageError::Crypto("encryption failed".into()))?;

    let env = EncryptedEnvelope {
        version: 1,
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(&ciphertext),
    };

    if let Some(parent) = target_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(&env)?;
    std::fs::write(target_file, &json)?;
    Ok(bundle.bookmarks.len() + bundle.notes.len() + bundle.user_scripts.len())
}

pub fn import_encrypted_sync(
    storage: &Storage,
    passphrase: &str,
    source_file: &Path,
) -> Result<SyncBundle, StorageError> {
    let raw = std::fs::read_to_string(source_file)?;
    let env: EncryptedEnvelope = serde_json::from_str(&raw)?;
    let nonce_bytes = B64
        .decode(&env.nonce_b64)
        .map_err(|e| StorageError::Crypto(e.to_string()))?;
    let ciphertext = B64
        .decode(&env.ciphertext_b64)
        .map_err(|e| StorageError::Crypto(e.to_string()))?;

    let key = derive_key(passphrase);
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| StorageError::Crypto("invalid key length".into()))?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let plaintext = match cipher.decrypt(nonce, ciphertext.as_ref()) {
        Ok(pt) => pt,
        Err(_) => {
            // Backward-compatible fallback for legacy Aether sync envelopes
            let legacy_key = derive_legacy_key(passphrase);
            let legacy_cipher = Aes256Gcm::new_from_slice(&legacy_key)
                .map_err(|_| StorageError::Crypto("invalid key length".into()))?;
            legacy_cipher
                .decrypt(nonce, ciphertext.as_ref())
                .map_err(|_| StorageError::Crypto("wrong passphrase or corrupted sync file".into()))?
        }
    };

    let bundle: SyncBundle = serde_json::from_slice(&plaintext)?;
    for bm in &bundle.bookmarks {
        let _ = storage.add_bookmark(&bm.url, &bm.title, &bm.folder);
    }
    for note in &bundle.notes {
        let _ = storage.add_note(&note.title, &note.body, &note.source_url);
    }
    for script in &bundle.user_scripts {
        let _ = storage.save_user_script(&script.name, &script.match_pattern, &script.code, script.enabled);
    }
    let mut synced_settings = bundle.settings.clone();
    if !bundle.site_boosts.is_empty() && synced_settings.site_boosts.is_empty() {
        synced_settings.site_boosts = bundle.site_boosts.clone();
    }
    let _ = storage.save_settings(&synced_settings);
    Ok(bundle)
}
