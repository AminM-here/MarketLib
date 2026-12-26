use std::time::Duration;

use futures::{StreamExt, TryStreamExt};
use marketlib_adapters::fake::{FakeAdapter, SYMBOL};
use marketlib_core::*;
use marketlib_storage::{MemoryStore, ParquetStore};

fn env(store: impl Store + 'static, fake: FakeAdapter) -> MarketEnv {
    MarketEnv::builder(store)
        .adapter(fake)
        .retry(3, Duration::from_millis(5))
        .build()
        .unwrap()
}

fn id() -> ProviderId {
    ProviderId::new("fake")
}

fn symbol() -> Instrument {
    Instrument::new(SYMBOL).unwrap()
}

async fn next(events: &mut Subscription) -> Event {
    tokio::time::timeout(Duration::from_secs(5), events.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn subscribe_reconnects_and_reports_the_gap() {
    let fake = FakeAdapter::default();
    fake.disconnect_after(2);
    let env = env(MemoryStore::default(), fake);
    let mut events = env
        .subscribe(&id(), vec![symbol()], vec![Channel::Trades])
        .await
        .unwrap();
    let kinds = [
        next(&mut events).await,
        next(&mut events).await,
        next(&mut events).await,
    ];
    assert!(matches!(kinds[2].data, EventData::Gap(Gap::Disconnected)));
    assert!(matches!(next(&mut events).await.data, EventData::Trade(_)));
    let health = env.health(&id()).unwrap();
    assert_eq!((health.connected, health.gaps), (1, 1));
    drop(events);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(env.health(&id()).unwrap().connected, 0);
}

#[tokio::test]
async fn slow_consumers_are_told_what_they_lost() {
    let env = env(MemoryStore::default(), FakeAdapter::default());
    let options = SubscribeOptions {
        buffer: 3,
        ..Default::default()
    };
    let mut events = env
        .subscribe_with(&id(), vec![symbol()], vec![Channel::Trades], options)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut lost = 0;
    for _ in 0..10 {
        if let EventData::Gap(Gap::Dropped(n)) = next(&mut events).await.data {
            lost += n;
            break;
        }
    }
    assert!(lost > 0);
    assert!(env.health(&id()).unwrap().dropped >= lost);
}

#[tokio::test]
async fn recordings_survive_restart_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let first = env(ParquetStore::open(dir.path()).unwrap(), FakeAdapter::default());
    let options = SubscribeOptions {
        record: Some(Duration::from_secs(3600)),
        ..Default::default()
    };
    let channels = vec![Channel::Trades, Channel::Quotes, Channel::Book];
    let mut events = first
        .subscribe_with(&id(), vec![symbol()], channels, options)
        .await
        .unwrap();
    let mut seen = Vec::new();
    while seen.len() < 20 {
        seen.push(next(&mut events).await);
    }
    drop(events);
    drop(first);
    tokio::time::sleep(Duration::from_millis(600)).await;

    let second = env(ParquetStore::open(dir.path()).unwrap(), FakeAdapter::default());
    let all = TimeRange::new(Timestamp(0), Timestamp(i64::MAX)).unwrap();
    let pages: Vec<Vec<Event>> = second
        .recorded(RecordedQuery::new(id(), symbol(), all))
        .try_collect()
        .await
        .unwrap();
    let recorded = pages.concat();
    assert_eq!(recorded[..20], seen[..]);
}

#[tokio::test]
async fn live_book_resyncs_and_snapshots_are_limited() {
    let fake = FakeAdapter::default();
    fake.disconnect_after(3);
    let env = env(MemoryStore::default(), fake);
    let mut book = env.live_book(&id(), &symbol(), 2).await.unwrap();
    let (mut lost, mut restored) = (false, false);
    while !restored {
        assert!(tokio::time::timeout(Duration::from_secs(5), book.changed())
            .await
            .unwrap());
        match book.snapshot() {
            None => lost = true,
            Some(s) => {
                assert_eq!((s.bids.len(), s.asks.len()), (2, 2));
                restored = lost;
            }
        }
    }
    let snapshot = env.order_book(&id(), &symbol(), 3).await.unwrap();
    assert_eq!(snapshot.bids[0].price.to_string(), "99.99");
    assert_eq!(
        env.instrument(&id(), &symbol())
            .await
            .unwrap()
            .price_step
            .to_string(),
        "0.01"
    );
}
