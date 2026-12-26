//! Synthetic rules, book and feed.

use std::{sync::atomic::Ordering, time::Duration};

use futures::{stream::BoxStream, StreamExt};
use marketlib_core::{
    Channel, EventData, Feed, Instrument, InstrumentInfo, Level, OrderBook, Price, Quantity, Result,
    Timestamp, Trade, SCALE,
};

use super::FakeAdapter;

/// Pause between synthetic messages.
const PACE: Duration = Duration::from_millis(5);

fn price(cents: i128) -> Price {
    Price(cents * 10i128.pow(SCALE - 2))
}

fn level(cents: i128, units: i128) -> Level {
    Level {
        price: price(cents),
        quantity: Quantity(units * 10i128.pow(SCALE)),
    }
}

pub(super) fn book(depth: usize) -> OrderBook {
    let depth = depth.min(10) as i128;
    OrderBook {
        time: Timestamp(0),
        bids: (0..depth).map(|i| level(9_999 - i, 1)).collect(),
        asks: (0..depth).map(|i| level(10_001 + i, 1)).collect(),
        sequence: Some(0),
    }
}

impl FakeAdapter {
    pub(super) fn rules(&self, instrument: &Instrument) -> Result<InstrumentInfo> {
        self.check(instrument)?;
        Ok(InstrumentInfo {
            instrument: instrument.clone(),
            price_step: price(1),
            quantity_step: Quantity(10i128.pow(SCALE - 3)),
            min_quantity: None,
            min_notional: Some(price(100)),
            trading: true,
        })
    }

    pub(super) fn feed(
        &self,
        instruments: &[Instrument],
        channels: &[Channel],
    ) -> Result<BoxStream<'static, Result<Feed>>> {
        for instrument in instruments {
            self.check(instrument)?;
        }
        let (instruments, channels) = (instruments.to_vec(), channels.to_vec());
        let limit = self.disconnect_after.swap(usize::MAX, Ordering::SeqCst);
        Ok(async_stream::stream! {
            if channels.contains(&Channel::Book) {
                for i in &instruments {
                    yield message(i, 0, EventData::BookSnapshot(book(10)));
                }
            }
            for n in 1u64.. {
                tokio::time::sleep(PACE).await;
                for i in &instruments {
                    for channel in &channels {
                        let data = match channel {
                            Channel::Trades => EventData::Trade(Trade {
                                time: Timestamp::from_secs(n as i64),
                                price: price(10_000),
                                quantity: level(0, 1).quantity,
                                id: n,
                            }),
                            Channel::Quotes => {
                                EventData::Quote { bid: level(9_999, 1), ask: level(10_001, 1) }
                            }
                            Channel::Book => EventData::BookUpdate {
                                bids: vec![level(9_999, 1 + i128::from(n % 3))],
                                asks: vec![],
                            },
                            _ => continue,
                        };
                        yield message(i, n, data);
                    }
                }
            }
        }
        .take(limit)
        .boxed())
    }
}

fn message(instrument: &Instrument, sequence: u64, data: EventData) -> Result<Feed> {
    Ok(Feed {
        instrument: instrument.clone(),
        exchange_time: Timestamp::from_secs(sequence as i64),
        sequence: Some(sequence),
        data,
    })
}
