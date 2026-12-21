use parking_lot::Mutex;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const PINNED_EXPIRY: f64 = 253_402_300_799.0;
const SAVE_DEBOUNCE_SECS: f64 = 5.0;

fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn key_json<K: Serialize>(key: &K) -> Option<String> {
    serde_json::to_string(key).ok()
}

#[derive(Debug, Clone)]
struct Entry {
    expire_at: f64,
    value: Value,
}

struct Inner {
    data: HashMap<String, Entry>,
    order: VecDeque<String>,
    dirty: bool,
    last_save: f64,
    hits: u64,
    misses: u64,
}

pub struct TtlCache {
    pub max_size: usize,
    pub default_ttl: i64,
    persist_path: Option<PathBuf>,
    pinned_key_json: Option<String>,
    inner: Mutex<Inner>,
}

pub struct CacheStats {
    pub size: usize,
    pub hits: u64,
    pub misses: u64,
    pub hit_rate: f64,
}

impl TtlCache {
    pub fn new(
        max_size: usize,
        default_ttl: i64,
        persist_path: Option<PathBuf>,
        pinned_key: Option<Value>,
    ) -> Self {
        let pinned_key_json = pinned_key
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok());
        let cache = Self {
            max_size: max_size.max(64),
            default_ttl: default_ttl.max(30),
            persist_path: persist_path.clone(),
            pinned_key_json,
            inner: Mutex::new(Inner {
                data: HashMap::new(),
                order: VecDeque::new(),
                dirty: false,
                last_save: 0.0,
                hits: 0,
                misses: 0,
            }),
        };
        if let Some(path) = persist_path {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            cache.load();
        }
        cache
    }

    fn load(&self) {
        let Some(path) = &self.persist_path else {
            return;
        };
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        let Ok(raw) = serde_json::from_str::<serde_json::Map<String, Value>>(&text) else {
            tracing::warn!("缓存持久化读取失败（将按空缓存继续）: {}", path.display());
            return;
        };
        let now = now_ts();
        let mut inner = self.inner.lock();
        for (key, val) in raw {
            let Some(arr) = val.as_array() else { continue };
            if arr.len() != 2 {
                continue;
            }
            let Some(mut expire_at) = arr[0].as_f64() else {
                continue;
            };
            let value = arr[1].clone();
            if self.pinned_key_json.as_deref() == Some(key.as_str()) {
                expire_at = PINNED_EXPIRY;
            }
            if expire_at > now {
                if !inner.data.contains_key(&key) {
                    inner.order.push_back(key.clone());
                }
                inner.data.insert(key, Entry { expire_at, value });
            }
        }
        Self::evict_overflow(&mut inner, self.max_size, self.pinned_key_json.as_deref());
    }

    fn evict_overflow(inner: &mut Inner, max_size: usize, pinned_key_json: Option<&str>) {
        let pinned = pinned_key_json.filter(|k| inner.data.contains_key(*k));
        if inner.data.len() > max_size
            && let Some(pin) = pinned
            && let Some(pos) = inner.order.iter().position(|k| k == pin)
            && let Some(k) = inner.order.remove(pos)
        {
            inner.order.push_back(k);
        }
        while inner.data.len() > max_size {
            let Some(oldest) = inner.order.pop_front() else {
                break;
            };
            if Some(oldest.as_str()) == pinned {
                inner.order.push_back(oldest);
                let Some(second) = inner.order.pop_front() else {
                    break;
                };
                inner.data.remove(&second);
                if inner.order.len() == 1 {
                    break;
                }
                continue;
            }
            inner.data.remove(&oldest);
        }
    }

    fn save_locked(&self, inner: &mut Inner, force: bool, durable: bool) -> bool {
        let Some(path) = &self.persist_path else {
            return true;
        };
        let now = now_ts();
        if !durable && (!inner.dirty || (!force && now - inner.last_save < SAVE_DEBOUNCE_SECS)) {
            return true;
        }
        let mut serializable = serde_json::Map::new();
        for (key, entry) in &inner.data {
            if entry.expire_at < now {
                continue;
            }
            serializable.insert(
                key.clone(),
                Value::Array(vec![Value::from(entry.expire_at), entry.value.clone()]),
            );
        }
        let text = match serde_json::to_string(&serializable) {
            Ok(t) => t,
            Err(_) => return false,
        };
        let Some(parent) = path.parent() else {
            return false;
        };
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
        let temp = parent.join(format!(
            ".{}.{}.tmp",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("cache"),
            Uuid::new_v4()
        ));
        let write_result = (|| -> std::io::Result<()> {
            use std::io::Write;
            let mut file = fs::File::create(&temp)?;
            file.write_all(text.as_bytes())?;
            if durable {
                file.sync_all()?;
            }
            file.flush()?;
            fs::rename(&temp, path)?;
            Ok(())
        })();
        let _ = fs::remove_file(&temp);
        match write_result {
            Ok(()) => {
                inner.last_save = now_ts();
                inner.dirty = false;
                true
            }
            Err(err) => {
                tracing::warn!("缓存持久化写入失败: {} ({})", path.display(), err);
                false
            }
        }
    }

    pub fn get<K: Serialize>(&self, key: &K) -> Option<Value> {
        let key_json = key_json(key)?;
        let now = now_ts();
        let mut inner = self.inner.lock();
        let expired = inner
            .data
            .get(&key_json)
            .map(|e| e.expire_at < now)
            .unwrap_or(false);
        if expired {
            inner.data.remove(&key_json);
            inner.order.retain(|k| k != &key_json);
            inner.dirty = true;
            inner.misses += 1;
            return None;
        }
        let Some(entry) = inner.data.get(&key_json) else {
            inner.misses += 1;
            return None;
        };
        let value = entry.value.clone();
        if let Some(pos) = inner.order.iter().position(|k| k == &key_json) {
            inner.order.remove(pos);
        }
        inner.order.push_back(key_json);
        inner.hits += 1;
        Some(value)
    }

    pub fn get_as<K: Serialize, V: DeserializeOwned>(&self, key: &K) -> Option<V> {
        self.get(key).and_then(|v| serde_json::from_value(v).ok())
    }

    pub fn set<K: Serialize>(&self, key: &K, value: Value, ttl: Option<i64>, persist: bool) {
        let Some(key_json) = key_json(key) else {
            return;
        };
        let now = now_ts();
        let mut expire_at = now + ttl.unwrap_or(self.default_ttl) as f64;
        if self.pinned_key_json.as_deref() == Some(key_json.as_str()) {
            expire_at = PINNED_EXPIRY;
        }
        {
            let mut inner = self.inner.lock();
            inner
                .data
                .insert(key_json.clone(), Entry { expire_at, value });
            inner.order.retain(|k| k != &key_json);
            inner.order.push_back(key_json);
            inner.dirty = true;
            Self::evict_overflow(&mut inner, self.max_size, self.pinned_key_json.as_deref());
            if persist {
                self.save_locked(&mut inner, false, false);
            }
        }
    }

    pub fn set_as<K: Serialize, V: Serialize>(
        &self,
        key: &K,
        value: &V,
        ttl: Option<i64>,
        persist: bool,
    ) {
        if let Ok(val) = serde_json::to_value(value) {
            self.set(key, val, ttl, persist);
        }
    }

    pub fn delete<K: Serialize>(&self, key: &K) {
        let Some(key_json) = key_json(key) else {
            return;
        };
        let mut inner = self.inner.lock();
        inner.data.remove(&key_json);
        inner.order.retain(|k| k != &key_json);
        inner.dirty = true;
        self.save_locked(&mut inner, false, false);
    }

    pub fn clear(&self, persist: bool) {
        let mut inner = self.inner.lock();
        inner.data.clear();
        inner.order.clear();
        inner.dirty = true;
        if persist {
            self.save_locked(&mut inner, true, false);
        }
    }

    pub fn cleanup(&self) -> usize {
        let now = now_ts();
        let mut inner = self.inner.lock();
        let expired: Vec<String> = inner
            .data
            .iter()
            .filter(|(_, e)| e.expire_at < now)
            .map(|(k, _)| k.clone())
            .collect();
        for key in &expired {
            inner.data.remove(key);
        }
        if !expired.is_empty() {
            inner.order.retain(|k| !expired.contains(k));
            inner.dirty = true;
        }
        expired.len()
    }

    pub fn save(&self, durable: bool) -> bool {
        let mut inner = self.inner.lock();
        self.save_locked(&mut inner, true, durable)
    }

    pub fn flush(&self) -> bool {
        self.save(false)
    }

    pub fn stats(&self) -> CacheStats {
        let inner = self.inner.lock();
        let total = inner.hits + inner.misses;
        CacheStats {
            size: inner.data.len(),
            hits: inner.hits,
            misses: inner.misses,
            hit_rate: if total > 0 {
                ((inner.hits as f64 / total as f64) * 10000.0).round() / 10000.0
            } else {
                0.0
            },
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn dirty(&self) -> bool {
        self.inner.lock().dirty
    }
}

pub fn cache_path(cache_dir: &Path, name: &str) -> PathBuf {
    cache_dir.join(name)
}
