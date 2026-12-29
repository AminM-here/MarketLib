//! Live events over a WebSocket, one upstream subscription per client.

use std::sync::Arc;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension,
};
use futures::StreamExt;
use marketlib_core::{
    Channel, Error, Event, EventData, Gap, Instrument, MarketEnv, ProviderId, Subscription,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{
    market::{level, levels},
    ApiError,
};

/// Each client has its own connection to the provider, so both are limited.
pub const MAX_CLIENTS: usize = 20;
pub const MAX_INSTRUMENTS: usize = 10;

#[derive(Deserialize)]
pub struct LiveParams {
    provider: String,
    /// Comma-separated.
    instruments: String,
    /// Comma-separated: `trades`, `quotes`, `book`.
    channels: Option<String>,
}

fn channel(name: &str) -> Result<Channel, Error> {
    match name {
        "trades" => Ok(Channel::Trades),
        "quotes" => Ok(Channel::Quotes),
        "book" => Ok(Channel::Book),
        other => Err(Error::Invalid(format!("unknown channel {other:?}"))),
    }
}

fn message(event: &Event) -> Value {
    let millis = |t: marketlib_core::Timestamp| t.0.div_euclid(1_000_000);
    let mut out = match &event.data {
        EventData::Trade(t) => json!({
            "type": "trade",
            "price": t.price.to_string(),
            "quantity": t.quantity.to_string(),
            "id": t.id,
        }),
        EventData::Quote { bid, ask } => {
            json!({ "type": "quote", "bid": level(bid), "ask": level(ask) })
        }
        EventData::BookSnapshot(book) => json!({
            "type": "book_snapshot",
            "bids": levels(&book.bids),
            "asks": levels(&book.asks),
        }),
        EventData::BookUpdate { bids, asks } => {
            json!({ "type": "book_update", "bids": levels(bids), "asks": levels(asks) })
        }
        EventData::Gap(gap) => {
            let (reason, count) = match gap {
                Gap::Missed(n) => ("missed", Some(*n)),
                Gap::Dropped(n) => ("dropped", Some(*n)),
                _ => ("disconnected", None),
            };
            json!({ "type": "gap", "reason": reason, "count": count })
        }
        _ => json!({ "type": "unknown" }),
    };
    out["provider"] = json!(event.provider.0);
    out["instrument"] = json!(event.instrument.as_str());
    out["exchange_time_ms"] = json!(millis(event.exchange_time));
    out["received_ms"] = json!(millis(event.received));
    out
}

/// Subscribes before upgrading, so that errors get an HTTP status.
pub async fn live(
    State(env): State<MarketEnv>,
    Extension(clients): Extension<Arc<Semaphore>>,
    Query(params): Query<LiveParams>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let instruments = params
        .instruments
        .split(',')
        .map(Instrument::new)
        .collect::<Result<Vec<_>, _>>()?;
    if instruments.len() > MAX_INSTRUMENTS {
        return Err(Error::Invalid(format!("at most {MAX_INSTRUMENTS} instruments")).into());
    }
    let channels = params
        .channels
        .as_deref()
        .unwrap_or("trades")
        .split(',')
        .map(channel)
        .collect::<Result<Vec<_>, _>>()?;
    let Ok(permit) = clients.try_acquire_owned() else {
        return Ok((StatusCode::SERVICE_UNAVAILABLE, "too many live clients").into_response());
    };
    let provider = ProviderId::new(params.provider);
    let events = env.subscribe(&provider, instruments, channels).await?;
    Ok(upgrade.on_upgrade(move |socket| forward(socket, events, permit)))
}

/// Runs until the client leaves or the feed ends.
async fn forward(mut socket: WebSocket, mut events: Subscription, _permit: OwnedSemaphorePermit) {
    loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                // Clients have nothing to say; pings are answered for us.
                Some(Ok(_)) => {}
            },
            event = events.next() => {
                let (text, last) = match event {
                    Some(Ok(event)) => (message(&event).to_string(), false),
                    Some(Err(e)) => (json!({ "type": "error", "error": e.to_string() }).to_string(), true),
                    None => return,
                };
                if socket.send(Message::text(text)).await.is_err() || last {
                    return;
                }
            }
        }
    }
}
