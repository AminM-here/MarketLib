//! The read path: find gaps, fetch them, store them, return the series.

use std::{sync::Arc, time::Duration};

use async_stream::try_stream;
use futures::StreamExt;

use super::{Chunk, ChunkStream, Coverage, Inner, Provider, Source};
use crate::Timestamp;
use crate::{
    aggregate, Bar, CachePolicy, Capabilities, DataKind, Dataset, Error, ProviderChoice, Records, Request,
    Resolution, Result, Store, TimeRange,
};

/// Bars requested from a provider, or read from disk, in one go.
const BARS_PER_WINDOW: u32 = 10_000;
const TRADE_WINDOW: Duration = Duration::from_secs(3_600);

/// Which stored data answers a request from a given provider.
fn source_kind(wanted: DataKind, caps: &Capabilities) -> Option<DataKind> {
    match wanted {
        DataKind::Trades => caps.trades.then_some(DataKind::Trades),
        DataKind::Bars(res) if caps.bars.contains(&res) => Some(wanted),
        DataKind::Bars(res) => {
            let finer = caps.bars.iter().filter(|f| res.is_built_from(**f)).max();
            match finer {
                Some(f) => Some(DataKind::Bars(*f)),
                None => caps.trades.then_some(DataKind::Trades),
            }
        }
    }
}

pub(super) fn candidates<'a>(inner: &'a Inner, request: &Request) -> Vec<(usize, &'a Provider, DataKind)> {
    let usable = |(i, p): (usize, &'a Provider)| {
        source_kind(request.kind, &p.adapter.capabilities()).map(|kind| (i, p, kind))
    };
    let all = inner.providers.iter().enumerate();
    match &request.provider {
        ProviderChoice::Any => all.filter_map(usable).collect(),
        ProviderChoice::Prefer(ids) => ids
            .iter()
            .filter_map(|id| all.clone().find(|(_, p)| &p.adapter.id() == id))
            .filter_map(usable)
            .collect(),
    }
}

/// The part of the requested range that can be answered now.
fn settled_range(inner: &Inner, request: &Request, caps: &Capabilities) -> TimeRange {
    let settled = inner.clock.now().saturating_sub(caps.publish_delay);
    let TimeRange { start, end } = request.range;
    let (start, end) = match request.kind {
        DataKind::Trades => (start, end.min(settled)),
        // A bar belongs to the range if it opens inside it and has closed.
        DataKind::Bars(res) => (
            start.align_up(res),
            end.align_up(res).min(settled.align_down(res)),
        ),
    };
    TimeRange {
        start,
        end: end.max(start),
    }
}

/// Length of one output chunk. Bar chunks hold a whole number of bars.
fn window(wanted: DataKind, source: DataKind) -> Duration {
    let base = match source {
        DataKind::Trades => TRADE_WINDOW,
        DataKind::Bars(res) => res.duration() * BARS_PER_WINDOW,
    };
    match wanted {
        DataKind::Trades => base,
        DataKind::Bars(res) => {
            let bars = (base.as_secs() / u64::from(res.secs())).max(1) as u32;
            res.duration() * bars
        }
    }
}

pub(super) async fn blocking<T: Send + 'static>(
    store: &Arc<dyn Store>,
    job: impl FnOnce(&dyn Store) -> Result<T> + Send + 'static,
) -> Result<T> {
    let store = store.clone();
    let task = tokio::task::spawn_blocking(move || job(store.as_ref()));
    task.await.map_err(|e| Error::Storage(e.to_string()))?
}

async fn call_adapter(provider: &Provider, dataset: &Dataset, range: TimeRange) -> Result<Records> {
    let pause = provider.adapter.capabilities().min_request_interval;
    {
        let mut last = provider.last_call.lock().await;
        if let Some(at) = *last {
            tokio::time::sleep_until(at + pause).await;
        }
        *last = Some(tokio::time::Instant::now());
    }
    let adapter = &provider.adapter;
    match dataset.kind {
        DataKind::Bars(res) => adapter
            .fetch_bars(&dataset.instrument, res, range)
            .await
            .map(Records::Bars),
        DataKind::Trades => adapter
            .fetch_trades(&dataset.instrument, range)
            .await
            .map(Records::Trades),
    }
}

async fn fetch(inner: &Inner, provider: &Provider, dataset: &Dataset, range: TimeRange) -> Result<Records> {
    let attempts = if provider.adapter.capabilities().retries_requests {
        1
    } else {
        inner.attempts
    };
    let mut delay = inner.retry_delay;
    let mut attempt = 1;
    loop {
        match call_adapter(provider, dataset, range).await {
            Err(Error::Transient(_)) if attempt < attempts => {
                tokio::time::sleep(delay).await;
                delay *= 2;
                attempt += 1;
            }
            Ok(mut records) => {
                records.normalize(range);
                return Ok(records);
            }
            Err(e) => return Err(e),
        }
    }
}

