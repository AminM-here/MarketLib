//! Public market data from Wallex. <https://api-docs.wallex.ir>
//!
//! Wallex calls Toman `TMN`; it is `IRT` here.

use std::{collections::BTreeMap, time::Duration};

use async_trait::async_trait;
use marketlib_core::{
    Adapter, Bar, Capabilities, Error, Instrument, OrderBook, ProviderId, Resolution, Result, TimeRange,
    Timestamp, Trade,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::common::{
    auth::Auth,
    book::{level, order_book},
    decimal::{price, quantity},
    env,
    http::Http,
    trading_pairs::{pair, recent_trades},
    udf,
};

const BASE_URL: &str = "https://api.wallex.ir";
const RESOLUTIONS: [u32; 2] = [60, 3_600];

pub struct Wallex {
    http: Http,
}

#[derive(Deserialize)]
struct Response<T> {
    result: T,
}

#[derive(Deserialize)]
struct Trades {
    #[serde(rename = "latestTrades")]
    latest: Vec<RawTrade>,
}

#[derive(Deserialize)]
struct RawTrade {
    timestamp: String,
    price: Box<RawValue>,
    quantity: Box<RawValue>,
}

#[derive(Deserialize)]
struct Markets {
    symbols: BTreeMap<String, Market>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Market {
    base_asset: String,
    quote_asset: String,
}

#[derive(Deserialize)]
struct Depth {
    bid: Vec<RawLevel>,
    ask: Vec<RawLevel>,
}

#[derive(Deserialize)]
struct RawLevel {
    price: Box<RawValue>,
    quantity: Box<RawValue>,
}

fn bad(e: impl std::fmt::Display) -> Error {
    Error::Provider(format!("unexpected Wallex response: {e}"))
}

fn symbol(instrument: &Instrument) -> Result<String> {
    let (base, quote) = pair(instrument)?;
    let quote = if quote == "IRT" { "TMN" } else { quote };
    Ok(format!("{base}{quote}"))
}

impl Wallex {
    /// Reads `WALLEX_API_KEY` if set.
    pub fn from_env() -> Result<Self> {
        match env::var("WALLEX_API_KEY") {
            Some(key) => Self::new()?.with_token(&key),
            None => Self::new(),
        }
    }

    pub fn with_token(mut self, api_key: &str) -> Result<Self> {
        self.http.authorize(Auth::header("x-api-key", api_key.trim())?)?;
        Ok(self)
    }

    pub fn new() -> Result<Self> {
        Self::with_base_url(BASE_URL, Duration::from_millis(200))
    }

    pub fn with_base_url(base_url: impl Into<String>, interval: Duration) -> Result<Self> {
        Ok(Self {
            http: Http::new("Wallex", base_url.into(), interval)?,
        })
    }
}

#[async_trait]
impl Adapter for Wallex {
    fn id(&self) -> ProviderId {
        ProviderId::new("wallex")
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
        let body = self.http.get("/v1/markets", &[], "markets").await?;
        let data: Response<Markets> = serde_json::from_str(&body).map_err(bad)?;
        Ok(data
            .result
            .symbols
            .values()
            .filter_map(|m| {
                let quote = match m.quote_asset.as_str() {
                    "TMN" => "IRT",
                    "USDT" => "USDT",
                    _ => return None,
                };
                Instrument::new(format!("{}/{quote}", m.base_asset)).ok()
            })
            .collect())
    }

    async fn order_book(&self, instrument: &Instrument, depth: usize) -> Result<OrderBook> {
        let query = [("symbol", symbol(instrument)?)];
        let body = self.http.get("/v1/depth", &query, instrument.as_str()).await?;
        let data: Response<Depth> = serde_json::from_str(&body).map_err(bad)?;
        let side = |rows: &[RawLevel]| {
            rows.iter()
                .map(|l| level(&l.price, &l.quantity, 1))
                .collect::<Result<Vec<_>>>()
        };
        order_book(side(&data.result.bid)?, side(&data.result.ask)?, depth, None)
    }

    async fn fetch_bars(
        &self,
        instrument: &Instrument,
        resolution: Resolution,
        range: TimeRange,
    ) -> Result<Vec<Bar>> {
        if !RESOLUTIONS.contains(&resolution.secs()) {
            return Err(Error::Invalid(format!(
                "Wallex: no {}s candles",
                resolution.secs()
            )));
        }
        let symbol = symbol(instrument)?;
        udf::candles(
            &self.http,
            "/v1/udf/history",
            &symbol,
            instrument,
            resolution,
            range,
            udf::Quirks::default(),
        )
        .await
    }

    async fn fetch_trades(&self, instrument: &Instrument, range: TimeRange) -> Result<Vec<Trade>> {
        let query = [("symbol", symbol(instrument)?)];
        let body = self.http.get("/v1/trades", &query, instrument.as_str()).await?;
        let data: Response<Trades> = serde_json::from_str(&body).map_err(bad)?;
        let trades = data
            .result
            .latest
            .iter()
            .map(|t| {
                let time = chrono::DateTime::parse_from_rfc3339(&t.timestamp).map_err(bad)?;
                Ok(Trade {
                    time: Timestamp(time.timestamp_nanos_opt().ok_or_else(|| bad(&t.timestamp))?),
                    price: price(t.price.get())?,
                    quantity: quantity(t.quantity.get())?,
                    id: 0,
                })
            })
            .collect::<Result<_>>()?;
        recent_trades(trades, range)
    }
}
