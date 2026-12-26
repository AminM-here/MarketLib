//! Live check: `cargo run -p marketlib-storage --example coinbase`.
//! Prints the last few minutes of BTC/USD from Coinbase.

use futures::TryStreamExt;
use marketlib_adapters::coinbase::Coinbase;
use marketlib_core::{
    BarQuery, Clock, Instrument, MarketEnv, Records, Resolution, SystemClock, TimeRange, Timestamp,
    TradeQuery,
};
use marketlib_storage::ParquetStore;

#[tokio::main]
async fn main() -> marketlib_core::Result<()> {
    let env = MarketEnv::builder(ParquetStore::open("data")?)
        .adapter(Coinbase::new()?)
        .build()?;
    let now = SystemClock.now();
    let ago = |secs| Timestamp(now.0 - Timestamp::from_secs(secs).0);
    let btc = Instrument::new("BTC/USD")?;

    let query = BarQuery::new(btc.clone(), Resolution::MINUTE, TimeRange::new(ago(600), now)?);
    let mut chunks = env.bars(query);
    while let Some(chunk) = chunks.try_next().await? {
        if let Records::Bars(bars) = chunk.records {
            for b in bars {
                let secs = b.time.0 / Timestamp::from_secs(1).0;
                println!(
                    "{secs} o={} h={} l={} c={} v={}",
                    b.open, b.high, b.low, b.close, b.volume
                );
            }
        }
    }

    let query = TradeQuery::new(btc, TimeRange::new(ago(120), ago(60))?);
    let chunks: Vec<_> = env.trades(query).try_collect().await?;
    println!(
        "trades in one minute: {}",
        chunks.iter().map(|c| c.records.len()).sum::<usize>()
    );
    Ok(())
}
