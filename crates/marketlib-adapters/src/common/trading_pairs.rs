//! Common to the Iranian exchanges.
//!
//! Instruments are `BASE/IRT` (priced in Toman) or `BASE/USDT` on all of them.

use marketlib_core::{Error, Instrument, Result, TimeRange, Trade};

pub fn pair(instrument: &Instrument) -> Result<(&str, &str)> {
    let valid = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    match instrument.0.split_once('/') {
        Some((base, quote @ ("IRT" | "USDT"))) if valid(base) => Ok((base, quote)),
        _ => Err(Error::UnknownInstrument(instrument.0.clone())),
    }
}

/// Picks `range` out of an endpoint that only lists the latest trades
/// (`newest_first`). Fails unless the list reaches back past the start, since a
/// partial answer would be cached as complete.
#[cfg(any(feature = "bitpin", feature = "nobitex", feature = "wallex"))]
pub fn recent_trades(mut newest_first: Vec<Trade>, range: TimeRange) -> Result<Vec<Trade>> {
    newest_first.reverse();
    newest_first.sort_by_key(|t| t.time);
    if !newest_first
        .first()
        .is_some_and(|oldest| oldest.time < range.start)
    {
        return Err(Error::Unavailable("only the latest trades are listed".into()));
    }
    // Ids only order trades sharing a timestamp.
    for (position, trade) in newest_first.iter_mut().enumerate() {
        trade.id = position as u64;
    }
    newest_first.retain(|t| range.contains(t.time));
    Ok(newest_first)
}
