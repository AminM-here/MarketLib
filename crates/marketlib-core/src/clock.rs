use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;

use crate::Timestamp;

/// Source of the current time, replaceable for tests and backtests.
#[async_trait]
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
    async fn sleep_until(&self, time: Timestamp);
}

pub struct SystemClock;

#[async_trait]
impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Timestamp(0).saturating_add(since_epoch)
    }

    async fn sleep_until(&self, time: Timestamp) {
        let wait = u64::try_from(time.0.saturating_sub(self.now().0)).unwrap_or(0);
        tokio::time::sleep(std::time::Duration::from_nanos(wait)).await;
    }
}
