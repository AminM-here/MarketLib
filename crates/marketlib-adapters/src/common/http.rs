use std::time::Duration;

use marketlib_core::{Error, Result};
use tokio::{sync::Mutex, time::Instant};

const ATTEMPTS: u32 = 3;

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

    async fn once(&self, path: &str, query: &[(&str, String)], subject: &str) -> Result<String> {
        self.pace().await;
        let transient = |e: reqwest::Error| Error::Transient(e.to_string());
        let url = format!("{}{path}", self.base_url);
        let response = self
            .client
            .get(url)
            .query(query)
            .send()
            .await
            .map_err(transient)?;
        let status = response.status();
        let body = response.text().await.map_err(transient)?;
        match status.as_u16() {
            200..=299 => Ok(body),
            404 => Err(Error::UnknownInstrument(subject.to_string())),
            429 | 500..=599 => Err(Error::Transient(format!("{} returned {status}", self.name))),
            _ => {
                let detail: String = body.chars().take(200).collect();
                Err(Error::Provider(format!(
                    "{} returned {status}: {detail}",
                    self.name
                )))
            }
        }
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)], subject: &str) -> Result<String> {
        let mut delay = Duration::from_millis(500);
        for _ in 1..ATTEMPTS {
            match self.once(path, query, subject).await {
                Err(Error::Transient(_)) => tokio::time::sleep(delay).await,
                done => return done,
            }
            delay *= 2;
        }
        self.once(path, query, subject).await
    }
}
