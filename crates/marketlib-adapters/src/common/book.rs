//! Order books as the Iranian exchanges list them.

use marketlib_core::{Clock, Error, Level, OrderBook, Price, Result, SystemClock, Timestamp};
use serde_json::value::RawValue;

use super::decimal::{price, quantity};

/// One level. Prices are divided by `divisor` to convert the unit.
pub fn level(p: &RawValue, q: &RawValue, divisor: i128) -> Result<Level> {
    Ok(Level {
        price: Price(price(p.get())?.0 / divisor),
        quantity: quantity(q.get())?,
    })
}

/// Sorts best first and keeps `depth` levels. A book whose best bid reaches its
/// best ask is refused, which also catches sides that arrive swapped.
pub fn order_book(
    mut bids: Vec<Level>,
    mut asks: Vec<Level>,
    depth: usize,
    time: Option<Timestamp>,
) -> Result<OrderBook> {
    bids.sort_by_key(|l| std::cmp::Reverse(l.price));
    asks.sort_by_key(|l| l.price);
    if let (Some(bid), Some(ask)) = (bids.first(), asks.first()) {
        if bid.price >= ask.price {
            return Err(Error::Provider(
                "order book is crossed or its sides are swapped".into(),
            ));
        }
    }
    bids.truncate(depth);
    asks.truncate(depth);
    Ok(OrderBook {
        time: time.unwrap_or_else(|| SystemClock.now()),
        bids,
        asks,
        sequence: None,
    })
}
