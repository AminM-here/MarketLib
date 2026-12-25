//! Data providers, one module each.

#[cfg(feature = "bitpin")]
pub mod bitpin;
#[cfg(feature = "coinbase")]
pub mod coinbase;
pub mod fake;
#[cfg(feature = "nobitex")]
pub mod nobitex;
#[cfg(feature = "wallex")]
pub mod wallex;

#[cfg(feature = "http")]
mod decimal;
#[cfg(feature = "http")]
mod http;
#[cfg(any(feature = "bitpin", feature = "nobitex", feature = "wallex"))]
mod shared;
#[cfg(any(feature = "nobitex", feature = "wallex"))]
mod udf;
