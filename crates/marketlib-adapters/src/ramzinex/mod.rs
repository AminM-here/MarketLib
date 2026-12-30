//! Public market data from Ramzinex. <https://docs.ramzinex.ir>
//!
//! Formats follow the community SDK <https://github.com/darhelm/go-ramzinex>.
//! Rial prices are returned in Toman.

use std::{collections::HashMap, sync::Arc, time::Duration};

use async_trait::async_trait;
use marketlib_core::{
    Adapter, Bar, Capabilities, Error, Instrument, OrderBook, Price, ProviderId, Resolution, Result,
    TimeRange, Timestamp, Trade,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use tokio::sync::Mutex;

use crate::common::{
    auth::{Auth, Login},
    book::{level, order_book},
    decimal::{price, quantity},
    env,
    http::Http,
    trading_pairs::{pair, recent_trades},
    udf,
};

const BASE_URL: &str = "https://api.ramzinex.ir/exchange/api";
const MARKET_URL: &str = "https://publicapi.ramzinex.ir/exchange/api";
/// Hourly candles start on Tehran's half hour, so longer bars are built here.
const RESOLUTIONS: [u32; 4] = [60, 300, 900, 1_800];

#[derive(Clone)]
struct Market {
    id: u64,
    /// Name used by the candle feed.
    chart: String,
    /// Rial per returned unit.
    divisor: i128,
}

pub struct Ramzinex {
    main: Http,
    market: Http,
    base_url: String,
    markets: Mutex<HashMap<String, Market>>,
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
}

#[derive(Deserialize)]
struct Pairs {
    pairs: Vec<RawPair>,
}

#[derive(Deserialize)]
struct RawPair {
    id: u64,
    base_currency: Currency,
    quote_currency: Currency,
    trading_chart_settings: Chart,
}

#[derive(Deserialize)]
struct Currency {
    symbol: Symbol,
}

#[derive(Deserialize)]
struct Symbol {
    en: String,
}

#[derive(Deserialize)]
struct Chart {
    ramzinex: String,
}

#[derive(Deserialize)]
struct RawBook {
    buys: Vec<Vec<Box<RawValue>>>,
    sells: Vec<Vec<Box<RawValue>>>,
}

fn bad(e: impl std::fmt::Display) -> Error {
    Error::Provider(format!("unexpected Ramzinex response: {e}"))
}

impl Ramzinex {
    pub fn new() -> Result<Self> {
        Self::with_base_url(BASE_URL, MARKET_URL, Duration::from_millis(500))
    }

    pub fn with_base_url(
        base_url: impl Into<String>,
        market_url: impl Into<String>,
        interval: Duration,
    ) -> Result<Self> {
        let base_url = base_url.into();
        Ok(Self {
            main: Http::new("Ramzinex", base_url.clone(), interval)?,
            market: Http::new("Ramzinex", market_url.into(), interval)?,
            base_url,
            markets: Default::default(),
        })
    }

    /// Reads `RAMZINEX_API_KEY` and `RAMZINEX_SECRET` if both are set.
    pub fn from_env() -> Result<Self> {
        match (env::var("RAMZINEX_API_KEY"), env::var("RAMZINEX_SECRET")) {
            (Some(key), Some(secret)) => Self::new()?.with_credentials(&key, &secret),
            (None, None) => Self::new(),
            _ => Err(Error::Invalid(
                "set both RAMZINEX_API_KEY and RAMZINEX_SECRET".into(),
            )),
        }
    }

    pub fn with_credentials(mut self, api_key: &str, secret: &str) -> Result<Self> {
        let login = Login {
            url: format!("{}/v1.0/exchange/auth/api_key/getToken", self.base_url),
            body: serde_json::json!({ "api_key": api_key, "secret": secret }),
            token_at: "/data/token",
            header: "authorization2",
        };
        let auth: Arc<Auth> = Auth::login(login, &[("x-api-key", api_key)])?;
        self.main.authorize(auth.clone())?;
        self.market.authorize(auth)?;
        Ok(self)
    }

    async fn load_markets(&self) -> Result<HashMap<String, Market>> {
        let body = self.main.get("/v2.0/exchange/pairs", &[], "pairs").await?;
        let reply: Envelope<Pairs> = serde_json::from_str(&body).map_err(bad)?;
        Ok(reply
            .data
            .pairs
            .into_iter()
            .filter_map(|p| {
                let (quote, divisor) = match p.quote_currency.symbol.en.as_str() {
                    "irr" => ("IRT", 10),
                    "usdt" => ("USDT", 1),
                    _ => return None,
                };
                let name = format!("{}/{quote}", p.base_currency.symbol.en);
                let instrument = Instrument::new(name).ok()?;
                let market = Market {
                    id: p.id,
                    chart: p.trading_chart_settings.ramzinex,
                    divisor,
                };
                Some((instrument.as_str().to_string(), market))
            })
            .collect())
    }

    async fn find(&self, instrument: &Instrument) -> Result<Market> {
        pair(instrument)?;
        let mut markets = self.markets.lock().await;
        if !markets.contains_key(instrument.as_str()) {
            *markets = self.load_markets().await?;
        }
        let found = markets.get(instrument.as_str()).cloned();
        found.ok_or_else(|| Error::UnknownInstrument(instrument.to_string()))
    }
}

#[async_trait]
impl Adapter for Ramzinex {
    fn id(&self) -> ProviderId {
        ProviderId::new("ramzinex")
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
        let mut all: Vec<Instrument> = self
            .load_markets()
            .await?
            .keys()
            .filter_map(|k| Instrument::new(k).ok())
            .collect();
        all.sort();
        Ok(all)
    }

    async fn fetch_bars(
        &self,
        instrument: &Instrument,
        resolution: Resolution,
        range: TimeRange,
    ) -> Result<Vec<Bar>> {
        if !RESOLUTIONS.contains(&resolution.secs()) {
            return Err(Error::Invalid(format!(
                "Ramzinex: no {}s candles",
                resolution.secs()
            )));
        }
        let market = self.find(instrument).await?;
        let quirks = udf::Quirks {
            late_seconds: 5,
            ..Default::default()
        };
        let mut bars = udf::candles(
            &self.market,
            "/v1.0/exchange/chart/tv/history",
            &market.chart,
            instrument,
            resolution,
            range,
            quirks,
        )
        .await?;
        for bar in &mut bars {
            for value in [&mut bar.open, &mut bar.high, &mut bar.low, &mut bar.close] {
                *value = Price(value.0 / market.divisor);
            }
        }
        Ok(bars)
    }

    async fn fetch_trades(&self, instrument: &Instrument, range: TimeRange) -> Result<Vec<Trade>> {
        let market = self.find(instrument).await?;
        let path = format!("/v1.0/exchange/orderbooks/{}/trades", market.id);
        let body = self.market.get(&path, &[], instrument.as_str()).await?;
        // Rows of [price, amount, date text, side, unix seconds, id].
        let reply: Envelope<Vec<Vec<Box<RawValue>>>> = serde_json::from_str(&body).map_err(bad)?;
        let trades = reply
            .data
            .iter()
            .map(|row| {
                let [p, q, _, _, time, ..] = row.as_slice() else {
                    return Err(bad("short trade"));
                };
                Ok(Trade {
                    time: Timestamp::from_secs(time.get().parse().map_err(bad)?),
                    price: Price(price(p.get())?.0 / market.divisor),
                    quantity: quantity(q.get())?,
                    id: 0,
                })
            })
            .collect::<Result<_>>()?;
        recent_trades(trades, range)
    }

    async fn order_book(&self, instrument: &Instrument, depth: usize) -> Result<OrderBook> {
        let market = self.find(instrument).await?;
        let path = format!("/v1.0/exchange/orderbooks/{}/buys_sells", market.id);
        let body = self.market.get(&path, &[], instrument.as_str()).await?;
        let reply: Envelope<RawBook> = serde_json::from_str(&body).map_err(bad)?;
        let side = |rows: &[Vec<Box<RawValue>>]| {
            rows.iter()
                .map(|row| match row.as_slice() {
                    [p, q, ..] => level(p, q, market.divisor),
                    _ => Err(bad("short book level")),
                })
                .collect::<Result<Vec<_>>>()
        };
        order_book(side(&reply.data.buys)?, side(&reply.data.sells)?, depth, None)
    }
}
