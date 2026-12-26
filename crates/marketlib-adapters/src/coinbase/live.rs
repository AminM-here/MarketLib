//! WebSocket feed. Trades may be dropped by this channel, which shows as a jump
//! in trade ids. The book channel (`level2_batch`) needs no authentication.

use std::{collections::HashMap, time::Duration};

use futures::{stream::BoxStream, SinkExt, StreamExt};
use marketlib_core::{
    Channel, Clock, Error, EventData, Feed, Gap, Instrument, Level, OrderBook, Result, SystemClock,
    Timestamp, Trade,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use tokio_tungstenite::{connect_async, tungstenite::Message};

use super::{parse, product};
use crate::common::decimal::{price, quantity};

pub const FEED_URL: &str = "wss://ws-feed.exchange.coinbase.com";
/// Heartbeats arrive every second, so silence means a dead connection.
const SILENCE: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
struct Raw {
    #[serde(rename = "type")]
    kind: String,
    product_id: Option<String>,
    sequence: Option<u64>,
    time: Option<String>,
    trade_id: Option<u64>,
    price: Option<String>,
    size: Option<String>,
    best_bid: Option<String>,
    best_bid_size: Option<String>,
    best_ask: Option<String>,
    best_ask_size: Option<String>,
    bids: Option<Vec<Vec<Box<RawValue>>>>,
    asks: Option<Vec<Vec<Box<RawValue>>>>,
    changes: Option<Vec<(String, String, String)>>,
    message: Option<String>,
    reason: Option<String>,
}

fn bad(what: impl std::fmt::Display) -> Error {
    Error::Provider(format!("unexpected Coinbase message: {what}"))
}

fn lost(e: impl std::fmt::Display) -> Error {
    Error::Transient(format!("Coinbase feed: {e}"))
}

#[derive(Default)]
struct Decoder {
    instruments: HashMap<String, Instrument>,
    last_trade: HashMap<String, u64>,
}

impl Decoder {
    fn decode(&mut self, text: &str) -> Result<Vec<Feed>> {
        let raw: Raw = serde_json::from_str(text).map_err(bad)?;
        if raw.kind == "error" {
            let detail = [raw.message, raw.reason]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(": ");
            return Err(Error::Provider(format!("Coinbase feed refused: {detail}")));
        }
        let Some(id) = raw.product_id.as_deref() else {
            return Ok(Vec::new());
        };
        let Some(instrument) = self.instruments.get(id).cloned() else {
            return Ok(Vec::new());
        };
        let exchange_time = match &raw.time {
            Some(t) => {
                let parsed = chrono::DateTime::parse_from_rfc3339(t).map_err(bad)?;
                Timestamp(parsed.timestamp_nanos_opt().ok_or_else(|| bad(t))?)
            }
            None => SystemClock.now(),
        };
        let feed = |data| Feed {
            instrument: instrument.clone(),
            exchange_time,
            sequence: raw.sequence,
            data,
        };
        let level = |p: &Option<String>, q: &Option<String>| -> Result<Option<Level>> {
            match (p, q) {
                (Some(p), Some(q)) => Ok(Some(Level {
                    price: price(p)?,
                    quantity: quantity(q)?,
                })),
                _ => Ok(None),
            }
        };
        let mut out = Vec::new();
        match raw.kind.as_str() {
            // The trade before we subscribed: only marks where ids start.
            "last_match" => {
                if let Some(trade_id) = raw.trade_id {
                    self.last_trade.insert(id.to_string(), trade_id);
                }
            }
            "match" => {
                let trade_id = raw.trade_id.ok_or_else(|| bad("match without trade id"))?;
                let Some(trade) = level(&raw.price, &raw.size)? else {
                    return Err(bad("match"));
                };
                if let Some(last) = self.last_trade.get(id).copied() {
                    if trade_id <= last {
                        return Ok(out);
                    }
                    if trade_id > last + 1 {
                        out.push(feed(EventData::Gap(Gap::Missed(trade_id - last - 1))));
                    }
                }
                self.last_trade.insert(id.to_string(), trade_id);
                out.push(feed(EventData::Trade(Trade {
                    time: exchange_time,
                    price: trade.price,
                    quantity: trade.quantity,
                    id: trade_id,
                })));
            }
            "ticker" => {
                let bid = level(&raw.best_bid, &raw.best_bid_size)?;
                let ask = level(&raw.best_ask, &raw.best_ask_size)?;
                if let (Some(bid), Some(ask)) = (bid, ask) {
                    out.push(feed(EventData::Quote { bid, ask }));
                }
            }
            "snapshot" => {
                let side = |rows: &Option<Vec<Vec<Box<RawValue>>>>| {
                    parse::levels(rows.as_deref().unwrap_or_default())
                };
                out.push(feed(EventData::BookSnapshot(OrderBook {
                    time: exchange_time,
                    bids: side(&raw.bids)?,
                    asks: side(&raw.asks)?,
                    sequence: None,
                })));
            }
            "l2update" => {
                let (mut bids, mut asks) = (Vec::new(), Vec::new());
                for (side, p, q) in raw.changes.iter().flatten() {
                    let change = Level {
                        price: price(p)?,
                        quantity: quantity(q)?,
                    };
                    if side == "buy" { &mut bids } else { &mut asks }.push(change);
                }
                out.push(feed(EventData::BookUpdate { bids, asks }));
            }
            _ => {}
        }
        Ok(out)
    }
}

pub async fn connect(
    url: &str,
    instruments: &[Instrument],
    channels: &[Channel],
) -> Result<BoxStream<'static, Result<Feed>>> {
    let mut decoder = Decoder::default();
    for instrument in instruments {
        decoder
            .instruments
            .insert(product(instrument)?, instrument.clone());
    }
    let mut names = vec!["heartbeat"];
    for channel in channels {
        names.push(match channel {
            Channel::Trades => "matches",
            Channel::Quotes => "ticker",
            Channel::Book => "level2_batch",
            _ => return Err(Error::Unavailable(format!("Coinbase channel {channel:?}"))),
        });
    }
    let request = serde_json::json!({
        "type": "subscribe",
        "product_ids": decoder.instruments.keys().collect::<Vec<_>>(),
        "channels": names,
    });

    let (mut socket, _) = tokio::time::timeout(SILENCE, connect_async(url))
        .await
        .map_err(lost)?
        .map_err(lost)?;
    socket
        .send(Message::text(request.to_string()))
        .await
        .map_err(lost)?;
    // The first reply confirms or refuses the subscription.
    let first = tokio::time::timeout(SILENCE, socket.next()).await.map_err(lost)?;
    let first = first.ok_or_else(|| lost("closed"))?.map_err(lost)?;
    let early = match first.to_text() {
        Ok(text) => decoder.decode(text)?,
        Err(e) => return Err(bad(e)),
    };

    Ok(async_stream::try_stream! {
        for feed in early {
            yield feed;
        }
        loop {
            let message = tokio::time::timeout(SILENCE, socket.next()).await.map_err(lost)?;
            let Some(message) = message else { break };
            if let Message::Text(text) = message.map_err(lost)? {
                for feed in decoder.decode(&text)? {
                    yield feed;
                }
            }
        }
    }
    .boxed())
}
