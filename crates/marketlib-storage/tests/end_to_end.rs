use std::{
    sync::{
        atomic::{AtomicI64, Ordering},
        Arc,
    },
    time::Duration,
};

use async_trait::async_trait;
use futures::{StreamExt, TryStreamExt};
use marketlib_adapters::fake::{FakeAdapter, SYMBOL};
use marketlib_core::*;
use marketlib_storage::{MemoryStore, ParquetStore};

/// Time moves only when something sleeps.
struct ManualClock(AtomicI64);

#[async_trait]
impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        Timestamp(self.0.load(Ordering::SeqCst))
    }
    async fn sleep_until(&self, time: Timestamp) {
        self.0.fetch_max(time.0, Ordering::SeqCst);
        tokio::task::yield_now().await;
    }
}

fn clock(secs: i64) -> Arc<ManualClock> {
    Arc::new(ManualClock(AtomicI64::new(Timestamp::from_secs(secs).0)))
}

fn env(store: impl Store + 'static, adapter: FakeAdapter, now: i64) -> MarketEnv {
    MarketEnv::builder(store)
        .adapter(adapter)
        .clock(clock(now))
        .retry(3, Duration::from_millis(1))
        .build()
        .unwrap()
}

fn range(a: i64, b: i64) -> TimeRange {
    TimeRange::new(Timestamp::from_secs(a), Timestamp::from_secs(b)).unwrap()
}

fn minutes(a: i64, b: i64) -> BarQuery {
    BarQuery::new(Instrument::new(SYMBOL).unwrap(), Resolution::MINUTE, range(a, b))
}

async fn bars(env: &MarketEnv, query: BarQuery) -> Result<Vec<Bar>> {
    let chunks: Vec<Chunk> = env.bars(query).try_collect().await?;
    Ok(chunks
        .into_iter()
        .flat_map(|c| match c.records {
            Records::Bars(v) => v,
            _ => panic!("expected bars"),
        })
        .collect())
}

const NOW: i64 = 1_000_000;

#[tokio::test]
async fn fetches_only_what_is_missing_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeAdapter::default();
    let first = env(ParquetStore::open(dir.path()).unwrap(), fake.clone(), NOW);
    assert_eq!(bars(&first, minutes(0, 600)).await.unwrap().len(), 10);
    assert_eq!(fake.calls(), 1);
    assert_eq!(bars(&first, minutes(0, 1200)).await.unwrap().len(), 20);
    assert_eq!(fake.calls(), 2);
    drop(first);

    let second = env(ParquetStore::open(dir.path()).unwrap(), fake.clone(), NOW);
    let cached = bars(&second, minutes(0, 1200).cache(CachePolicy::Offline))
        .await
        .unwrap();
    assert_eq!(cached.len(), 20);
    assert_eq!(fake.calls(), 2);
}

#[tokio::test]
async fn disk_and_memory_agree_across_partitions_and_invalidation() {
    let dir = tempfile::tempdir().unwrap();
    // 1m files hold 10,000 bars, so this spans two files.
    let query = || minutes(0, 900_000);
    let disk = env(
        ParquetStore::open(dir.path()).unwrap(),
        FakeAdapter::default(),
        NOW,
    );
    let memory = env(MemoryStore::default(), FakeAdapter::default(), NOW);
    let expected = bars(&memory, query()).await.unwrap();
    assert_eq!(expected.len(), 15_000);
    assert_eq!(bars(&disk, query()).await.unwrap(), expected);

    disk.invalidate(minutes(599_940, 600_060)).await.unwrap();
    let state = disk.coverage(query()).await.unwrap();
    assert_eq!(state[0].missing, vec![range(599_940, 600_060)]);
    let offline = bars(&disk, query().cache(CachePolicy::Offline)).await;
    assert!(matches!(offline, Err(Error::NotCached)));
    assert_eq!(bars(&disk, query()).await.unwrap(), expected);
}

#[tokio::test]
async fn built_bars_match_native_ones() {
    let five = Resolution::from_secs(300).unwrap();
    let query = || BarQuery::new(Instrument::new(SYMBOL).unwrap(), five, range(0, 3_600));
    let from_minutes = env(MemoryStore::default(), FakeAdapter::default(), NOW);
    let from_trades = env(
        MemoryStore::default(),
        FakeAdapter::default().with_bars(vec![]),
        NOW,
    );
    let native = env(
        MemoryStore::default(),
        FakeAdapter::default().with_bars(vec![five]),
        NOW,
    );
    let expected = bars(&native, query()).await.unwrap();
    assert_eq!(expected.len(), 12);
    assert_eq!(bars(&from_minutes, query()).await.unwrap(), expected);
    assert_eq!(bars(&from_trades, query()).await.unwrap(), expected);
}

#[tokio::test]
async fn only_closed_bars_are_returned_and_cached() {
    let env = env(MemoryStore::default(), FakeAdapter::default(), 150);
    assert_eq!(bars(&env, minutes(0, 600)).await.unwrap().len(), 2);
    let state = env.coverage(minutes(0, 600)).await.unwrap();
    assert_eq!(state[0].covered, vec![range(0, 120)]);
}

#[tokio::test]
async fn retries_temporary_failures_then_falls_back() {
    let (bad, good) = (FakeAdapter::new("bad"), FakeAdapter::new("good"));
    let env = MarketEnv::builder(MemoryStore::default())
        .adapter(bad.clone())
        .adapter(good.clone())
        .clock(clock(NOW))
        .retry(3, Duration::from_millis(1))
        .build()
        .unwrap();
    bad.fail_next(2);
    let first = env.bars(minutes(0, 60)).next().await.unwrap().unwrap();
    assert_eq!(first.provider, ProviderId::new("bad"));
    bad.fail_next(3);
    let second = env.bars(minutes(60, 120)).next().await.unwrap().unwrap();
    assert_eq!(second.provider, ProviderId::new("good"));
}

#[tokio::test]
async fn watch_fills_the_gap_then_follows() {
    let fake = FakeAdapter::default();
    let env = env(MemoryStore::default(), fake.clone(), 300);
    fake.fail_next(3);
    let mut stream = env.watch(minutes(0, 0));
    assert!(matches!(stream.next().await, Some(Err(Error::Transient(_)))));
    let mut times = Vec::new();
    while times.len() < 8 {
        if let Records::Bars(v) = stream.next().await.unwrap().unwrap().records {
            times.extend(v.iter().map(|b| b.time));
        }
    }
    let expected: Vec<_> = (0..8).map(|i| Timestamp::from_secs(i * 60)).collect();
    assert_eq!(times, expected);
}
