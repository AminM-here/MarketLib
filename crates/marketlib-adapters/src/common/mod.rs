//! Shared by the providers.

#[cfg(any(feature = "bitpin", feature = "nobitex", feature = "wallex"))]
pub mod book;
pub mod decimal;
pub mod http;
#[cfg(any(feature = "bitpin", feature = "nobitex", feature = "wallex"))]
pub mod trading_pairs;
#[cfg(any(feature = "nobitex", feature = "wallex"))]
pub mod udf;
