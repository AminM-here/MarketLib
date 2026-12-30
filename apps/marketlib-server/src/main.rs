//! Settings come from the environment:
//! `MARKETLIB_ADDR` (default `127.0.0.1:8080`), `MARKETLIB_DATA` (default `data`),
//! `MARKETLIB_FAKE=1` to serve synthetic data only.
//! Provider tokens are optional; see `docs/marketlib.md`.

use std::env::var;

use marketlib_adapters::{
    abantether::AbanTether, bitpin::Bitpin, coinbase::Coinbase, fake::FakeAdapter, nobitex::Nobitex,
    ramzinex::Ramzinex, wallex::Wallex,
};
use marketlib_core::MarketEnv;
use marketlib_storage::ParquetStore;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let address = var("MARKETLIB_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let data = var("MARKETLIB_DATA").unwrap_or_else(|_| "data".into());

    let builder = MarketEnv::builder(ParquetStore::open(data)?);
    let builder = if var("MARKETLIB_FAKE").is_ok_and(|v| v == "1") {
        builder.adapter(FakeAdapter::default())
    } else {
        // Registration order is the fallback order.
        builder
            .adapter(Coinbase::new()?)
            .adapter(Nobitex::from_env()?)
            .adapter(Wallex::from_env()?)
            .adapter(Bitpin::from_env()?)
            .adapter(Ramzinex::from_env()?)
            .adapter(AbanTether::from_env()?)
    };

    let listener = tokio::net::TcpListener::bind(&address).await?;
    println!("listening on http://{}", listener.local_addr()?);
    axum::serve(listener, marketlib_server::router(builder.build()?)).await?;
    Ok(())
}
