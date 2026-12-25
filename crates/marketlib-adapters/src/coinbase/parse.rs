use marketlib_core::{Bar, Error, Instrument, Result, Timestamp, Trade};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::common::decimal::{price, quantity};

fn bad(what: impl std::fmt::Display) -> Error {
    Error::Provider(format!("unexpected Coinbase response: {what}"))
}

/// Rows of `[time, low, high, open, close, volume]`.
pub fn candles(body: &str) -> Result<Vec<Bar>> {
    let rows: Vec<Vec<Box<RawValue>>> = serde_json::from_str(body).map_err(bad)?;
    rows.iter()
        .map(|row| {
            let [time, low, high, open, close, volume] = row.as_slice() else {
                return Err(bad("candle without six fields"));
            };
            Ok(Bar {
                time: Timestamp::from_secs(time.get().parse().map_err(bad)?),
                low: price(low.get())?,
                high: price(high.get())?,
                open: price(open.get())?,
                close: price(close.get())?,
                volume: quantity(volume.get())?,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct RawTrade {
    trade_id: u64,
    time: String,
    price: String,
    size: String,
}

pub fn trades(body: &str) -> Result<Vec<Trade>> {
    let rows: Vec<RawTrade> = serde_json::from_str(body).map_err(bad)?;
    rows.iter()
        .map(|t| {
            let time = chrono::DateTime::parse_from_rfc3339(&t.time).map_err(bad)?;
            Ok(Trade {
                time: Timestamp(time.timestamp_nanos_opt().ok_or_else(|| bad(&t.time))?),
                price: price(&t.price)?,
                quantity: quantity(&t.size)?,
                id: t.trade_id,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct RawProduct {
    base_currency: String,
    quote_currency: String,
}

pub fn instruments(body: &str) -> Result<Vec<Instrument>> {
    let rows: Vec<RawProduct> = serde_json::from_str(body).map_err(bad)?;
    let mut all: Vec<Instrument> = rows
        .iter()
        .map(|p| Instrument::new(format!("{}/{}", p.base_currency, p.quote_currency)))
        .collect();
    all.sort();
    Ok(all)
}
