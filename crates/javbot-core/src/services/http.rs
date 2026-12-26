use crate::config::BotConfig;
use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Client, Method};
use std::sync::OnceLock;
use std::time::Duration;

/// Default timeout used for ordinary API/page requests.
pub const DEFAULT_TIMEOUT_SECS: u64 = 20;

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub text: String,
    pub bytes: Vec<u8>,
    pub url: String,
}

impl HttpResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Shared async HTTP client.
///
/// Wraps reqwest with an optional proxy, sensible timeouts and helpers for
/// text/bytes/JSON requests. Sites that block the OpenSSL/rustls fingerprint
/// (JavDb) additionally use the curl subprocess fallback exposed here.
#[derive(Clone)]
pub struct HttpClient {
    client: Client,
    proxy: String,
    default_timeout: Duration,
}

impl std::fmt::Debug for HttpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpClient")
            .field("proxy", &self.proxy)
            .field("default_timeout", &self.default_timeout)
            .finish()
    }
}

impl HttpClient {
    pub fn new(proxy: &str, timeout: Duration) -> Result<Self, String> {
        let proxy = proxy.trim().to_string();
        let mut builder = Client::builder()
            .timeout(timeout)
            .connect_timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(10);
        if !proxy.is_empty() {
            let p =
                reqwest::Proxy::all(&proxy).map_err(|e| format!("无效代理地址 '{proxy}': {e}"))?;
            builder = builder.proxy(p);
        }
        let client = builder
            .build()
            .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;
        Ok(Self {
            client,
            proxy,
            default_timeout: timeout,
        })
    }

    pub fn new_or_default(proxy: &str, timeout: Duration) -> Self {
        match Self::new(proxy, timeout) {
            Ok(c) => c,
            Err(err) => {
                tracing::warn!("HTTP 客户端初始化失败，将不使用代理: {err}");
                let client = Client::builder()
                    .timeout(timeout)
                    .connect_timeout(Duration::from_secs(10))
                    .build()
                    .unwrap_or_else(|_| Client::new());
                Self {
                    client,
                    proxy: String::new(),
                    default_timeout: timeout,
                }
            }
        }
    }

    pub fn from_config(config: &BotConfig) -> Result<Self, String> {
        Self::new(
            &config.proxy_addr,
            Duration::from_secs(DEFAULT_TIMEOUT_SECS),
        )
    }

    pub fn proxy(&self) -> &str {
        &self.proxy
    }

    pub fn default_timeout(&self) -> Duration {
        self.default_timeout
    }

    pub async fn request_raw(
        &self,
        method: Method,
        url: &str,
        params: &[(&str, &str)],
        headers: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<HttpResponse, String> {
        let mut req = self.client.request(method, url);
        if !params.is_empty() {
            req = req.query(params);
        }
        for (key, value) in headers {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(key.as_bytes()),
                HeaderValue::from_str(value),
            ) {
                req = req.header(name, val);
            }
        }
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        let resp = req.send().await.map_err(|e| format!("{e}"))?;
        let status = resp.status().as_u16();
        let final_url = resp.url().to_string();
        let bytes = resp.bytes().await.map_err(|e| format!("{e}"))?.to_vec();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        Ok(HttpResponse {
            status,
            text,
            bytes,
            url: final_url,
        })
    }

    pub async fn get_raw(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<HttpResponse, String> {
        self.request_raw(Method::GET, url, &[], headers, timeout)
            .await
    }

    pub async fn get_raw_with_query(
        &self,
        url: &str,
        params: &[(&str, &str)],
        headers: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<HttpResponse, String> {
        self.request_raw(Method::GET, url, params, headers, timeout)
            .await
    }

    pub async fn get_text(&self, url: &str) -> Result<String, String> {
        let resp = self.get_raw(url, &[], None).await?;
        if !resp.is_success() {
            return Err(format!("http {}", resp.status));
        }
        Ok(resp.text)
    }

    pub async fn get_text_with_headers(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<String, String> {
        let resp = self.get_raw(url, headers, None).await?;
        if !resp.is_success() {
            return Err(format!("http {}", resp.status));
        }
        Ok(resp.text)
    }

    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        let resp = self.get_raw(url, &[], None).await?;
        if !resp.is_success() {
            return Err(format!("http {}", resp.status));
        }
        Ok(resp.bytes)
    }

    pub async fn get_json(
        &self,
        url: &str,
        params: &[(&str, &str)],
        headers: &[(&str, &str)],
    ) -> Result<serde_json::Value, String> {
        let resp = self
            .get_raw_with_query(
                url,
                params,
                headers,
                Some(Duration::from_secs(DEFAULT_TIMEOUT_SECS)),
            )
            .await?;
        if !resp.is_success() {
            return Err(format!("http {}", resp.status));
        }
        serde_json::from_str(&resp.text).map_err(|e| format!("json parse error: {e}"))
    }

    /// Fetch a URL through curl (preferring curl-impersonate when installed).
    ///
    /// This is used as the TLS-fingerprint fallback for Cloudflare-protected
    /// sites (JavDb). Returns `None` on non-zero exit / timeout / error.
    pub async fn curl_get(
        &self,
        url: &str,
        timeout_secs: u64,
        headers: &[(&str, &str)],
    ) -> Option<String> {
        use tokio::process::Command;

        let timeout_secs = timeout_secs.max(1);
        let mut cmd = Command::new(curl_program());
        cmd.arg("-sL")
            .arg("--max-time")
            .arg(timeout_secs.to_string())
            .kill_on_drop(true);
        if !self.proxy.trim().is_empty() {
            cmd.arg("-x").arg(&self.proxy);
        }
        for (key, value) in headers {
            cmd.arg("-H").arg(format!("{key}: {value}"));
        }
        cmd.arg(url);
        let fut = cmd.output();
        let output = match tokio::time::timeout(Duration::from_secs(timeout_secs + 5), fut).await {
            Ok(Ok(out)) => out,
            Ok(Err(err)) => {
                tracing::warn!("curl error: {err} for {}", short_url(url));
                return None;
            }
            Err(_) => {
                tracing::warn!("curl timeout: {}", short_url(url));
                return None;
            }
        };
        if !output.status.success() {
            tracing::warn!(
                "curl failed (rc={}): {}",
                output.status.code().unwrap_or(-1),
                short_url(url)
            );
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

/// Prefer a curl-impersonate binary when present in PATH for browser-like TLS.
pub fn curl_program() -> String {
    static PROGRAM: OnceLock<String> = OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            let path = std::env::var_os("PATH").unwrap_or_default();
            for candidate in [
                "curl-impersonate-chrome",
                "curl-impersonate",
                "curl_chrome116",
            ] {
                if std::env::split_paths(&path).any(|dir| dir.join(candidate).is_file()) {
                    return candidate.to_string();
                }
            }
            "curl".to_string()
        })
        .clone()
}

fn short_url(url: &str) -> String {
    url.chars().take(100).collect()
}
