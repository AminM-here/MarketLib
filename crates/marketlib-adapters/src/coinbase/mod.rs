//! Public market data from the Coinbase Exchange REST API. No API key needed.
//!
//! <https://docs.cdp.coinbase.com/api-reference/exchange-api/rest-api/products/get-product-candles>

mod live;
mod parse;
mod trades;

use std::{collections::HashMap, sync::Mutex, time::Duration};

use crate::common::http;
use async_trait::async_trait;
use futures::stream::BoxStream;
use marketlib_core::{
    Adapter, Bar, Capabilities, Channel, Error, Feed, Instrument, InstrumentInfo, OrderBook, ProviderId,
    Resolution, Result, TimeRange, Timestamp, Trade,
};

const BASE_URL: &str = "https://api.exchange.coinbase.com";
const CANDLES_PER_REQUEST: u32 = 300;
/// Candle lengths Coinbase serves, in seconds.
const GRANULARITIES: [u32; 6] = [60, 300, 900, 3_600, 21_600, 86_400];

pub struct Coinbase {
    http: http::Http,
    feed_url: String,
    /// Trade ids with known times per product, to shorten later searches.
    anchors: Mutex<HashMap<String, trades::Anchors>>,
}

/// `BTC/USD` is `BTC-USD` at Coinbase.
fn product(instrument: &Instrument) -> Result<String> {
    let id = instrument.0.replace('/', "-");
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        Ok(id)
    } else {
        Err(Error::UnknownInstrument(instrument.0.clone()))
    }
}

fn seconds(time: Timestamp) -> i64 {
    time.0.div_euclid(Timestamp::from_secs(1).0)
}

impl Coinbase {
    pub fn new() -> Result<Self> {
        Self::with_base_url(BASE_URL, Duration::from_millis(125))
    }

    /// For a proxy or a test server. `interval` is the pause between requests.
    pub fn with_base_url(base_url: impl Into<String>, interval: Duration) -> Result<Self> {
        Ok(Self {
            http: http::Http::new("Coinbase", base_url.into(), interval)?,
            feed_url: live::FEED_URL.into(),
            anchors: Default::default(),
        })
    }
}

impl Coinbase {
    /// Replaces the WebSocket address, for a proxy or a test server.
    pub fn with_feed_url(mut self, url: impl Into<String>) -> Self {
        self.feed_url = url.into();
        self
    }
}

#[async_trait]
impl Adapter for Coinbase {
    fn id(&self) -> ProviderId {
        ProviderId::new("coinbase")
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::default();
        caps.bars = GRANULARITIES
            .iter()
            .filter_map(|s| Resolution::from_secs(*s).ok())
            .collect();
        caps.trades = true;
        caps.retries_requests = true;
        caps.channels = vec![Channel::Trades, Channel::Quotes, Channel::Book];
        // A safety margin so late data is not cached as complete.
        caps.publish_delay = Duration::from_secs(10);
        caps
    }

    async fn instruments(&self) -> Result<Vec<Instrument>> {
        let body = self.http.get("/products", &[], "products").await?;
        parse::instruments(&body)
    }

    async fn instrument(&self, instrument: &Instrument) -> Result<InstrumentInfo> {
        let path = format!("/products/{}", product(instrument)?);
        let body = self.http.get(&path, &[], &instrument.0).await?;
        parse::rules(&body, instrument)
    }

    async fn order_book(&self, instrument: &Instrument, depth: usize) -> Result<OrderBook> {
        let path = format!("/products/{}/book", product(instrument)?);
        let query = [("level", "2".to_string())];
        let body = self.http.get(&path, &query, &instrument.0).await?;
        parse::book(&body, depth)
    }

    async fn stream(
        &self,
        instruments: &[Instrument],
        channels: &[Channel],
    ) -> Result<BoxStream<'static, Result<Feed>>> {
        live::connect(&self.feed_url, instruments, channels).await
    }

    async fn fetch_bars(
        &self,
        instrument: &Instrument,
        resolution: Resolution,
        range: TimeRange,
    ) -> Result<Vec<Bar>> {
        if !GRANULARITIES.contains(&resolution.secs()) {
            return Err(Error::Invalid(format!(
                "Coinbase has no {}s candles",
                resolution.secs()
            )));
        }
        let path = format!("/products/{}/candles", product(instrument)?);
        let mut bars = Vec::new();
        for piece in range.split(resolution.duration() * CANDLES_PER_REQUEST) {
            // Coinbase includes both ends.
            let last = seconds(piece.end) - i64::from(resolution.secs());
            let query = [
                ("granularity", resolution.secs().to_string()),
                ("start", seconds(piece.start).to_string()),
                ("end", last.max(seconds(piece.start)).to_string()),
            ];
            let body = self.http.get(&path, &query, &instrument.0).await?;
            bars.extend(
                parse::candles(&body)?
                    .into_iter()
                    .filter(|b| piece.contains(b.time)),
            );
        }
        bars.sort_by_key(|b| b.time);
        Ok(bars)
    }

    async fn fetch_trades(&self, instrument: &Instrument, range: TimeRange) -> Result<Vec<Trade>> {
        self.trades_in(&product(instrument)?, &instrument.0, range).await
    }
}
