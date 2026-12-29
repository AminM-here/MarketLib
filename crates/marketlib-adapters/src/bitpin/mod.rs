//! Public market data from Bitpin. <https://docs.bitpin.ir>
//!
//! Endpoints and limits follow Bitpin's SDK specification:
//! <https://github.com/bitpin-dev/bitpin-sdk>. Trades are the latest only.

use std::time::Duration;

use async_trait::async_trait;
use marketlib_core::{
    Adapter, Bar, Capabilities, Error, Instrument, OrderBook, ProviderId, Resolution, Result, TimeRange,
    Timestamp, Trade,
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
/// Longer candles are built from these, so they always align to UTC.
const RESOLUTIONS: [u32; 5] = [60, 300, 900, 1_800, 3_600];
const CANDLES_PER_REQUEST: u32 = 10_000;
/// Most levels per side the order book endpoint returns.
const MAX_DEPTH: usize = 50;

pub struct Bitpin {
    http: Http,
    /// Trades and order books have a lower rate limit.
    limited: Http,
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

#[derive(Deserialize)]
struct RawCandle {
    /// Unix seconds.
    ts: Box<RawValue>,
    open: Box<RawValue>,
    high: Box<RawValue>,
    low: Box<RawValue>,
    close: Box<RawValue>,
    volume: Box<RawValue>,
}

fn candle(raw: &RawCandle, resolution: Resolution) -> Result<Bar> {
    let seconds = price(raw.ts.get())?.0;
    let time = Timestamp(i64::try_from(seconds / 1_000).map_err(bad)?);
    if time.align_down(resolution) != time {
        return Err(bad("candle not aligned to UTC"));
    }
    Ok(Bar {
        time,
        open: price(raw.open.get())?,
        high: price(raw.high.get())?,
        low: price(raw.low.get())?,
        close: price(raw.close.get())?,
        volume: quantity(raw.volume.get())?,
    })
}

fn bad(e: impl std::fmt::Display) -> Error {
    Error::Provider(format!("unexpected Bitpin response: {e}"))
}

impl Bitpin {
    pub fn new() -> Result<Self> {
        // 300 candle and 60 trade or order book requests a minute.
        Self::with_base_url(BASE_URL, Duration::from_millis(350))
    }

    /// For another Bitpin domain, a proxy or a test server.
    pub fn with_base_url(base_url: impl Into<String>, interval: Duration) -> Result<Self> {
        let base_url = base_url.into();
        Ok(Self {
            http: Http::new("Bitpin", base_url.clone(), interval)?,
            limited: Http::new("Bitpin", base_url, interval * 3)?,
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
        caps.bars = RESOLUTIONS
            .iter()
            .filter_map(|s| Resolution::from_secs(*s).ok())
            .collect();
        caps.book_depth = Some(MAX_DEPTH);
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

    async fn fetch_bars(
        &self,
        instrument: &Instrument,
        resolution: Resolution,
        range: TimeRange,
    ) -> Result<Vec<Bar>> {
        if !RESOLUTIONS.contains(&resolution.secs()) {
            return Err(Error::Invalid(format!(
                "Bitpin: no {}s candles",
                resolution.secs()
            )));
        }
        let (base, quote) = pair(instrument)?;
        let seconds = |t: Timestamp| t.0.div_euclid(Timestamp::from_secs(1).0);
        let code = match resolution.secs() {
            3_600 => "1h".to_string(),
            secs => format!("{}m", secs / 60),
        };
        let mut bars = Vec::new();
        for piece in range.split(resolution.duration() * CANDLES_PER_REQUEST) {
            let query = [
                ("symbol", format!("{base}_{quote}")),
                ("res", code.clone()),
                ("from", seconds(piece.start).to_string()),
                ("to", seconds(piece.end).to_string()),
            ];
            let body = self
                .http
                .get("/api/v1/mkt/candles/", &query, instrument.as_str())
                .await?;
            let rows: Vec<RawCandle> = serde_json::from_str(&body).map_err(bad)?;
            for row in &rows {
                let bar = candle(row, resolution)?;
                if piece.contains(bar.time) {
                    bars.push(bar);
                }
            }
        }
        bars.sort_by_key(|b| b.time);
        Ok(bars)
    }

    async fn order_book(&self, instrument: &Instrument, depth: usize) -> Result<OrderBook> {
        let (base, quote) = pair(instrument)?;
        let path = format!("/api/v1/mth/orderbook/{base}_{quote}/");
        let query = [("limit", depth.min(MAX_DEPTH).to_string())];
        let body = self.limited.get(&path, &query, instrument.as_str()).await?;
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
        let body = self.limited.get(&path, &[], instrument.as_str()).await?;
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
