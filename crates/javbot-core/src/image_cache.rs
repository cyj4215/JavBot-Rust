use crate::health::{source_fail, source_ok};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::Duration;
use std::time::SystemTime;

const DEFAULT_MAX_BYTES: i64 = 256 * 1024 * 1024;
const DEFAULT_MAX_MEMORY_ENTRIES: usize = 200;
const SUFFIX: &str = ".img";

pub fn is_valid_image_bytes(data: &[u8]) -> bool {
    if data.is_empty() {
        return false;
    }
    if data.starts_with(b"RIFF") {
        return data.len() >= 12 && &data[8..12] == b"WEBP";
    }
    data.starts_with(&[0xff, 0xd8, 0xff])
        || data.starts_with(b"\x89PNG\r\n\x1a\n")
        || data.starts_with(b"GIF87a")
        || data.starts_with(b"GIF89a")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_image_magic_bytes() {
        assert!(!is_valid_image_bytes(b""));
        assert!(!is_valid_image_bytes(b"<html>blocked</html>"));
        assert!(is_valid_image_bytes(b"\xff\xd8\xff\xe0rest"));
        assert!(is_valid_image_bytes(b"\x89PNG\r\n\x1a\nrest"));
        assert!(is_valid_image_bytes(b"GIF89arest"));
        assert!(is_valid_image_bytes(b"RIFF1234WEBPrest"));
        assert!(!is_valid_image_bytes(b"RIFF1234AVI "));
    }

    #[tokio::test]
    async fn download_updates_images_source_health() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let mut png = vec![0u8; 600];
        png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = png.clone();
        let server = tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes()).await;
            let _ = stream.write_all(&body).await;
            let _ = stream.shutdown().await;
        });
        let url = format!("http://{addr}/cover.png");
        let downloaded = download_with_reqwest(&url, "", 5).await.unwrap();
        assert_eq!(downloaded.len(), 600);
        let ok_entry = crate::health::source_snapshot()
            .into_iter()
            .find(|entry| entry.source == "images")
            .expect("images status recorded");
        assert!(ok_entry.error.is_none());
        server.abort();

        assert!(download_with_reqwest("not-a-url", "", 1).await.is_none());
        let failed_entry = crate::health::source_snapshot()
            .into_iter()
            .find(|entry| entry.source == "images")
            .expect("images failure recorded");
        assert!(failed_entry.error.is_some());
    }
}

fn referer_for(url: &str) -> String {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_default();
    if host.is_empty() {
        "https://www.javbus.com/".to_string()
    } else {
        format!("https://{host}/")
    }
}

async fn download_with_reqwest(url: &str, proxy_addr: &str, timeout_secs: u64) -> Option<Vec<u8>> {
    let downloaded = async {
        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(timeout_secs));
        if !proxy_addr.trim().is_empty()
            && let Ok(proxy) = reqwest::Proxy::all(proxy_addr)
        {
            builder = builder.proxy(proxy);
        }
        let client = builder.build().ok()?;
        let referer = referer_for(url);
        let resp = client
            .get(url)
            .header("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .header("Accept", "image/avif,image/webp,image/apng,image/*,*/*;q=0.8")
            .header("Referer", referer)
            .send()
            .await
            .ok()?;
        if resp.status() != reqwest::StatusCode::OK {
            return None;
        }
        let bytes = resp.bytes().await.ok()?.to_vec();
        if bytes.len() <= 512 || !is_valid_image_bytes(&bytes) {
            return None;
        }
        Some(bytes)
    }
    .await;
    if downloaded.is_some() {
        source_ok("images");
    } else {
        tracing::warn!("reqwest 图片下载失败: {}", short_url(url));
        source_fail("images", "download failed");
    }
    downloaded
}

fn short_url(url: &str) -> String {
    url.chars().take(100).collect()
}

