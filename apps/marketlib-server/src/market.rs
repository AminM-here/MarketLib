//! Order books, instrument rules, trades and feed health.

use axum::{
    extract::{Query, State},
    Json,
};
use futures::TryStreamExt;
use marketlib_core::{
    Error, Instrument, Level, MarketEnv, ProviderChoice, ProviderId, Records, TimeRange, Timestamp,
    TradeQuery,
};
use serde::{Deserialize, Serialize};

use crate::ApiError;

pub const MAX_DEPTH: usize = 500;
/// Longest time one trades request may cover.
pub const MAX_TRADE_SPAN_SECS: i64 = 3_600;
pub const MAX_TRADES: usize = 100_000;

fn millis(time: Timestamp) -> i64 {
    time.0.div_euclid(1_000_000)
}

/// `[price, quantity]`, as strings.
pub fn level(level: &Level) -> [String; 2] {
    [level.price.to_string(), level.quantity.to_string()]
}

pub fn levels(side: &[Level]) -> Vec<[String; 2]> {
    side.iter().map(level).collect()
}

#[derive(Deserialize)]
pub struct BookParams {
    provider: String,
    instrument: String,
    depth: Option<usize>,
}

#[derive(Serialize)]
pub struct Book {
    provider: String,
    instrument: String,
    time_ms: i64,
    bids: Vec<[String; 2]>,
    asks: Vec<[String; 2]>,
}

pub async fn order_book(
    State(env): State<MarketEnv>,
    Query(params): Query<BookParams>,
) -> Result<Json<Book>, ApiError> {
    let depth = params.depth.unwrap_or(10);
    if !(1..=MAX_DEPTH).contains(&depth) {
        return Err(Error::Invalid(format!("depth must be 1 to {MAX_DEPTH}")).into());
    }
    let provider = ProviderId::new(params.provider);
    let instrument = Instrument::new(params.instrument)?;
    let book = env.order_book(&provider, &instrument, depth).await?;
    Ok(Json(Book {
        provider: provider.0,
        instrument: instrument.into(),
        time_ms: millis(book.time),
        bids: levels(&book.bids),
        asks: levels(&book.asks),
    }))
}

#[derive(Deserialize)]
pub struct InstrumentParams {
    provider: String,
    instrument: String,
}

#[derive(Serialize)]
pub struct Rules {
    instrument: String,
    price_step: String,
    quantity_step: String,
    min_quantity: Option<String>,
    min_notional: Option<String>,
    trading: bool,
}

pub async fn instrument(
    State(env): State<MarketEnv>,
    Query(params): Query<InstrumentParams>,
) -> Result<Json<Rules>, ApiError> {
    let provider = ProviderId::new(params.provider);
    let info = env
        .instrument(&provider, &Instrument::new(params.instrument)?)
        .await?;
    Ok(Json(Rules {
        instrument: info.instrument.into(),
        price_step: info.price_step.to_string(),
        quantity_step: info.quantity_step.to_string(),
        min_quantity: info.min_quantity.map(|v| v.to_string()),
        min_notional: info.min_notional.map(|v| v.to_string()),
        trading: info.trading,
    }))
}

#[derive(Deserialize)]
pub struct TradesParams {
    instrument: String,
    start: i64,
    end: i64,
    provider: Option<String>,
}

#[derive(Serialize)]
pub struct Trade {
    time_ms: i64,
    price: String,
    quantity: String,
    id: u64,
}

#[derive(Serialize)]
pub struct Trades {
    provider: Option<String>,
    trades: Vec<Trade>,
}

pub async fn trades(
    State(env): State<MarketEnv>,
    Query(params): Query<TradesParams>,
) -> Result<Json<Trades>, ApiError> {
    if params.end.saturating_sub(params.start) > MAX_TRADE_SPAN_SECS {
        return Err(Error::Invalid("a trades request may cover at most one hour".into()).into());
    }
    let range = TimeRange::new(
        Timestamp::from_secs(params.start),
        Timestamp::from_secs(params.end),
    )?;
    let mut query = TradeQuery::new(Instrument::new(params.instrument)?, range);
    if let Some(id) = params.provider {
        query = query.provider(ProviderChoice::Prefer(vec![ProviderId::new(id)]));
    }
    let mut out = Trades {
        provider: None,
        trades: Vec::new(),
    };
    let mut chunks = env.trades(query);
    while let Some(chunk) = chunks.try_next().await? {
        out.provider = Some(chunk.provider.0);
        if let Records::Trades(trades) = chunk.records {
            if out.trades.len() + trades.len() > MAX_TRADES {
                return Err(Error::Invalid("too many trades; ask for a shorter range".into()).into());
            }
            out.trades.extend(trades.into_iter().map(|t| Trade {
                time_ms: millis(t.time),
                price: t.price.to_string(),
                quantity: t.quantity.to_string(),
                id: t.id,
            }));
        }
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct HealthParams {
    provider: String,
}

#[derive(Serialize)]
pub struct Health {
    connected: usize,
    events: u64,
    gaps: u64,
    dropped: u64,
    last_event_ms: Option<i64>,
    lag_ms: Option<u128>,
    last_error: Option<String>,
}

pub async fn health(
    State(env): State<MarketEnv>,
    Query(params): Query<HealthParams>,
) -> Result<Json<Health>, ApiError> {
    let health = env.health(&ProviderId::new(params.provider))?;
    Ok(Json(Health {
        connected: health.connected,
        events: health.events,
        gaps: health.gaps,
        dropped: health.dropped,
        last_event_ms: health.last_event.map(millis),
        lag_ms: health.lag.map(|d| d.as_millis()),
        last_error: health.last_error,
    }))
}
