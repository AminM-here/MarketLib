//! Public market data from Nobitex. <https://apidocs.nobitex.ir>
//!
//! Nobitex lists trades in Rial and candle history in Toman. Both are returned
//! in Toman here, matching `IRT` on the other providers.

use std::time::Duration;

use async_trait::async_trait;
use marketlib_core::{
    Adapter, Bar, Capabilities, Error, Instrument, Price, ProviderId, Resolution, Result, TimeRange,
    Timestamp, Trade,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::common::{
    decimal::{price, quantity},
    http::Http,
    trading_pairs::{pair, recent_trades},
    udf,
};

const BASE_URL: &str = "https://apiv2.nobitex.ir";
/// Longer bars are built from these, so they always align to UTC.
const RESOLUTIONS: [u32; 5] = [60, 300, 900, 1_800, 3_600];

pub struct Nobitex {
    /// Endpoints have separate rate limits.
    candles: Http,
    other: Http,
}

#[derive(Deserialize)]
struct Trades {
    trades: Vec<RawTrade>,
}

#[derive(Deserialize)]
struct RawTrade {
    /// Milliseconds.
    time: i64,
    price: Box<RawValue>,
    volume: Box<RawValue>,
}

#[derive(Deserialize)]
struct Stats {
    stats: std::collections::BTreeMap<String, serde::de::IgnoredAny>,
}

fn bad(e: impl std::fmt::Display) -> Error {
    Error::Provider(format!("unexpected Nobitex response: {e}"))
}

impl Nobitex {
    pub fn new() -> Result<Self> {
        // 60 candle and 15 trade requests a minute.
        Self::with_base_url(BASE_URL, Duration::from_secs(1), Duration::from_secs(4))
    }

    pub fn with_base_url(
        base_url: impl Into<String>,
        candle_interval: Duration,
        interval: Duration,
    ) -> Result<Self> {
        let base_url = base_url.into();
        Ok(Self {
            candles: Http::new("Nobitex", base_url.clone(), candle_interval)?,
            other: Http::new("Nobitex", base_url, interval)?,
        })
    }
}

#[async_trait]
impl Adapter for Nobitex {
    fn id(&self) -> ProviderId {
        ProviderId::new("nobitex")
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::default();
        caps.bars = RESOLUTIONS
            .iter()
            .filter_map(|s| Resolution::from_secs(*s).ok())
            .collect();
        caps.trades = true;
        caps.retries_requests = true;
        caps.publish_delay = Duration::from_secs(10);
        caps
    }

    async fn instruments(&self) -> Result<Vec<Instrument>> {
        let body = self.other.get("/market/stats", &[], "stats").await?;
        let stats: Stats = serde_json::from_str(&body).map_err(bad)?;
        Ok(stats
            .stats
            .keys()
            .filter_map(|key| {
                let (base, quote) = key.split_once('-')?;
                let quote = match quote {
                    "rls" => "IRT",
                    "usdt" => "USDT",
                    _ => return None,
                };
                Some(Instrument::new(format!("{}/{quote}", base.to_uppercase())))
            })
            .collect())
    }

    async fn fetch_bars(
        &self,
        instrument: &Instrument,
        resolution: Resolution,
        range: TimeRange,
    ) -> Result<Vec<Bar>> {
        if !RESOLUTIONS.contains(&resolution.secs()) {
            return Err(Error::Invalid(format!(
                "Nobitex: no {}s candles",
                resolution.secs()
            )));
        }
        let (base, quote) = pair(instrument)?;
        let symbol = format!("{base}{quote}");
        udf::candles(
            &self.candles,
            "/market/udf/history",
            &symbol,
            instrument,
            resolution,
            range,
        )
        .await
    }

    async fn fetch_trades(&self, instrument: &Instrument, range: TimeRange) -> Result<Vec<Trade>> {
        let (base, quote) = pair(instrument)?;
        let path = format!("/v2/trades/{base}{quote}");
        let body = self.other.get(&path, &[], &instrument.0).await?;
        let data: Trades = serde_json::from_str(&body).map_err(bad)?;
        // Rial to Toman.
        let divisor = if quote == "IRT" { 10 } else { 1 };
        let trades = data
            .trades
            .iter()
            .map(|t| {
                Ok(Trade {
                    time: Timestamp(t.time.saturating_mul(1_000_000)),
                    price: Price(price(t.price.get())?.0 / divisor),
                    quantity: quantity(t.volume.get())?,
                    id: 0,
                })
            })
            .collect::<Result<_>>()?;
        recent_trades(trades, range)
    }
}