async fn download_with_curl(url: &str, proxy_addr: &str) -> Option<Vec<u8>> {
    let downloaded = async {
        let mut cmd = tokio::process::Command::new(crate::services::http::curl_program());
        cmd.arg("-sL").arg("--max-time").arg("20");
        if !proxy_addr.trim().is_empty() {
            cmd.arg("-x").arg(proxy_addr);
        }
        cmd.arg("-H").arg("User-Agent: Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .arg("-H").arg("Accept: image/avif,image/webp,image/apng,image/*,*/*;q=0.8")
            .arg("-H").arg("Accept-Language: zh-CN,zh;q=0.9,en;q=0.8")
            .arg("-H").arg(format!("Referer: {}", referer_for(url)))
            .arg(url);
        let output = cmd.output().await.ok()?;
        if !output.status.success() {
            return None;
        }
        let bytes = output.stdout;
        if bytes.len() <= 512 || !is_valid_image_bytes(&bytes) {
            return None;
        }
        Some(bytes)
    }
    .await;
    if downloaded.is_some() {
        source_ok("images");
    } else {
        tracing::warn!("curl 图片下载失败: {}", short_url(url));
        source_fail("images", "download failed");
    }
    downloaded
}

struct CoverState {
    memory: HashMap<String, Vec<u8>>,
    memory_order: VecDeque<String>,
    disk: HashMap<String, u64>,
    disk_order: VecDeque<String>,
    disk_bytes: i64,
}

pub struct CoverCache {
    pub root: PathBuf,
    pub max_bytes: i64,
    pub max_memory_entries: usize,
    state: Mutex<CoverState>,
}

impl CoverCache {
    pub fn new(root: impl Into<PathBuf>, max_bytes: i64, max_memory_entries: usize) -> Self {
        let cache = Self {
            root: root.into(),
            max_bytes: max_bytes.max(1),
            max_memory_entries: max_memory_entries.max(1),
            state: Mutex::new(CoverState {
                memory: HashMap::new(),
                memory_order: VecDeque::new(),
                disk: HashMap::new(),
                disk_order: VecDeque::new(),
                disk_bytes: 0,
            }),
        };
        cache.scan();
        cache
    }

    pub fn from_env() -> Self {
        let root = std::env::var("COVER_CACHE_DIR")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap_or_default()
                    .join("data")
                    .join("covers")
            });
        let max_bytes = std::env::var("COVER_CACHE_MAX_MB")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| *v > 0.0)
            .map(|mb| (mb * 1024.0 * 1024.0) as i64)
            .unwrap_or(DEFAULT_MAX_BYTES);
        Self::new(root, max_bytes, DEFAULT_MAX_MEMORY_ENTRIES)
    }

    fn scan(&self) {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return;
        };
        let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some(SUFFIX.trim_start_matches('.')) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((path, modified, meta.len()));
        }
        files.sort_by_key(|(_, modified, _)| *modified);
        let mut state = self.state.lock();
        for (path, _, size) in files {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                state.disk.insert(name.to_string(), size);
                state.disk_order.push_back(name.to_string());
                state.disk_bytes += size as i64;
            }
        }
    }

    fn file_name(url: &str) -> String {
        let digest = Sha256::digest(url.as_bytes());
        format!("{}{}", hex::encode(digest), SUFFIX)
    }

    fn memory_get(&self, url: &str) -> Option<Vec<u8>> {
        let mut state = self.state.lock();
        let data = state.memory.remove(url)?;
        state.memory_order.retain(|u| u != url);
        state.memory_order.push_back(url.to_string());
        state.memory.insert(url.to_string(), data.clone());
        Some(data)
    }

    fn memory_put(&self, url: &str, data: &[u8]) {
        let mut state = self.state.lock();
        state.memory.insert(url.to_string(), data.to_vec());
        state.memory_order.retain(|u| u != url);
        state.memory_order.push_back(url.to_string());
        while state.memory.len() > self.max_memory_entries {
            let Some(oldest) = state.memory_order.pop_front() else {
                break;
            };
            state.memory.remove(&oldest);
        }
    }

    async fn read_disk(&self, url: &str) -> Option<Vec<u8>> {
        let path = self.root.join(Self::file_name(url));
        let data = tokio::fs::read(path).await.ok()?;
        if data.is_empty() { None } else { Some(data) }
    }

    async fn write_disk(&self, url: &str, data: &[u8]) {
        let name = Self::file_name(url);
        let path = self.root.join(&name);
        let Ok(()) = tokio::fs::create_dir_all(&self.root).await else {
            return;
        };
        let temp = self
            .root
            .join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
        let write_result = async {
            use tokio::io::AsyncWriteExt;
            let mut file = tokio::fs::File::create(&temp).await?;
            file.write_all(data).await?;
            file.flush().await?;
            tokio::fs::rename(&temp, &path).await?;
            Ok::<(), std::io::Error>(())
        }
        .await;
        if write_result.is_err() {
            let _ = tokio::fs::remove_file(&temp).await;
            return;
        }
        let mut to_remove: Vec<String> = Vec::new();
        {
            let mut state = self.state.lock();
            if let Some(previous) = state.disk.remove(&name) {
                state.disk_bytes -= previous as i64;
            }
            state.disk_order.retain(|n| n != &name);
            state.disk_order.push_back(name);
            state.disk.insert(Self::file_name(url), data.len() as u64);
            state.disk_bytes += data.len() as i64;
            while state.disk_bytes > self.max_bytes && state.disk.len() > 1 {
                let Some(oldest) = state.disk_order.pop_front() else {
                    break;
                };
                if let Some(size) = state.disk.remove(&oldest) {
                    state.disk_bytes -= size as i64;
                    to_remove.push(oldest);
                }
            }
        }
        for oldest in to_remove {
            let _ = tokio::fs::remove_file(self.root.join(oldest)).await;
        }
    }

    pub async fn get_or_download(&self, url: &str, proxy_addr: &str) -> Option<Vec<u8>> {
        if url.is_empty() || !url.starts_with("http") {
            return None;
        }
        if let Some(data) = self.memory_get(url) {
            return Some(data);
        }
        if let Some(data) = self.read_disk(url).await {
            self.memory_put(url, &data);
            return Some(data);
        }
        let downloaded = download_with_reqwest(url, proxy_addr, 20)
            .await
            .or(download_with_curl(url, proxy_addr).await)?;
        if !is_valid_image_bytes(&downloaded) {
            return None;
        }
        self.memory_put(url, &downloaded);
        self.write_disk(url, &downloaded).await;
        Some(downloaded)
    }

    pub fn stats(&self) -> CoverCacheStats {
        let state = self.state.lock();
        CoverCacheStats {
            root: self.root.display().to_string(),
            memory_entries: state.memory.len(),
            disk_entries: state.disk.len(),
            disk_bytes: state.disk_bytes,
            max_bytes: self.max_bytes,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CoverCacheStats {
    pub root: String,
    pub memory_entries: usize,
    pub disk_entries: usize,
    pub disk_bytes: i64,
    pub max_bytes: i64,
}
