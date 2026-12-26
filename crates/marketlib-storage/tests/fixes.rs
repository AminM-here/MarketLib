//! Regression tests for reported issues.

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

#[derive(Clone)]
struct ManualClock(Arc<AtomicI64>);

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

fn clock(secs: i64) -> ManualClock {
    ManualClock(Arc::new(AtomicI64::new(Timestamp::from_secs(secs).0)))
}

fn range(a: i64, b: i64) -> TimeRange {
    TimeRange::new(Timestamp::from_secs(a), Timestamp::from_secs(b)).unwrap()
}

fn query(resolution: Resolution, range: TimeRange) -> BarQuery {
    BarQuery::new(Instrument::new(SYMBOL).unwrap(), resolution, range)
}

async fn count(env: &MarketEnv, query: BarQuery) -> usize {
    let chunks: Vec<Chunk> = env.bars(query).try_collect().await.unwrap();
    chunks.iter().map(|c| c.records.len()).sum()
}

/// Publishes minute bars only up to a movable point.
#[derive(Clone)]
struct Late(Arc<AtomicI64>);

#[async_trait]
impl Adapter for Late {
    fn id(&self) -> ProviderId {
        ProviderId::new("late")
    }
    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::default();
        caps.bars = vec![Resolution::MINUTE];
        caps
    }
    async fn instruments(&self) -> Result<Vec<Instrument>> {
        Ok(vec![])
    }
    async fn fetch_bars(&self, _: &Instrument, _: Resolution, range: TimeRange) -> Result<Vec<Bar>> {
        let published = self.0.load(Ordering::SeqCst);
        Ok((0..published)
            .map(|i| Timestamp::from_secs(i * 60))
            .filter(|t| range.contains(*t))
            .map(|time| {
                Bar::from(Trade {
                    time,
                    price: Price(1),
                    quantity: Quantity(1),
                    id: 0,
                })
            })
            .collect())
    }
}

#[tokio::test]
async fn late_bars_reach_the_cache_and_watch() {
    let late = Late(Arc::new(AtomicI64::new(3)));
    let env = MarketEnv::builder(MemoryStore::default())
        .adapter(late.clone())
        .clock(Arc::new(clock(300)))
        .build()
        .unwrap();
    assert_eq!(count(&env, query(Resolution::MINUTE, range(0, 300))).await, 3);
    let mut watched = env.watch(query(Resolution::MINUTE, range(0, 0)));
    assert_eq!(watched.next().await.unwrap().unwrap().records.len(), 3);
    late.0.store(5, Ordering::SeqCst);
    assert_eq!(watched.next().await.unwrap().unwrap().records.len(), 2);
    assert_eq!(count(&env, query(Resolution::MINUTE, range(0, 300))).await, 5);
}

#[tokio::test]
async fn watch_retries_daily_bars_quickly() {
    let fake = FakeAdapter::default().with_bars(vec![Resolution::DAY]);
    let time = clock(200_000);
    let env = MarketEnv::builder(MemoryStore::default())
        .adapter(fake.clone())
        .clock(Arc::new(time.clone()))
        .retry(1, Duration::from_secs(1))
        .build()
        .unwrap();
    fake.fail_next(3);
    let mut watched = env.watch(query(Resolution::DAY, range(0, 0)));
    for _ in 0..3 {
        assert!(watched.next().await.unwrap().is_err());
    }
    assert!(watched.next().await.unwrap().is_ok());
    assert!(time.now() <= Timestamp::from_secs(200_000 + 1 + 2 + 4));
}

#[tokio::test]
async fn an_empty_settled_range_falls_back() {
    struct Slow;
    #[async_trait]
    impl Adapter for Slow {
        fn id(&self) -> ProviderId {
            ProviderId::new("slow")
        }
        fn capabilities(&self) -> Capabilities {
            let mut caps = Capabilities::default();
            caps.bars = vec![Resolution::MINUTE];
            caps.publish_delay = Duration::from_secs(900);
            caps
        }
        async fn instruments(&self) -> Result<Vec<Instrument>> {
            Ok(vec![])
        }
    }
    let env = MarketEnv::builder(MemoryStore::default())
        .adapter(Slow)
        .adapter(FakeAdapter::default())
        .clock(Arc::new(clock(1_000)))
        .build()
        .unwrap();
    assert_eq!(count(&env, query(Resolution::MINUTE, range(600, 900))).await, 5);
}

#[tokio::test]
async fn spellings_share_a_cache_and_quotes_are_never_swapped() {
    let fake = FakeAdapter::default();
    let env = MarketEnv::builder(MemoryStore::default())
        .adapter(fake.clone())
        .clock(Arc::new(clock(1_000_000)))
        .build()
        .unwrap();
    for spelling in ["FAKE/USD", "fake-usd"] {
        let query = BarQuery::new(
            Instrument::new(spelling).unwrap(),
            Resolution::MINUTE,
            range(0, 300),
        );
        assert_eq!(count(&env, query).await, 5);
    }
    assert_eq!(fake.calls(), 1);
    let other = BarQuery::new(
        Instrument::new("FAKE/USDT").unwrap(),
        Resolution::MINUTE,
        range(0, 300),
    );
    let first = env.bars(other).next().await.unwrap();
    assert!(matches!(first, Err(Error::UnknownInstrument(_))));
}

#[test]
fn a_cache_directory_has_one_owner() {
    let dir = tempfile::tempdir().unwrap();
    let first = ParquetStore::open(dir.path()).unwrap();
    assert!(ParquetStore::open(dir.path()).is_err());
    drop(first);
    assert!(ParquetStore::open(dir.path()).is_ok());
}

#[test]
fn many_appends_stay_in_few_files_and_can_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let store = ParquetStore::open(dir.path()).unwrap();
    let key = Dataset {
        provider: ProviderId::new("P"),
        instrument: Instrument::new("X/USD").unwrap(),
        kind: DataKind::Trades,
    };
    let trade = |i: i64, price| Trade {
        time: Timestamp::from_secs(i),
        price: Price(price),
        quantity: Quantity(1),
        id: i as u64,
    };
    for i in 0..300 {
        store
            .write(&key, range(i, i + 1), &Records::Trades(vec![trade(i, 1)]))
            .unwrap();
    }
    let files = std::fs::read_dir(dir.path().join("data/P/X%2FUSD/trades"))
        .unwrap()
        .count();
    assert!(files <= 10, "{files} files");
    store
        .write(&key, range(100, 200), &Records::Trades(vec![trade(150, 2)]))
        .unwrap();
    let Records::Trades(all) = store.read(&key, range(0, 300)).unwrap() else {
        panic!()
    };
    assert_eq!(all.len(), 201);
    assert_eq!(all[100], trade(150, 2));
    store.invalidate(&key, range(0, 300)).unwrap();
    assert!(store.read(&key, range(0, 300)).unwrap().is_empty());
}
