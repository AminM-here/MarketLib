//! Read-only HTTP API over [`MarketEnv`].

mod live;
mod market;

use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Extension, Json, Router,
};
use futures::TryStreamExt;
use marketlib_core::{
    BarQuery, Error, Instrument, MarketEnv, ProviderChoice, ProviderId, Records, Resolution, TimeRange,
    Timestamp,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

pub use live::{MAX_CLIENTS, MAX_INSTRUMENTS};
pub use market::{MAX_DEPTH, MAX_TRADES, MAX_TRADE_SPAN_SECS};

/// Largest number of bar periods one request may cover.
pub const MAX_BARS: i64 = 10_000;
/// Longest time one request may cover, about five years. Bars may have to be
/// built from much finer data, so the bar count alone does not bound the work.
pub const MAX_SPAN_SECS: i64 = 5 * 366 * 86_400;
/// Bar lengths served, in seconds: 1m, 5m, 15m, 30m, 1h, 4h, 6h and 1d.
/// Unusual lengths would be built from trades.
pub const RESOLUTIONS: [u32; 8] = [60, 300, 900, 1_800, 3_600, 14_400, 21_600, 86_400];

pub fn router(env: MarketEnv) -> Router {
    Router::new()
        .route("/v1/providers", get(providers))
        .route("/v1/instruments", get(instruments))
        .route("/v1/bars", get(bars))
        .route("/v1/trades", get(market::trades))
        .route("/v1/orderbook", get(market::order_book))
        .route("/v1/instrument", get(market::instrument))
        .route("/v1/health", get(market::health))
        .route("/v1/live", get(live::live))
        .layer(Extension(Arc::new(Semaphore::new(MAX_CLIENTS))))
        .with_state(env)
}

struct ApiError(Error);

impl From<Error> for ApiError {
    fn from(e: Error) -> Self {
        Self(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self.0 {
            Error::Invalid(_) => StatusCode::BAD_REQUEST,
            Error::UnknownInstrument(_) | Error::Unavailable(_) | Error::NoProvider | Error::NotCached => {
                StatusCode::NOT_FOUND
            }
            Error::Transient(_) => StatusCode::SERVICE_UNAVAILABLE,
            Error::Provider(_) => StatusCode::BAD_GATEWAY,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        // Storage errors can contain local paths, so clients do not see them.
        let message = if status == StatusCode::INTERNAL_SERVER_ERROR {
            eprintln!("request failed: {}", self.0);
            "internal error".to_string()
        } else {
            self.0.to_string()
        };
        (status, Json(ErrorBody { error: message })).into_response()
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Serialize)]
struct Provider {
    id: String,
    /// Native bar lengths in seconds.
    resolutions: Vec<u32>,
    trades: bool,
    /// Live channels: `trades`, `quotes`, `book`.
    channels: Vec<String>,
}

async fn providers(State(env): State<MarketEnv>) -> Json<Vec<Provider>> {
    let all = env.providers().into_iter();
    Json(
        all.map(|(id, caps)| Provider {
            id: id.0,
            resolutions: caps.bars.iter().map(|r| r.secs()).collect(),
            trades: caps.trades,
            channels: caps
                .channels
                .iter()
                .map(|c| format!("{c:?}").to_lowercase())
                .collect(),
        })
        .collect(),
    )
}

#[derive(Deserialize)]
struct InstrumentsParams {
    provider: String,
}

async fn instruments(
    State(env): State<MarketEnv>,
    Query(params): Query<InstrumentsParams>,
) -> Result<Json<Vec<String>>, ApiError> {
    let found = env.instruments(&ProviderId::new(params.provider)).await?;
    Ok(Json(found.into_iter().map(String::from).collect()))
}

#[derive(Deserialize)]
struct BarsParams {
    instrument: String,
    /// Seconds, or a number followed by `s`, `m`, `h` or `d`.
    resolution: String,
    /// Unix seconds. `start` is included and `end` is not.
    start: i64,
    end: i64,
    provider: Option<String>,
}

/// Prices are strings, so clients do not lose precision.
#[derive(Serialize)]
struct Bar {
    time: i64,
    open: String,
    high: String,
    low: String,
    close: String,
    volume: String,
}

#[derive(Serialize)]
struct Bars {
    provider: Option<String>,
    bars: Vec<Bar>,
}

fn resolution(text: &str) -> Result<Resolution, Error> {
    let (number, unit) = match text.char_indices().last() {
        Some((i, 's')) => (&text[..i], 1),
        Some((i, 'm')) => (&text[..i], 60),
        Some((i, 'h')) => (&text[..i], 3_600),
        Some((i, 'd')) => (&text[..i], 86_400),
        _ => (text, 1),
    };
    let secs = number.parse::<u32>().ok().and_then(|n| n.checked_mul(unit));
    Resolution::from_secs(secs.ok_or_else(|| Error::Invalid(format!("bad resolution {text:?}")))?)
}

async fn bars(
    State(env): State<MarketEnv>,
    Query(params): Query<BarsParams>,
) -> Result<Json<Bars>, ApiError> {
    let resolution = resolution(&params.resolution)?;
    if !RESOLUTIONS.contains(&resolution.secs()) {
        return Err(Error::Invalid("resolution must be 1m, 5m, 15m, 30m, 1h, 4h, 6h or 1d".into()).into());
    }
    if params.end.saturating_sub(params.start) > MAX_SPAN_SECS {
        return Err(Error::Invalid("a request may cover at most five years".into()).into());
    }
    if params.end.saturating_sub(params.start) / i64::from(resolution.secs()) > MAX_BARS {
        return Err(Error::Invalid(format!("a request may cover at most {MAX_BARS} bars")).into());
    }
    let range = TimeRange::new(
        Timestamp::from_secs(params.start),
        Timestamp::from_secs(params.end),
    )?;
    let mut query = BarQuery::new(Instrument::new(params.instrument)?, resolution, range);
    if let Some(id) = params.provider {
        query = query.provider(ProviderChoice::Prefer(vec![ProviderId::new(id)]));
    }

    let second = Timestamp::from_secs(1).0;
    let mut out = Bars {
        provider: None,
        bars: Vec::new(),
    };
    let mut chunks = env.bars(query);
    while let Some(chunk) = chunks.try_next().await? {
        out.provider = Some(chunk.provider.0);
        if let Records::Bars(bars) = chunk.records {
            out.bars.extend(bars.into_iter().map(|b| Bar {
                time: b.time.0.div_euclid(second),
                open: b.open.to_string(),
                high: b.high.to_string(),
                low: b.low.to_string(),
                close: b.close.to_string(),
                volume: b.volume.to_string(),
            }));
        }
    }
    Ok(Json(out))
}
