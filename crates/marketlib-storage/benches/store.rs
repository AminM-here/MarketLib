//! `ParquetStore` with generated data in a temporary directory.

use criterion::{criterion_group, criterion_main, BatchSize, BenchmarkId, Criterion};
use marketlib_core::{
    Bar, DataKind, Dataset, Instrument, Price, ProviderId, Quantity, Records, Resolution, Store, TimeRange,
    Timestamp, Trade,
};
use marketlib_storage::ParquetStore;
use tempfile::TempDir;

/// A midnight, so a day of trades fills exactly one file.
const DAY_START: i64 = 1_699_920_000;
const DAY_SIZES: [u64; 2] = [50_000, 500_000];

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs(DAY_START + secs)
}

fn range(from: i64, to: i64) -> TimeRange {
    TimeRange::new(at(from), at(to)).unwrap()
}

fn dataset(kind: DataKind) -> Dataset {
    Dataset {
        provider: ProviderId::new("bench"),
        instrument: Instrument::new("BTC/USD").unwrap(),
        kind,
    }
}

fn trade(time: Timestamp, id: u64) -> Trade {
    Trade {
        time,
        price: Price(i128::from(100 + id % 50)),
        quantity: Quantity(1),
        id,
    }
}

/// `count` trades, leaving the last second of the day free for appends.
fn day_of_trades(count: u64) -> Records {
    let spacing = Timestamp::from_secs(86_399).0 / count as i64;
    Records::Trades(
        (0..count)
            .map(|i| trade(Timestamp(at(0).0 + i as i64 * spacing), i))
            .collect(),
    )
}

fn minute_bars(count: i64) -> Records {
    Records::Bars(
        (0..count)
            .map(|i| trade(at(i * 60), i as u64).into())
            .collect::<Vec<Bar>>(),
    )
}

fn empty_store() -> (TempDir, ParquetStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = ParquetStore::open(dir.path()).unwrap();
    (dir, store)
}

fn filled(kind: DataKind, range: TimeRange, records: &Records) -> (TempDir, ParquetStore) {
    let (dir, store) = empty_store();
    store.write(&dataset(kind), range, records).unwrap();
    (dir, store)
}

fn append(c: &mut Criterion) {
    let mut group = c.benchmark_group("append_one_trade");
    group.sample_size(20);
    let key = dataset(DataKind::Trades);
    for size in DAY_SIZES {
        let (_dir, store) = filled(DataKind::Trades, range(0, 86_399), &day_of_trades(size));
        // Each iteration adds a new trade, as `watch` would, merges included.
        let mut next = at(86_399).0;
        group.bench_function(BenchmarkId::from_parameter(size), |b| {
            b.iter(|| {
                let time = Timestamp(next);
                next += 1;
                let one = Records::Trades(vec![trade(time, size)]);
                let range = TimeRange::new(time, Timestamp(next)).unwrap();
                store.write(&key, range, &one).unwrap()
            })
        });
    }
    group.finish();
}

fn read(c: &mut Criterion) {
    let mut group = c.benchmark_group("cached_read");
    group.sample_size(20);

    let minute = DataKind::Bars(Resolution::MINUTE);
    let (_bar_dir, bars) = filled(minute, range(0, 10_000 * 60), &minute_bars(10_000));
    for count in [100, 10_000] {
        group.bench_function(BenchmarkId::new("bars", count), |b| {
            b.iter(|| bars.read(&dataset(minute), range(0, count * 60)).unwrap())
        });
    }

    let (_trade_dir, trades) = filled(DataKind::Trades, range(0, 86_399), &day_of_trades(500_000));
    // One minute, then the whole day.
    for (name, seconds) in [("minute", 60), ("day", 86_399)] {
        group.bench_function(BenchmarkId::new("trades", name), |b| {
            b.iter(|| {
                trades
                    .read(&dataset(DataKind::Trades), range(0, seconds))
                    .unwrap()
            })
        });
    }
    group.finish();
}

fn bulk_write(c: &mut Criterion) {
    let mut group = c.benchmark_group("write_full_day");
    group.sample_size(10);
    let key = dataset(DataKind::Trades);
    for size in DAY_SIZES {
        let day = day_of_trades(size);
        group.bench_function(BenchmarkId::new("trades", size), |b| {
            b.iter_batched_ref(
                empty_store,
                |(_, store)| store.write(&key, range(0, 86_399), &day).unwrap(),
                BatchSize::PerIteration,
            )
        });
    }
    group.finish();
}

criterion_group!(benches, append, read, bulk_write);
criterion_main!(benches);
