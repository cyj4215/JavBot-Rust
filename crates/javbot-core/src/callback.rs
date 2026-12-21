use hmac::{Hmac, Mac};
use parking_lot::Mutex;
use serde_json::{Value, json};
use sha2::Sha256;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const SIGNING_KEY_SIZE: usize = 32;
const DEFAULT_TTL: i64 = 604_800;
const CLEANUP_INTERVAL: f64 = 60.0;
const SIGNATURE_LENGTH: usize = 16;
const KEY_LENGTH: usize = 8;
const SAVE_INTERVAL: f64 = 30.0;

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn default_callback_path() -> PathBuf {
    std::env::var("CALLBACK_DB_PATH")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_dir()
                .unwrap_or_default()
                .join("data")
                .join("callbacks.json")
        })
}

fn load_or_create_signing_key(storage_path: &Path) -> Result<Vec<u8>, String> {
    let key_path = PathBuf::from(format!("{}.key", storage_path.display()));
    if !key_path.exists() {
        if let Some(parent) = key_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Cannot load or create callback signing key at {}: {e}",
                    key_path.display()
                )
            })?;
        }
        let bytes = generate_key_32();
        let parent = key_path.parent().unwrap_or_else(|| Path::new("."));
        let temp = parent.join(format!(
            ".{}.{}.tmp",
            key_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("callbacks.key"),
            Uuid::new_v4()
        ));
        use std::io::Write;
        let mut f = fs::File::create(&temp).map_err(|e| {
            format!(
                "Cannot load or create callback signing key at {}: {e}",
                key_path.display()
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        }
        f.write_all(&bytes).map_err(|e| {
            format!(
                "Cannot load or create callback signing key at {}: {e}",
                key_path.display()
            )
        })?;
        let _ = f.sync_all();
        drop(f);
        match fs::hard_link(&temp, &key_path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                let _ = fs::remove_file(&temp);
                return Err(format!(
                    "Cannot load or create callback signing key at {}: {e}",
                    key_path.display()
                ));
            }
        }
        let _ = fs::remove_file(&temp);
    }
    let key = fs::read(&key_path).map_err(|e| {
        format!(
            "Cannot load or create callback signing key at {}: {e}",
            key_path.display()
        )
    })?;
    if key.len() != SIGNING_KEY_SIZE {
        return Err(format!(
            "Invalid callback signing key at {}: expected {} bytes",
            key_path.display(),
            SIGNING_KEY_SIZE
        ));
    }
    Ok(key)
}

fn generate_key_32() -> Vec<u8> {
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let mut out = Vec::with_capacity(32);
    out.extend_from_slice(a.as_bytes());
    out.extend_from_slice(b.as_bytes());
    out
}

fn random_hex(n_chars: usize) -> String {
    let mut out = String::new();
    while out.len() < n_chars {
        let u = Uuid::new_v4().simple().to_string();
        out.push_str(&u);
    }
    out.truncate(n_chars);
    out
}

#[derive(Debug, Clone)]
struct Entry {
    data: String,
    timestamp: f64,
}

struct Inner {
    store: HashMap<(String, String), Entry>,
    last_cleanup: f64,
    dirty: bool,
    last_save: f64,
}

pub struct CallbackStore {
    ttl: i64,
    storage_path: PathBuf,
    secret: Vec<u8>,
    inner: Mutex<Inner>,
}

impl CallbackStore {
    pub fn new(ttl: i64, storage_path: PathBuf) -> Result<Self, String> {
        let secret = load_or_create_signing_key(&storage_path)?;
        let store = Self {
            ttl,
            storage_path,
            secret,
            inner: Mutex::new(Inner {
                store: HashMap::new(),
                last_cleanup: now_ts(),
                dirty: false,
                last_save: 0.0,
            }),
        };
        store.load_from_file();
        Ok(store)
    }

    pub fn default_store() -> Result<Self, String> {
        Self::new(DEFAULT_TTL, default_callback_path())
    }

