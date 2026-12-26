//! TradingView "UDF" candle history, as served by Nobitex and Wallex.

use marketlib_core::{Bar, Error, Instrument, Resolution, Result, TimeRange, Timestamp};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::common::{
    decimal::{price, quantity},
    http::Http,
};

/// Candles asked for per request.
const PER_REQUEST: u32 = 500;

type Column = Vec<Box<RawValue>>;

#[derive(Deserialize)]
struct History {
    s: String,
    #[serde(default)]
    t: Vec<i64>,
    #[serde(default)]
    o: Column,
    #[serde(default)]
    h: Column,
    #[serde(default)]
    l: Column,
    #[serde(default)]
    c: Column,
    #[serde(default)]
    v: Column,
}

fn parse(body: &str, resolution: Resolution, symbol: &str) -> Result<Vec<Bar>> {
    let bad = |what: &str| Error::Provider(format!("unexpected candle response: {what}"));
    let data: History = serde_json::from_str(body).map_err(|e| bad(&e.to_string()))?;
    match data.s.as_str() {
        "ok" => {}
        "no_data" => return Ok(Vec::new()),
        "error" => return Err(Error::UnknownInstrument(symbol.to_string())),
        other => return Err(bad(other)),
    }
    let count = data.t.len();
    if [&data.o, &data.h, &data.l, &data.c, &data.v]
        .iter()
        .any(|column| column.len() != count)
    {
        return Err(bad("columns differ in length"));
    }
    (0..count)
        .map(|i| {
            let time = Timestamp::from_secs(data.t[i]);
            if time.align_down(resolution) != time {
                return Err(bad("candle not aligned to UTC"));
            }
            Ok(Bar {
                time,
                open: price(data.o[i].get())?,
                high: price(data.h[i].get())?,
                low: price(data.l[i].get())?,
                close: price(data.c[i].get())?,
                volume: quantity(data.v[i].get())?,
            })
        })
        .collect()
}

pub async fn candles(
    http: &Http,
    path: &str,
    symbol: &str,
    instrument: &Instrument,
    resolution: Resolution,
    range: TimeRange,
) -> Result<Vec<Bar>> {
    let seconds = |t: Timestamp| t.0.div_euclid(Timestamp::from_secs(1).0);
    let code = (resolution.secs() / 60).to_string();
    let mut bars = Vec::new();
    for piece in range.split(resolution.duration() * PER_REQUEST) {
        let from = seconds(piece.start);
        let query = [
            ("symbol", symbol.to_string()),
            ("resolution", code.clone()),
            ("from", from.to_string()),
            (
                "to",
                (seconds(piece.end) - i64::from(resolution.secs()))
                    .max(from)
                    .to_string(),
            ),
        ];
        let body = http.get(path, &query, instrument.as_str()).await?;
        let parsed = parse(&body, resolution, instrument.as_str())?;
        bars.extend(parsed.into_iter().filter(|b| piece.contains(b.time)));
    }
    bars.sort_by_key(|b| b.time);
    Ok(bars)
}
