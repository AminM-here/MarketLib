//! API tokens. Values are never logged, cached or put into errors.

// Which parts are used depends on the enabled providers.
#![allow(dead_code)]

use std::sync::Arc;

use marketlib_core::{Error, Result};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use tokio::sync::Mutex;

/// Exchanges a key and secret for a short-lived token.
pub struct Login {
    pub url: String,
    pub body: serde_json::Value,
    /// JSON pointer to the token in the reply.
    pub token_at: &'static str,
    /// Header carrying `Bearer <token>`.
    pub header: &'static str,
}

#[derive(Default)]
pub struct Auth {
    /// Sent with every request.
    fixed: HeaderMap,
    login: Option<Login>,
    token: Mutex<Option<HeaderValue>>,
}

fn secret(value: &str) -> Result<HeaderValue> {
    let mut header = HeaderValue::from_str(value)
        .ok()
        .filter(|_| !value.trim().is_empty())
        .ok_or_else(|| Error::Invalid("API token is empty or has invalid characters".into()))?;
    header.set_sensitive(true);
    Ok(header)
}

/// Credentials only travel encrypted, or to this machine.
pub fn check_url(url: &str) -> Result<()> {
    let local = ["http://127.0.0.1:", "http://localhost:"];
    if url.starts_with("https://") || local.iter().any(|p| url.starts_with(p)) {
        Ok(())
    } else {
        Err(Error::Invalid("API tokens require an https address".into()))
    }
}

impl Auth {
    pub fn header(name: &'static str, value: &str) -> Result<Arc<Self>> {
        let mut auth = Self::default();
        auth.fixed.insert(HeaderName::from_static(name), secret(value)?);
        Ok(Arc::new(auth))
    }

    #[cfg(any(feature = "bitpin", feature = "ramzinex"))]
    pub fn login(login: Login, fixed: &[(&'static str, &str)]) -> Result<Arc<Self>> {
        check_url(&login.url)?;
        let mut auth = Self {
            login: Some(login),
            ..Self::default()
        };
        for (name, value) in fixed {
            auth.fixed.insert(HeaderName::from_static(name), secret(value)?);
        }
        Ok(Arc::new(auth))
    }

    pub fn can_renew(&self) -> bool {
        self.login.is_some()
    }

    pub async fn forget(&self) {
        self.token.lock().await.take();
    }

    /// The headers for a request, logging in first if needed.
    pub async fn headers(&self, client: &reqwest::Client, provider: &str) -> Result<HeaderMap> {
        let mut headers = self.fixed.clone();
        let Some(login) = &self.login else {
            return Ok(headers);
        };
        let mut token = self.token.lock().await;
        if token.is_none() {
            let failed = || Error::Provider(format!("{provider} login failed; check the key and secret"));
            let unreachable = |_| Error::Transient(format!("{provider} login did not respond"));
            let response = client
                .post(&login.url)
                .json(&login.body)
                .send()
                .await
                .map_err(unreachable)?;
            let status = response.status();
            if status.as_u16() == 429 || status.is_server_error() {
                return Err(Error::Transient(format!("{provider} login returned {status}")));
            }
            if !status.is_success() {
                return Err(failed());
            }
            let body: serde_json::Value = response.json().await.map_err(|_| failed())?;
            let value = body
                .pointer(login.token_at)
                .and_then(|v| v.as_str())
                .ok_or_else(failed)?;
            *token = Some(secret(&format!("Bearer {value}"))?);
        }
        if let Some(value) = token.clone() {
            headers.insert(HeaderName::from_static(login.header), value);
        }
        Ok(headers)
    }
}
