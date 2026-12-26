use std::time::Duration;

use marketlib_core::{Error, Result};
use tokio::{sync::Mutex, time::Instant};

const ATTEMPTS: u32 = 3;
/// A longer requested wait is left to the caller.
const MAX_WAIT: Duration = Duration::from_secs(30);

/// Paced GET requests with retries. Pagination makes many requests per fetch,
/// so both are handled per request here.
pub struct Http {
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
            name,
            client,
            base_url,
            interval,
            last: Mutex::new(None),
        })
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
        let response = self
            .client
            .get(url)
            .query(query)
            .send()
            .await
            .map_err(transient)?;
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
        for attempt in 1.. {
            match self.once(path, query, subject).await {
                Err((Error::Transient(_), wait))
                    if attempt < ATTEMPTS && wait.is_none_or(|w| w <= MAX_WAIT) =>
                {
                    tokio::time::sleep(wait.unwrap_or(delay)).await;
                    delay *= 2;
                }
                done => return done.map_err(|(e, _)| e),
            }
        }
        unreachable!("the last attempt always returns")
    }
}
