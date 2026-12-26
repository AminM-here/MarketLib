//! Fixed-point numbers with 12 decimal places.

use std::{fmt, str::FromStr};

use crate::Error;

pub const SCALE: u32 = 12;
const UNIT: i128 = 10i128.pow(SCALE);

fn parse(s: &str) -> Result<i128, Error> {
    let invalid = || Error::Invalid(format!("not a supported decimal: {s:?}"));
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    // Trailing zeros beyond the scale lose nothing.
    let frac = frac.trim_end_matches('0');
    if int.is_empty() || !all_digits(int) || !all_digits(frac) || frac.len() > SCALE as usize {
        return Err(invalid());
    }
    let int: i128 = int.parse().map_err(|_| invalid())?;
    let frac: i128 = format!("{frac:0<12}").parse().map_err(|_| invalid())?;
    let raw = int
        .checked_mul(UNIT)
        .and_then(|v| v.checked_add(frac))
        .ok_or_else(invalid)?;
    Ok(if negative { -raw } else { raw })
}

fn format(raw: i128, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let sign = if raw < 0 { "-" } else { "" };
    let (int, frac) = (
        raw.unsigned_abs() / UNIT as u128,
        raw.unsigned_abs() % UNIT as u128,
    );
    let frac = format!("{frac:012}");
    match frac.trim_end_matches('0') {
        "" => write!(f, "{sign}{int}"),
        frac => write!(f, "{sign}{int}.{frac}"),
    }
}

macro_rules! fixed_point {
    ($name:ident) => {
        /// Stored as an integer count of 10^-12 units.
        #[derive(
            Debug,
            Clone,
            Copy,
            Default,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            serde::Serialize,
            serde::Deserialize,
        )]
        pub struct $name(pub i128);

        impl $name {
            pub fn to_f64(self) -> f64 {
                self.0 as f64 / UNIT as f64
            }
        }

        impl FromStr for $name {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self, Error> {
                parse(s).map(Self)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                format(self.0, f)
            }
        }
    };
}

fixed_point!(Price);
fixed_point!(Quantity);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_exactly() {
        for s in ["0", "-1.5", "0.000000000001", "123456789012345.6789"] {
            assert_eq!(s.parse::<Price>().unwrap().to_string(), s);
        }
    }

    #[test]
    fn rejects_bad_input_instead_of_rounding() {
        for s in ["", "-", ".5", "1e5", "1.0000000000001", "--1", "+1"] {
            assert!(s.parse::<Price>().is_err(), "{s}");
        }
    }
}
