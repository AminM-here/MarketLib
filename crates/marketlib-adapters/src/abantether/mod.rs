//! Aban Tether is a broker: it quotes its own prices and has no order book.
//!
//! Only hourly USDT/IRT candles are read, from the chart feed its website uses.
//! That feed is not part of the documented API (<https://docs.abantether.com>)
//! and may change without notice.

use std::time::Duration;

use async_trait::async_trait;
use marketlib_core::{
    Adapter, Bar, Capabilities, Error, Instrument, ProviderId, Resolution, Result, TimeRange,
};

use crate::common::{auth::Auth, env, http::Http, trading_pairs::pair, udf};

const BASE_URL: &str = "https://api.abantether.ir";

pub struct AbanTether {
    http: Http,
}

impl AbanTether {
    pub fn new() -> Result<Self> {
        Self::with_base_url(BASE_URL, Duration::from_secs(1))
    }

    pub fn with_base_url(base_url: impl Into<String>, interval: Duration) -> Result<Self> {
        Ok(Self {
            http: Http::new("Aban Tether", base_url.into(), interval)?,
        })
    }

    /// Reads `ABANTETHER_API_KEY` if set.
    pub fn from_env() -> Result<Self> {
        match env::var("ABANTETHER_API_KEY") {
            Some(key) => Self::new()?.with_token(&key),
            None => Self::new(),
        }
    }

    /// Aban Tether takes the key without a `Bearer` prefix.
    pub fn with_token(mut self, api_key: &str) -> Result<Self> {
        self.http
            .authorize(Auth::header("authorization", api_key.trim())?)?;
        Ok(self)
    }
}

fn market() -> Result<Instrument> {
    Instrument::new("USDT/IRT")
}

#[async_trait]
impl Adapter for AbanTether {
    fn id(&self) -> ProviderId {
        ProviderId::new("abantether")
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::default();
        caps.bars = vec![Resolution::HOUR];
        caps.retries_requests = true;
        caps.publish_delay = Duration::from_secs(10);
        caps
    }

    async fn instruments(&self) -> Result<Vec<Instrument>> {
        Ok(vec![market()?])
    }

    async fn fetch_bars(
        &self,
        instrument: &Instrument,
        resolution: Resolution,
        range: TimeRange,
    ) -> Result<Vec<Bar>> {
        pair(instrument)?;
        if *instrument != market()? {
            return Err(Error::UnknownInstrument(instrument.to_string()));
        }
        if resolution != Resolution::HOUR {
            return Err(Error::Invalid("Aban Tether: only hourly candles".into()));
        }
        let quirks = udf::Quirks {
            volume_optional: true,
            ..Default::default()
        };
        let path = "/otc_reporting/tradingview/history";
        udf::candles(
            &self.http, path, "USDT/IRT", instrument, resolution, range, quirks,
        )
        .await
    }
}