/// The parts of a fetched range to mark as done. Before `horizon` that is all of
/// it; later, only where data arrived, so late publications are asked for again.
fn confirmed(piece: TimeRange, records: &Records, kind: DataKind, horizon: Timestamp) -> Vec<TimeRange> {
    if piece.end <= horizon {
        return vec![piece];
    }
    let mut out = Vec::new();
    if piece.start < horizon {
        out.push(TimeRange {
            start: piece.start,
            end: horizon,
        });
    }
    let recent = piece.start.max(horizon);
    let mut add = |start: Timestamp, end: Timestamp| {
        let (start, end) = (start.max(recent), end.min(piece.end));
        if start >= end {
            return;
        }
        match out.last_mut() {
            Some(last) if last.end >= start => last.end = last.end.max(end),
            _ => out.push(TimeRange { start, end }),
        }
    };
    match (records, kind) {
        (Records::Bars(bars), DataKind::Bars(res)) => bars
            .iter()
            .for_each(|b| add(b.time, b.time.saturating_add(res.duration()))),
        // Trades are published in order, so only the empty tail is in doubt.
        (Records::Trades(trades), _) => {
            if let Some(last) = trades.last() {
                add(recent, last.time.saturating_add(Duration::from_nanos(1)))
            }
        }
        _ => {}
    }
    out
}

/// Makes sure `range` of the source data is cached, then returns it.
async fn load(
    inner: &Inner,
    provider: &Provider,
    dataset: Dataset,
    range: TimeRange,
    policy: CachePolicy,
) -> Result<Records> {
    let missing = if policy == CachePolicy::Refresh {
        vec![range]
    } else {
        let key = dataset.clone();
        let covered = blocking(&inner.store, move |s| s.coverage(&key)).await?;
        range.subtract(&covered)
    };
    if policy == CachePolicy::Offline && !missing.is_empty() {
        return Err(Error::NotCached);
    }
    let span = window(dataset.kind, dataset.kind);
    for piece in missing.into_iter().flat_map(|gap| gap.split(span)) {
        let records = fetch(inner, provider, &dataset, piece).await?;
        let horizon = inner.clock.now().saturating_sub(inner.recheck);
        let ranges = confirmed(piece, &records, dataset.kind, horizon);
        let key = dataset.clone();
        blocking(&inner.store, move |s| {
            ranges.into_iter().try_for_each(|r| s.write(&key, r, &records))
        })
        .await?;
    }
    blocking(&inner.store, move |s| s.read(&dataset, range)).await
}

fn build(records: Records, resolution: Resolution) -> Records {
    Records::Bars(match records {
        Records::Bars(bars) => aggregate(bars, resolution),
        Records::Trades(trades) => aggregate(trades.into_iter().map(Bar::from), resolution),
    })
}

async fn chunk(
    inner: &Inner,
    provider: &Provider,
    request: &Request,
    source: DataKind,
    range: TimeRange,
) -> Result<Chunk> {
    let id = provider.adapter.id();
    let dataset = Dataset {
        provider: id.clone(),
        instrument: request.instrument.clone(),
        kind: source,
    };
    let records = load(inner, provider, dataset, range, request.cache).await?;
    let (records, source) = match request.kind {
        DataKind::Bars(res) if source != request.kind => (build(records, res), Source::Built(source)),
        _ => (records, Source::Native),
    };
    Ok(Chunk {
        provider: id,
        source,
        kind: request.kind,
        range,
        records,
    })
}

/// Streams chunks from one provider: the first that can serve the first window.
pub(super) fn stream(inner: Arc<Inner>, request: Request) -> ChunkStream {
    try_stream! {
        let mut chosen = None;
        let mut failure = None;
        let mut nothing_due = false;
        for (_, provider, source) in candidates(&inner, &request) {
            let range = settled_range(&inner, &request, &provider.adapter.capabilities());
            let mut windows = range.split(window(request.kind, source));
            let Some(first) = windows.next() else {
                nothing_due = true;
                continue;
            };
            match chunk(&inner, provider, &request, source, first).await {
                Ok(c) => {
                    chosen = Some((provider, source, windows, c));
                    break;
                }
                Err(e) => failure = Some(e),
            }
        }
        let Some((provider, source, windows, first)) = chosen else {
            match failure {
                Some(e) => Err(e)?,
                None if nothing_due => {}
                None => Err(Error::NoProvider)?,
            }
            return;
        };
        // Empty chunks are still emitted so `watch` can track progress.
        yield first;
        for range in windows {
            yield chunk(&inner, provider, &request, source, range).await?;
        }
    }
    .boxed()
}

pub(super) async fn coverage(inner: &Inner, request: &Request) -> Result<Vec<Coverage>> {
    let mut out = Vec::new();
    for (_, provider, source) in candidates(inner, request) {
        let range = settled_range(inner, request, &provider.adapter.capabilities());
        let id = provider.adapter.id();
        let dataset = Dataset {
            provider: id.clone(),
            instrument: request.instrument.clone(),
            kind: source,
        };
        let covered = blocking(&inner.store, move |s| s.coverage(&dataset)).await?;
        let missing = range.subtract(&covered);
        let covered = covered
            .iter()
            .map(|c| TimeRange {
                start: c.start.max(range.start),
                end: c.end.min(range.end),
            })
            .filter(|c| !c.is_empty())
            .collect();
        out.push(Coverage {
            provider: id,
            covered,
            missing,
        });
    }
    Ok(out)
}

pub(super) async fn invalidate(inner: &Inner, request: &Request) -> Result<()> {
    for (_, provider, source) in candidates(inner, request) {
        let TimeRange { start, end } = request.range;
        // Built bars depend on every source record in the whole bar.
        let range = match request.kind {
            DataKind::Bars(res) => TimeRange {
                start: start.align_up(res),
                end: end.align_up(res),
            },
            DataKind::Trades => request.range,
        };
        let dataset = Dataset {
            provider: provider.adapter.id(),
            instrument: request.instrument.clone(),
            kind: source,
        };
        blocking(&inner.store, move |s| s.invalidate(&dataset, range)).await?;
    }
    Ok(())
}
