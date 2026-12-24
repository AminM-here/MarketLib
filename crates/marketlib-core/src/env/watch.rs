//! Real-time watching by polling through the read path, so gaps fill themselves.

use std::sync::Arc;

use async_stream::stream;
use futures::StreamExt;

use super::{load, ChunkStream, Inner};
use crate::{CachePolicy, DataKind, Error, ProviderChoice, Request, TimeRange, Timestamp};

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

pub(super) fn stream(inner: Arc<Inner>, mut request: Request) -> ChunkStream {
    request.cache = CachePolicy::Default;
    let mut cursor = request.range.start;
    stream! {
        loop {
            // Taken before loading, so a bar closing meanwhile is not slept through.
            let wake = next_poll(&inner, &request);
            request.range = TimeRange { start: cursor, end: Timestamp(i64::MAX).max(cursor) };
            // A temporary failure leaves the cursor in place, to be retried.
            let mut chunks = load::stream(inner.clone(), request.clone());
            while let Some(item) = chunks.next().await {
                match item {
                    Ok(chunk) => {
                        cursor = chunk.range.end;
                        // Stay with one provider once it has delivered.
                        request.provider = ProviderChoice::Prefer(vec![chunk.provider.clone()]);
                        if !chunk.records.is_empty() {
                            yield Ok(chunk);
                        }
                    }
                    Err(e @ Error::Transient(_)) => yield Err(e),
                    Err(e) => {
                        yield Err(e);
                        return;
                    }
                }
            }
            inner.clock.sleep_until(wake).await;
        }
    }
    .boxed()
}
