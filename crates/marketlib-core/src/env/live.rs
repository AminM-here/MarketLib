//! Live subscriptions, order books, health and recording.

use std::{
    collections::BTreeMap,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard},
    task::{Context, Poll},
    time::Duration,
};

use futures::{stream::BoxStream, Stream, StreamExt};
use tokio::{sync::mpsc, sync::watch, task::JoinHandle};

use super::{load::blocking, Inner, MarketEnv};
use crate::{
    Adapter, Channel, Error, Event, EventData, Feed, Gap, Health, Instrument, InstrumentInfo, Level,
    OrderBook, Price, ProviderId, Quantity, RecordedQuery, Result, SubscribeOptions,
};

const MAX_BACKOFF: Duration = Duration::from_secs(30);
const RECORD_BATCH: usize = 1_000;
const RECORD_PAGE: usize = 5_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// One adapter connection that reconnects, reporting breaks as gaps.
struct Connection {
    inner: Arc<Inner>,
    provider: usize,
    instruments: Vec<Instrument>,
    channels: Vec<Channel>,
    stream: Option<BoxStream<'static, Result<Feed>>>,
    backoff: Duration,
    finished: bool,
}

impl Connection {
    async fn open(
        inner: Arc<Inner>,
        provider: usize,
        instruments: Vec<Instrument>,
        channels: Vec<Channel>,
    ) -> Result<Self> {
        let backoff = inner.retry_delay;
        let mut connection = Self {
            inner,
            provider,
            instruments,
            channels,
            stream: None,
            backoff,
            finished: false,
        };
        connection.connect().await?;
        Ok(connection)
    }

    fn health<T>(&self, change: impl FnOnce(&mut Health) -> T) -> T {
        change(&mut lock(&self.inner.providers[self.provider].health))
    }

    async fn connect(&mut self) -> Result<()> {
        let adapter = &self.inner.providers[self.provider].adapter;
        self.stream = Some(adapter.stream(&self.instruments, &self.channels).await?);
        self.health(|h| h.connected += 1);
        Ok(())
    }

    fn disconnect(&mut self) {
        if self.stream.take().is_some() {
            self.health(|h| h.connected -= 1);
        }
    }

    fn gaps(&self) -> Vec<Result<Feed>> {
        let now = self.inner.clock.now();
        self.health(|h| h.gaps += 1);
        self.instruments
            .iter()
            .map(|i| {
                Ok(Feed {
                    instrument: i.clone(),
                    exchange_time: now,
                    sequence: None,
                    data: EventData::Gap(Gap::Disconnected),
                })
            })
            .collect()
    }

