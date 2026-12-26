//! Real-time watching by polling through the read path, so gaps fill themselves.

use std::sync::Arc;

use async_stream::stream;
use futures::StreamExt;

use super::{load, Chunk, ChunkStream, Inner};
use crate::{CachePolicy, DataKind, Error, ProviderChoice, Records, Request, TimeRange, Timestamp};

const MAX_BACKOFF: std::time::Duration = std::time::Duration::from_secs(30);

/// When the next data can be expected.
fn next_poll(inner: &Inner, request: &Request) -> Timestamp {
    let now = inner.clock.now();
    let delay = load::candidates(inner, request)
        .first()
        .map(|(_, p, _)| p.adapter.capabilities().publish_delay)
        .unwrap_or_default();
    match request.kind {
        DataKind::Trades => now.saturating_add(inner.trade_poll),
        DataKind::Bars(res) => now
            .saturating_sub(delay)
            .align_down(res)
            .saturating_add(res.duration())
            .saturating_add(delay),
    }
}

/// Where to continue. For bars, a recent empty tail is not passed over, so a
/// bar published late is still delivered.
fn advance(inner: &Inner, cursor: Timestamp, chunk: &Chunk) -> Timestamp {
    let Records::Bars(bars) = &chunk.records else {
        return chunk.range.end;
    };
    let DataKind::Bars(res) = chunk.kind else {
        return chunk.range.end;
    };
    let delivered = bars
        .last()
        .map_or(cursor, |b| b.time.saturating_add(res.duration()));
    let horizon = inner.clock.now().saturating_sub(inner.recheck);
    cursor.max(delivered).max(chunk.range.end.min(horizon))
}

pub(super) fn stream(inner: Arc<Inner>, mut request: Request) -> ChunkStream {
    request.cache = CachePolicy::Default;
    let mut cursor = request.range.start;
    let mut backoff = inner.retry_delay;
    stream! {
        loop {
            // Taken before loading, so a bar closing meanwhile is not slept through.
            let wake = next_poll(&inner, &request);
            request.range = TimeRange { start: cursor, end: Timestamp(i64::MAX).max(cursor) };
            // A temporary failure leaves the cursor in place, to be retried soon.
            let mut failed = false;
            let mut chunks = load::stream(inner.clone(), request.clone());
            while let Some(item) = chunks.next().await {
                match item {
                    Ok(chunk) => {
                        cursor = advance(&inner, cursor, &chunk);
                        // Stay with one provider once it has delivered.
                        request.provider = ProviderChoice::Prefer(vec![chunk.provider.clone()]);
                        if !chunk.records.is_empty() {
                            yield Ok(chunk);
                        }
                    }
                    Err(e @ Error::Transient(_)) => {
                        failed = true;
                        yield Err(e);
                    }
                    Err(e) => {
                        yield Err(e);
                        return;
                    }
                }
            }
            let wake = if failed {
                let retry = inner.clock.now().saturating_add(backoff);
                backoff = (backoff * 2).min(MAX_BACKOFF);
                wake.min(retry)
            } else {
                backoff = inner.retry_delay;
                wake
            };
            inner.clock.sleep_until(wake).await;
        }
    }
    .boxed()
}
