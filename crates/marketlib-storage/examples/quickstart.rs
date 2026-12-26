//! `cargo run --example quickstart`. Uses synthetic data.

use futures::TryStreamExt;
use marketlib_adapters::fake::{FakeAdapter, SYMBOL};
use marketlib_core::{BarQuery, Instrument, MarketEnv, Records, Resolution, TimeRange, Timestamp};
use marketlib_storage::ParquetStore;

#[tokio::main]
async fn main() -> marketlib_core::Result<()> {
    let env = MarketEnv::builder(ParquetStore::open("data")?)
        .adapter(FakeAdapter::default())
        .build()?;

    let range = TimeRange::new(Timestamp::from_secs(0), Timestamp::from_secs(300))?;
    let query = BarQuery::new(Instrument::new(SYMBOL)?, Resolution::MINUTE, range);

    let mut chunks = env.bars(query);
    while let Some(chunk) = chunks.try_next().await? {
        if let Records::Bars(bars) = chunk.records {
            for bar in bars {
                println!("{} open={} close={}", bar.time.0, bar.open, bar.close);
            }
        }
    }
    Ok(())
}