    /// The next messages. `None` after a permanent error.
    async fn next(&mut self) -> Option<Vec<Result<Feed>>> {
        loop {
            if self.finished {
                return None;
            }
            let Some(stream) = self.stream.as_mut() else {
                tokio::time::sleep(self.backoff).await;
                self.backoff = (self.backoff * 2).min(MAX_BACKOFF);
                match self.connect().await {
                    Ok(()) => {}
                    Err(e) => {
                        self.health(|h| h.last_error = Some(e.to_string()));
                        if !matches!(e, Error::Transient(_)) {
                            self.finished = true;
                            return Some(vec![Err(e)]);
                        }
                    }
                }
                continue;
            };
            match stream.next().await {
                Some(Ok(feed)) => {
                    self.backoff = self.inner.retry_delay;
                    if matches!(feed.data, EventData::Gap(_)) {
                        self.health(|h| h.gaps += 1);
                    }
                    return Some(vec![Ok(feed)]);
                }
                ended => {
                    if let Some(Err(e)) = ended {
                        self.health(|h| h.last_error = Some(e.to_string()));
                        if !matches!(e, Error::Transient(_)) {
                            self.disconnect();
                            self.finished = true;
                            return Some(vec![Err(e)]);
                        }
                    }
                    self.disconnect();
                    return Some(self.gaps());
                }
            }
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Live events. Dropping it unsubscribes.
pub struct Subscription {
    events: mpsc::Receiver<Result<Event>>,
}

impl Stream for Subscription {
    type Item = Result<Event>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.events.poll_recv(context)
    }
}

/// Writes events in batches behind delivery.
fn recorder(inner: Arc<Inner>, retention: Duration, mut input: mpsc::Receiver<Event>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut batch = Vec::new();
        while input.recv_many(&mut batch, RECORD_BATCH).await > 0 {
            let events = std::mem::take(&mut batch);
            let provider = events[0].provider.clone();
            let keep_from = inner.clock.now().saturating_sub(retention);
            let written = blocking(&inner.store, move |s| s.append_events(&events, keep_from)).await;
            if let Err(e) = written {
                if let Some(p) = inner.providers.iter().find(|p| p.adapter.id() == provider) {
                    lock(&p.health).last_error = Some(format!("recording: {e}"));
                }
            }
            // Lets a batch build up; a crash loses about this much.
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
}

/// Sends without blocking, and tells the receiver what it missed.
struct Outlet<T> {
    sender: mpsc::Sender<T>,
    lost: u64,
}

impl<T> Outlet<T> {
    /// Returns how many items were lost now.
    fn send(&mut self, item: T, marker: impl FnOnce(u64) -> T) -> u64 {
        if self.lost > 0 && self.sender.capacity() >= 2 && self.sender.try_send(marker(self.lost)).is_ok() {
            self.lost = 0;
        }
        if self.lost > 0 || self.sender.try_send(item).is_err() {
            self.lost += 1;
            return 1;
        }
        0
    }
}

impl Inner {
    fn provider_index(&self, id: &ProviderId) -> Result<usize> {
        self.providers
            .iter()
            .position(|p| &p.adapter.id() == id)
            .ok_or(Error::NoProvider)
    }

    fn adapter(&self, id: &ProviderId) -> Result<&Arc<dyn Adapter>> {
        Ok(&self.providers[self.provider_index(id)?].adapter)
    }

    fn event(&self, provider: &ProviderId, feed: Feed) -> Event {
        Event {
            provider: provider.clone(),
            instrument: feed.instrument,
            exchange_time: feed.exchange_time,
            received: self.clock.now(),
            sequence: feed.sequence,
            data: feed.data,
        }
    }
}

async fn forward(
    mut connection: Connection,
    id: ProviderId,
    sender: mpsc::Sender<Result<Event>>,
    record: Option<mpsc::Sender<Event>>,
) {
    let closed = sender.clone();
    let mut consumer = Outlet { sender, lost: 0 };
    let mut recording = record.map(|sender| Outlet { sender, lost: 0 });
    loop {
        let items = tokio::select! {
            _ = closed.closed() => return,
            items = connection.next() => items,
        };
        let Some(items) = items else { return };
        for item in items {
            let event = match item {
                Ok(feed) => connection.inner.event(&id, feed),
                Err(e) => {
                    let _ = closed.send(Err(e)).await;
                    return;
                }
            };
            let marker = |count| Event {
                data: EventData::Gap(Gap::Dropped(count)),
                ..event.clone()
            };
            let mut dropped = 0;
            if let Some(recording) = recording.as_mut() {
                dropped += recording.send(event.clone(), marker);
            }
            let marker = |count| Ok(marker(count));
            dropped += consumer.send(Ok(event.clone()), marker);
            connection.health(|h| {
                h.events += 1;
                h.dropped += dropped;
                h.last_event = Some(event.received);
                let lag = event.received.0.saturating_sub(event.exchange_time.0);
                h.lag = Some(Duration::from_nanos(u64::try_from(lag).unwrap_or(0)));
            });
        }
    }
}

#[derive(Default)]
struct Book {
    synced: bool,
    time: i64,
    bids: BTreeMap<Price, Quantity>,
    asks: BTreeMap<Price, Quantity>,
}

fn apply(side: &mut BTreeMap<Price, Quantity>, levels: &[Level]) {
    for level in levels {
        if level.quantity.0 == 0 {
            side.remove(&level.price);
        } else {
            side.insert(level.price, level.quantity);
        }
    }
}

impl Book {
    fn update(&mut self, feed: &Feed) {
        match &feed.data {
            EventData::BookSnapshot(book) => {
                *self = Book {
                    synced: true,
                    ..Default::default()
                };
                apply(&mut self.bids, &book.bids);
                apply(&mut self.asks, &book.asks);
            }
            EventData::BookUpdate { bids, asks } if self.synced => {
                apply(&mut self.bids, bids);
                apply(&mut self.asks, asks);
            }
            EventData::Gap(_) => *self = Book::default(),
            _ => return,
        }
        self.time = feed.exchange_time.0;
    }
}

/// A local order book kept up to date in the background.
pub struct LiveBook {
    book: Arc<Mutex<Book>>,
    changes: watch::Receiver<()>,
    depth: usize,
    task: JoinHandle<()>,
}

impl LiveBook {
    /// The top levels, or `None` while the book is out of sync.
    pub fn snapshot(&self) -> Option<OrderBook> {
        let book = lock(&self.book);
        let level = |(p, q): (&Price, &Quantity)| Level {
            price: *p,
            quantity: *q,
        };
        book.synced.then(|| OrderBook {
            time: crate::Timestamp(book.time),
            bids: book.bids.iter().rev().take(self.depth).map(level).collect(),
            asks: book.asks.iter().take(self.depth).map(level).collect(),
            sequence: None,
        })
    }

    /// Waits for the next change. Returns false once the feed has ended.
    pub async fn changed(&mut self) -> bool {
        self.changes.changed().await.is_ok()
    }
}

impl Drop for LiveBook {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MarketEnv {
    pub async fn instrument(&self, provider: &ProviderId, instrument: &Instrument) -> Result<InstrumentInfo> {
        self.inner.adapter(provider)?.instrument(instrument).await
    }

    /// The current book, fetched now and never cached.
    pub async fn order_book(
        &self,
        provider: &ProviderId,
        instrument: &Instrument,
        depth: usize,
    ) -> Result<OrderBook> {
        let mut book = self
            .inner
            .adapter(provider)?
            .order_book(instrument, depth)
            .await?;
        book.bids.truncate(depth);
        book.asks.truncate(depth);
        Ok(book)
    }

    pub async fn subscribe(
        &self,
        provider: &ProviderId,
        instruments: Vec<Instrument>,
        channels: Vec<Channel>,
    ) -> Result<Subscription> {
        self.subscribe_with(provider, instruments, channels, SubscribeOptions::default())
            .await
    }

    /// Fails if the first connection does. Later breaks arrive as gap events.
    pub async fn subscribe_with(
        &self,
        provider: &ProviderId,
        instruments: Vec<Instrument>,
        channels: Vec<Channel>,
        options: SubscribeOptions,
    ) -> Result<Subscription> {
        if instruments.is_empty() || channels.is_empty() {
            return Err(Error::Invalid(
                "subscribe needs an instrument and a channel".into(),
            ));
        }
        let index = self.inner.provider_index(provider)?;
        let record = match options.record {
            None => None,
            Some(retention) => {
                // Fails early if the store cannot record.
                blocking(&self.inner.store, |s| {
                    s.append_events(&[], crate::Timestamp(i64::MIN))
                })
                .await?;
                let (sender, receiver) = mpsc::channel(options.buffer.max(RECORD_BATCH));
                recorder(self.inner.clone(), retention, receiver);
                Some(sender)
            }
        };
        let connection = Connection::open(self.inner.clone(), index, instruments, channels).await?;
        let (sender, events) = mpsc::channel(options.buffer.max(2));
        tokio::spawn(forward(connection, provider.clone(), sender, record));
        Ok(Subscription { events })
    }

    pub async fn live_book(
        &self,
        provider: &ProviderId,
        instrument: &Instrument,
        depth: usize,
    ) -> Result<LiveBook> {
        let index = self.inner.provider_index(provider)?;
        let instruments = vec![instrument.clone()];
        let mut connection =
            Connection::open(self.inner.clone(), index, instruments, vec![Channel::Book]).await?;
        let book = Arc::new(Mutex::new(Book::default()));
        let (notify, changes) = watch::channel(());
        let shared = book.clone();
        let task = tokio::spawn(async move {
            while let Some(items) = connection.next().await {
                for item in items {
                    let Ok(feed) = item else {
                        lock(&shared).synced = false;
                        return;
                    };
                    lock(&shared).update(&feed);
                    let _ = notify.send(());
                }
            }
        });
        Ok(LiveBook {
            book,
            changes,
            depth,
            task,
        })
    }

    pub fn health(&self, provider: &ProviderId) -> Result<Health> {
        let index = self.inner.provider_index(provider)?;
        Ok(lock(&self.inner.providers[index].health).clone())
    }

    /// Recorded events in the order they were stored, in pages.
    pub fn recorded(&self, query: RecordedQuery) -> BoxStream<'static, Result<Vec<Event>>> {
        let store = self.inner.store.clone();
        async_stream::try_stream! {
            let mut after = 0;
            loop {
                let q = query.clone();
                let page = blocking(&store, move |s| s.read_events(&q, after, RECORD_PAGE)).await?;
                let Some((last, _)) = page.last() else { break };
                after = *last;
                yield page.into_iter().map(|(_, event)| event).collect();
            }
        }
        .boxed()
    }
}
