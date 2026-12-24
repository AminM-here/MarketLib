use marketlib_core::{Bar, Error, Instrument, Price, Quantity, Result, Timestamp, Trade, SCALE};
use serde::Deserialize;
use serde_json::value::RawValue;

fn bad(what: impl std::fmt::Display) -> Error {
    Error::Provider(format!("unexpected Coinbase response: {what}"))
}

/// Rewrites a JSON number, possibly with an exponent or float noise, as a plain
/// decimal rounded to the supported scale.
fn plain(number: &str) -> Result<String> {
    let text = number.trim_matches('"');
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let exponent: i32 = exponent.parse().map_err(|_| bad(text))?;
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", mantissa),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{int}{frac}");
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || exponent.abs() > 30 {
        return Err(bad(text));
    }
    // The value counted in units of 10^-SCALE, rounding half up.
    let shift = exponent - frac.len() as i32 + SCALE as i32;
    let units: u128 = if shift >= 0 {
        let value: u128 = digits.parse().map_err(|_| bad(text))?;
        10u128
            .checked_pow(shift as u32)
            .and_then(|f| value.checked_mul(f))
            .ok_or_else(|| bad(text))?
    } else {
        let keep = digits.len().saturating_sub(-shift as usize);
        let kept: u128 = if keep == 0 {
            0
        } else {
            digits[..keep].parse().map_err(|_| bad(text))?
        };
        let round_up = digits.len() >= -shift as usize && digits.as_bytes()[keep] >= b'5';
        kept + u128::from(round_up)
    };
    let one = 10u128.pow(SCALE);
    Ok(format!("{sign}{}.{:012}", units / one, units % one))
}

fn price(number: &str) -> Result<Price> {
    plain(number)?.parse()
}

fn quantity(number: &str) -> Result<Quantity> {
    plain(number)?.parse()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_plain_decimals() {
        let cases = [
            ("1e-05", "0.00001"),
            ("2.5E3", "2500"),
            ("0.30000000000000004", "0.3"),
            ("-1.0000000000005", "-1.000000000001"),
            ("\"84497.16000000\"", "84497.16"),
            ("1e-20", "0"),
        ];
        for (input, expected) in cases {
            assert_eq!(price(input).unwrap().to_string(), expected, "{input}");
        }
        assert!(price("null").is_err());
    }
}
