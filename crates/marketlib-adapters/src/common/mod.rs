//! Shared by the providers.

pub mod auth;
#[cfg(any(
    feature = "bitpin",
    feature = "nobitex",
    feature = "ramzinex",
    feature = "wallex"
))]
pub mod book;
pub mod decimal;
pub mod env;
pub mod http;
#[cfg(any(
    feature = "abantether",
    feature = "bitpin",
    feature = "nobitex",
    feature = "ramzinex",
    feature = "wallex"
))]
pub mod trading_pairs;
#[cfg(any(
    feature = "abantether",
    feature = "nobitex",
    feature = "ramzinex",
    feature = "wallex"
))]
pub mod udf;
