//! Data providers, one folder each. Code they share is in `common`.

#[cfg(feature = "abantether")]
pub mod abantether;
#[cfg(feature = "bitpin")]
pub mod bitpin;
#[cfg(feature = "coinbase")]
pub mod coinbase;
pub mod fake;
#[cfg(feature = "nobitex")]
pub mod nobitex;
#[cfg(feature = "ramzinex")]
pub mod ramzinex;
#[cfg(feature = "wallex")]
pub mod wallex;

#[cfg(feature = "http")]
mod common;
