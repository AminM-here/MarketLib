//! Building coarser bars from generated data.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use marketlib_core::{aggregate, Bar, Price, Quantity, Resolution, Timestamp, Trade};

const MINUTE_BARS: i64 = 10_000;
const TRADES: i64 = 500_000;

fn trade(i: i64, spacing: i64) -> Trade {
    Trade {
        time: Timestamp(i * spacing),
        price: Price(i128::from(100 + i % 50)),
        quantity: Quantity(1),
        id: i as u64,
    }
}

fn benchmarks(c: &mut Criterion) {
    let bars: Vec<Bar> = (0..MINUTE_BARS)
        .map(|i| trade(i, Resolution::MINUTE.nanos()).into())
        .collect();
    // One day of evenly spread trades.
    let spacing = Resolution::DAY.nanos() / TRADES;
    let trades: Vec<Trade> = (0..TRADES).map(|i| trade(i, spacing)).collect();

    let targets = [
        ("5m", Resolution::from_secs(300).unwrap()),
        ("1h", Resolution::HOUR),
    ];
    for (name, resolution) in targets {
        let mut group = c.benchmark_group(format!("aggregate_{name}"));
        group.throughput(Throughput::Elements(bars.len() as u64));
        group.bench_function("from_1m_bars", |b| {
            b.iter(|| aggregate(black_box(&bars).iter().copied(), resolution))
        });
        group.throughput(Throughput::Elements(trades.len() as u64));
        group.bench_function("from_trades", |b| {
            b.iter(|| aggregate(black_box(&trades).iter().copied().map(Bar::from), resolution))
        });
        group.finish();
    }
}

criterion_group!(benches, benchmarks);
criterion_main!(benches);
