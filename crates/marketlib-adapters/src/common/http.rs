use std::time::Duration;

use std::sync::Arc;

use marketlib_core::{Error, Result};
use tokio::{sync::Mutex, time::Instant};

use super::auth::{check_url, Auth};

const ATTEMPTS: u32 = 3;
/// A longer requested wait is left to the caller.
const MAX_WAIT: Duration = Duration::from_secs(30);

/// Paced GET requests with retries. Pagination makes many requests per fetch,
/// so both are handled per request here.
pub struct Http {
    auth: Option<Arc<Auth>>,
    /// Provider name used in error messages.
    name: &'static str,
    client: reqwest::Client,
    base_url: String,
    interval: Duration,
    last: Mutex<Option<Instant>>,
}

impl Http {
    pub fn new(name: &'static str, base_url: String, interval: Duration) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(concat!("marketlib/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| Error::Provider(e.to_string()))?;
        Ok(Self {
            auth: None,
            name,
            client,
            base_url,
            interval,
            last: Mutex::new(None),
        })
    }

    /// Sends these credentials from now on. Redirects are then not followed,
    /// so they cannot be forwarded to another host.
    #[allow(dead_code)] // Only providers that take tokens call this.
    pub fn authorize(&mut self, auth: Arc<Auth>) -> Result<()> {
        check_url(&self.base_url)?;
        self.client = reqwest::Client::builder()
            .user_agent(concat!("marketlib/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| Error::Provider(e.to_string()))?;
        self.auth = Some(auth);
        Ok(())
    }

    async fn pace(&self) {
        let mut last = self.last.lock().await;
        if let Some(at) = *last {
            tokio::time::sleep_until(at + self.interval).await;
        }
        *last = Some(Instant::now());
    }

    /// On a temporary failure, also returns the wait the server asked for.
    async fn once(
        &self,
        path: &str,
        query: &[(&str, String)],
        subject: &str,
    ) -> std::result::Result<String, (Error, Option<Duration>)> {
        self.pace().await;
        let transient = |e: reqwest::Error| (Error::Transient(e.to_string()), None);
        let url = format!("{}{path}", self.base_url);
        let mut request = self.client.get(url).query(query);
        if let Some(auth) = &self.auth {
            let headers = auth
                .headers(&self.client, self.name)
                .await
                .map_err(|e| (e, None))?;
            request = request.headers(headers);
        }
        let response = request.send().await.map_err(transient)?;
        let status = response.status();
        let wait = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .map(Duration::from_secs);
        let body = response.text().await.map_err(transient)?;
        match status.as_u16() {
            200..=299 => Ok(body),
            404 => Err((Error::UnknownInstrument(subject.to_string()), None)),
            // The body is left out, as it might repeat the token.
            401 | 403 if self.auth.is_some() => {
                let message = format!("{} rejected the credentials ({status})", self.name);
                Err((Error::Provider(message), None))
            }
            429 | 500..=599 => Err((Error::Transient(format!("{} returned {status}", self.name)), wait)),
            _ => {
                let detail: String = body.chars().take(200).collect();
                let message = format!("{} returned {status}: {detail}", self.name);
                Err((Error::Provider(message), None))
            }
        }
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)], subject: &str) -> Result<String> {
        let mut delay = Duration::from_millis(500);
        let mut renewed = false;
        let mut attempt = 1;
        loop {
            match self.once(path, query, subject).await {
                // A login token may have expired: get a new one, once.
                Err((Error::Provider(message), _))
                    if !renewed
                        && message.contains("rejected the credentials")
                        && self.auth.as_ref().is_some_and(|a| a.can_renew()) =>
                {
                    if let Some(auth) = &self.auth {
                        auth.forget().await;
                    }
                    renewed = true;
                }
                Err((Error::Transient(_), wait))
                    if attempt < ATTEMPTS && wait.is_none_or(|w| w <= MAX_WAIT) =>
                {
                    tokio::time::sleep(wait.unwrap_or(delay)).await;
                    delay *= 2;
                    attempt += 1;
                }
                done => return done.map_err(|(e, _)| e),
            }
        }
    }
}
