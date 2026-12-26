//! Public market data from Bitpin. <https://docs.bitpin.ir>
//!
//! Only latest trades are used: no documented candle history was found, so bars
//! are built from trades and reach back only as far as those do.

use std::time::Duration;

use async_trait::async_trait;
use marketlib_core::{
    Adapter, Capabilities, Error, Instrument, OrderBook, ProviderId, Result, TimeRange, Timestamp, Trade,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::common::{
    book::{level, order_book},
    decimal::{price, quantity},
    http::Http,
    trading_pairs::{pair, recent_trades},
};

const BASE_URL: &str = "https://api.bitpin.org";

pub struct Bitpin {
    http: Http,
}

#[derive(Deserialize)]
struct RawTrade {
    /// Unix seconds, possibly with a fraction.
    time: Box<RawValue>,
    price: Box<RawValue>,
    base_amount: Box<RawValue>,
}

#[derive(Deserialize)]
struct Ticker {
    symbol: String,
}

#[derive(Deserialize)]
struct RawBook {
    bids: Vec<(Box<RawValue>, Box<RawValue>)>,
    asks: Vec<(Box<RawValue>, Box<RawValue>)>,
}

fn bad(e: impl std::fmt::Display) -> Error {
    Error::Provider(format!("unexpected Bitpin response: {e}"))
}

impl Bitpin {
    pub fn new() -> Result<Self> {
        // Stays under 200 requests a minute.
        Self::with_base_url(BASE_URL, Duration::from_millis(350))
    }

    pub fn with_base_url(base_url: impl Into<String>, interval: Duration) -> Result<Self> {
        Ok(Self {
            http: Http::new("Bitpin", base_url.into(), interval)?,
        })
    }
}

#[async_trait]
impl Adapter for Bitpin {
    fn id(&self) -> ProviderId {
        ProviderId::new("bitpin")
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::default();
        caps.trades = true;
        caps.retries_requests = true;
        caps.publish_delay = Duration::from_secs(10);
        caps
    }

    async fn instruments(&self) -> Result<Vec<Instrument>> {
        let body = self.http.get("/api/v1/mkt/tickers/", &[], "tickers").await?;
        let rows: Vec<Ticker> = serde_json::from_str(&body).map_err(bad)?;
        Ok(rows
            .iter()
            .filter_map(|t| t.symbol.rsplit_once('_'))
            .filter(|(_, quote)| matches!(*quote, "IRT" | "USDT"))
            .filter_map(|(base, quote)| Instrument::new(format!("{base}/{quote}")).ok())
            .collect())
    }

    async fn order_book(&self, instrument: &Instrument, depth: usize) -> Result<OrderBook> {
        let (base, quote) = pair(instrument)?;
        let path = format!("/api/v1/mth/orderbook/{base}_{quote}/");
        let body = self.http.get(&path, &[], instrument.as_str()).await?;
        let data: RawBook = serde_json::from_str(&body).map_err(bad)?;
        let side = |rows: &[(Box<RawValue>, Box<RawValue>)]| {
            rows.iter()
                .map(|(p, q)| level(p, q, 1))
                .collect::<Result<Vec<_>>>()
        };
        order_book(side(&data.bids)?, side(&data.asks)?, depth, None)
    }

    async fn fetch_trades(&self, instrument: &Instrument, range: TimeRange) -> Result<Vec<Trade>> {
        let (base, quote) = pair(instrument)?;
        let path = format!("/api/v1/mth/matches/{base}_{quote}/");
        let body = self.http.get(&path, &[], instrument.as_str()).await?;
        let rows: Vec<RawTrade> = serde_json::from_str(&body).map_err(bad)?;
        let trades = rows
            .iter()
            .map(|t| {
                // Parsed as a decimal to keep the fraction exact.
                let seconds = price(t.time.get())?.0;
                let nanos = i64::try_from(seconds / 1_000).map_err(bad)?;
                Ok(Trade {
                    time: Timestamp(nanos),
                    price: price(t.price.get())?,
                    quantity: quantity(t.base_amount.get())?,
                    id: 0,
                })
            })
            .collect::<Result<_>>()?;
        recent_trades(trades, range)
    }
}