    pub fn storage_path(&self) -> &Path {
        &self.storage_path
    }

    fn compute_signature(&self, prefix: &str, key: &str, data: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(&self.secret).expect("HMAC accepts any key length");
        mac.update(format!("{prefix}:{key}:{data}").as_bytes());
        let bytes = mac.finalize().into_bytes();
        hex::encode(bytes)[..SIGNATURE_LENGTH].to_string()
    }

    fn is_expired(&self, timestamp: f64) -> bool {
        now_ts() - timestamp > self.ttl as f64
    }

    fn load_from_file(&self) {
        if !self.storage_path.exists() {
            tracing::info!(
                "Callback storage file not found, starting fresh: {}",
                self.storage_path.display()
            );
            return;
        }
        let Ok(text) = fs::read_to_string(&self.storage_path) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            tracing::warn!("Failed to load callback storage, starting fresh");
            return;
        };
        let Some(callbacks) = value.get("callbacks").and_then(|v| v.as_object()) else {
            return;
        };
        let mut inner = self.inner.lock();
        for (key_str, val) in callbacks {
            let Some((prefix, key)) = key_str.split_once(':') else {
                continue;
            };
            let Some(data) = val.get("data").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(ts) = val.get("timestamp").and_then(|v| v.as_f64()) else {
                continue;
            };
            inner.store.insert(
                (prefix.to_string(), key.to_string()),
                Entry {
                    data: data.to_string(),
                    timestamp: ts,
                },
            );
        }
    }

    fn save_to_file_locked(&self, inner: &mut Inner) -> bool {
        let mut callbacks = serde_json::Map::new();
        for ((prefix, key), entry) in &inner.store {
            callbacks.insert(
                format!("{prefix}:{key}"),
                json!({"data": entry.data, "timestamp": entry.timestamp}),
            );
        }
        let text = serde_json::to_string(&json!({"callbacks": callbacks})).unwrap_or_default();
        let parent = self.storage_path.parent().unwrap_or_else(|| Path::new("."));
        if let Err(err) = fs::create_dir_all(parent) {
            tracing::error!(
                "Failed to save callback storage at {}: {err}",
                self.storage_path.display()
            );
            return false;
        }
        let temp = parent.join(format!(
            ".{}.{}.tmp",
            self.storage_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("callbacks.json"),
            Uuid::new_v4()
        ));
        let result = (|| -> std::io::Result<()> {
            use std::io::Write;
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut f = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&temp)?;
                f.write_all(text.as_bytes())?;
                f.sync_all()?;
            }
            #[cfg(not(unix))]
            {
                let mut f = fs::File::create(&temp)?;
                f.write_all(text.as_bytes())?;
                f.flush()?;
            }
            fs::rename(&temp, &self.storage_path)?;
            Ok(())
        })();
        let _ = fs::remove_file(&temp);
        if result.is_ok() {
            inner.dirty = false;
            inner.last_save = now_ts();
            true
        } else {
            tracing::error!(
                "Failed to save callback storage at {}",
                self.storage_path.display()
            );
            false
        }
    }

    fn maybe_save_locked(&self, inner: &mut Inner) {
        if inner.dirty && now_ts() - inner.last_save >= SAVE_INTERVAL {
            self.save_to_file_locked(inner);
        }
    }

    fn cleanup_expired(&self) {
        let now = now_ts();
        let mut inner = self.inner.lock();
        if now - inner.last_cleanup < CLEANUP_INTERVAL {
            return;
        }
        let expired: Vec<(String, String)> = inner
            .store
            .iter()
            .filter(|(_, e)| self.is_expired(e.timestamp))
            .map(|(k, _)| k.clone())
            .collect();
        for key in expired {
            inner.store.remove(&key);
            inner.dirty = true;
        }
        inner.last_cleanup = now;
        self.maybe_save_locked(&mut inner);
    }

    pub fn create(&self, prefix: &str, data: &str) -> String {
        self.cleanup_expired();
        let key = random_hex(KEY_LENGTH);
        let signature = self.compute_signature(prefix, &key, data);
        let timestamp = now_ts();
        let ts_int = timestamp as i64;
        {
            let mut inner = self.inner.lock();
            inner.store.insert(
                (prefix.to_string(), key.clone()),
                Entry {
                    data: data.to_string(),
                    timestamp,
                },
            );
            inner.dirty = true;
            self.maybe_save_locked(&mut inner);
        }
        format!("{prefix}:{key}:{signature}:{ts_int}")
    }

    pub fn resolve(&self, prefix: &str, token: &str, consume: bool) -> Option<String> {
        self.cleanup_expired();
        if Self::is_legacy_format(token) {
            tracing::warn!("Rejected legacy MD5 format callback: {prefix}:...");
            return None;
        }
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() != 4 {
            tracing::warn!("Invalid callback token format: {prefix}:...");
            return None;
        }
        let (token_prefix, key, signature, timestamp_str) =
            (parts[0], parts[1], parts[2], parts[3]);
        if token_prefix != prefix {
            tracing::warn!("Callback prefix mismatch: expected {prefix}, got {token_prefix}");
            return None;
        }
        let Ok(timestamp) = timestamp_str.parse::<i64>() else {
            tracing::warn!("Invalid timestamp in callback: {prefix}:...");
            return None;
        };
        if self.is_expired(timestamp as f64) {
            return None;
        }
        let mut inner = self.inner.lock();
        let Some(entry) = inner
            .store
            .get(&(prefix.to_string(), key.to_string()))
            .cloned()
        else {
            tracing::warn!("Callback not found or already used: {prefix}:{key}");
            return None;
        };
        if self.is_expired(entry.timestamp) {
            return None;
        }
        if !self.verify_signature(prefix, key, &entry.data, signature) {
            tracing::warn!("Invalid signature for callback: {prefix}:{key}");
            return None;
        }
        if consume {
            inner.store.remove(&(prefix.to_string(), key.to_string()));
            inner.dirty = true;
        }
        Some(entry.data)
    }

    fn verify_signature(&self, prefix: &str, key: &str, data: &str, signature: &str) -> bool {
        let expected = self.compute_signature(prefix, key, data);
        if !signature.is_ascii() {
            return false;
        }
        let a = expected.as_bytes();
        let b = signature.as_bytes();
        if a.len() != b.len() {
            return false;
        }
        a.iter()
            .zip(b.iter())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
    }

    fn is_legacy_format(token: &str) -> bool {
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() != 2 {
            return false;
        }
        let key = parts[1];
        key.len() == 8 && key.chars().all(|c| c.is_ascii_hexdigit())
    }

    pub fn stats(&self) -> Value {
        let inner = self.inner.lock();
        let total = inner.store.len();
        let expired = inner
            .store
            .values()
            .filter(|e| self.is_expired(e.timestamp))
            .count();
        json!({
            "total_entries": total,
            "expired_entries": expired,
            "valid_entries": total - expired,
            "ttl_seconds": self.ttl,
            "cleanup_interval_seconds": CLEANUP_INTERVAL as i64,
            "storage_path": self.storage_path.display().to_string(),
        })
    }

    pub fn clear(&self) {
        let mut inner = self.inner.lock();
        inner.store.clear();
        inner.dirty = true;
        self.save_to_file_locked(&mut inner);
    }

    pub fn flush(&self) {
        let mut inner = self.inner.lock();
        if inner.dirty {
            self.save_to_file_locked(&mut inner);
        }
    }

    pub fn short_callback(&self, prefix: &str, data: &str) -> String {
        self.create(prefix, data)
    }

    pub fn act_callback_data(&self, prefix: &str, data: &str) -> String {
        format!("act:{}", self.create(prefix, data))
    }

    pub fn resolve_callback(&self, prefix: &str, token: &str, consume: bool) -> Option<String> {
        self.resolve(prefix, token, consume)
    }
}
