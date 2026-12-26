use std::fmt;

use crate::{Error, Price, Quantity, Resolution, Result, Timestamp};

/// A market: a base currency priced in a quote currency, written `BASE/QUOTE`.
///
/// Created from text such as `BTC/USD` or `btc-usd`, which name the same market.
/// Different quote currencies are different markets. Adapters translate this to
/// exchange symbols.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Instrument {
    /// Canonical form.
    symbol: String,
    slash: usize,
}

impl Instrument {
    pub fn new(symbol: impl AsRef<str>) -> Result<Self> {
        let text = symbol.as_ref();
        let valid = |part: &str| {
            (1..=20).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        };
        match text.split_once(['/', '-']) {
            Some((base, quote)) if valid(base) && valid(quote) => Ok(Self {
                symbol: format!("{}/{}", base.to_ascii_uppercase(), quote.to_ascii_uppercase()),
                slash: base.len(),
            }),
            _ => Err(Error::Invalid(format!("not a BASE/QUOTE instrument: {text:?}"))),
        }
    }

    pub fn base(&self) -> &str {
        &self.symbol[..self.slash]
    }

    pub fn quote(&self) -> &str {
        &self.symbol[self.slash + 1..]
    }

    pub fn as_str(&self) -> &str {
        &self.symbol
    }
}

impl std::str::FromStr for Instrument {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::new(text)
    }
}

impl TryFrom<String> for Instrument {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        Self::new(text)
    }
}

impl From<Instrument> for String {
    fn from(instrument: Instrument) -> Self {
        instrument.symbol
    }
}

impl fmt::Display for Instrument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.symbol)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProviderId(pub String);

impl ProviderId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    /// Opening time.
    pub time: Timestamp,
    pub open: Price,
    pub high: Price,
    pub low: Price,
    pub close: Price,
    pub volume: Quantity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Trade {
    pub time: Timestamp,
    pub price: Price,
    pub quantity: Quantity,
    /// Provider's trade number, used to order trades sharing a timestamp.
    pub id: u64,
}

impl From<Trade> for Bar {
    fn from(t: Trade) -> Self {
        Bar {
            time: t.time,
            open: t.price,
            high: t.price,
            low: t.price,
            close: t.price,
            volume: t.quantity,
        }
    }
}

/// Combines time-ordered bars into bars of length `resolution`.
/// Periods without input produce no bar.
pub fn aggregate(input: impl IntoIterator<Item = Bar>, resolution: Resolution) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for bar in input {
        let time = bar.time.align_down(resolution);
        match out.last_mut() {
            Some(last) if last.time == time => {
                last.high = last.high.max(bar.high);
                last.low = last.low.min(bar.low);
                last.close = bar.close;
                last.volume = Quantity(last.volume.0.saturating_add(bar.volume.0));
            }
            _ => out.push(Bar { time, ..bar }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_one_market_are_equal() {
        let canonical = Instrument::new("BTC/USD").unwrap();
        for text in ["btc/usd", "BTC-USD", "Btc-Usd"] {
            assert_eq!(Instrument::new(text).unwrap(), canonical);
        }
        assert_eq!((canonical.base(), canonical.quote()), ("BTC", "USD"));
        assert_ne!(Instrument::new("BTC/USDT").unwrap(), canonical);
    }

    #[test]
    fn invalid_symbols_are_rejected() {
        for text in [
            "",
            "BTC",
            "BTCUSD",
            "/USD",
            "BTC/",
            "BTC/USD/X",
            "BTC /USD",
            "BTC/US?D",
        ] {
            assert!(Instrument::new(text).is_err(), "{text:?}");
        }
    }
}
