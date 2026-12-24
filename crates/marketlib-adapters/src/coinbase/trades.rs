//! Coinbase cannot filter trades by time. It only pages from a trade id
//! towards older ones, so the end of a range is found by binary search.

use std::{collections::BTreeMap, time::Duration};

use marketlib_core::{Result, TimeRange, Timestamp, Trade};

use super::{parse, Coinbase};

const PAGE: u64 = 1_000;
/// Slack in case ids and times are not in exactly the same order.
const MARGIN: Duration = Duration::from_secs(5);

/// Trade id to time.
pub type Anchors = BTreeMap<u64, Timestamp>;

impl Coinbase {
    /// Trades with ids below `after`, newest first.
    async fn page(&self, product: &str, subject: &str, after: Option<u64>) -> Result<Vec<Trade>> {
        let mut query = vec![("limit", PAGE.to_string())];
        query.extend(after.map(|id| ("after", id.to_string())));
        let body = self
            .http
            .get(&format!("/products/{product}/trades"), &query, subject)
            .await?;
        let mut page = parse::trades(&body)?;
        page.sort_by_key(|t| std::cmp::Reverse(t.id));
        let mut anchors = self.anchors.lock().unwrap_or_else(|e| e.into_inner());
        let known = anchors.entry(product.to_string()).or_default();
        known.extend(
            [page.first(), page.last()]
                .into_iter()
                .flatten()
                .map(|t| (t.id, t.time)),
        );
        Ok(page)
    }

    /// A page holding the newest trades before `target`, or older ones.
    async fn seek(&self, product: &str, subject: &str, target: Timestamp) -> Result<Vec<Trade>> {
        let latest = self.page(product, subject, None).await?;
        let Some(oldest) = latest.last() else {
            return Ok(latest);
        };
        if oldest.time < target {
            return Ok(latest);
        }
        // Every id up to `low` is before the target; `high` is not.
        let (mut low, mut high) = (0, oldest.id);
        {
            let anchors = self.anchors.lock().unwrap_or_else(|e| e.into_inner());
            for (&id, &time) in anchors.get(product).into_iter().flatten() {
                if time < target {
                    low = low.max(id);
                } else {
                    high = high.min(id);
                }
            }
        }
        while high.saturating_sub(low) > PAGE {
            let middle = low + (high - low) / 2;
            let page = self.page(product, subject, Some(middle)).await?;
            match (page.first(), page.last()) {
                (Some(newest), _) if newest.time < target => low = middle - 1,
                (_, Some(oldest)) if oldest.time >= target => high = oldest.id,
                (Some(_), _) => return Ok(page),
                _ => low = middle - 1,
            }
        }
        self.page(product, subject, Some(high)).await
    }

    pub(super) async fn trades_in(
        &self,
        product: &str,
        subject: &str,
        range: TimeRange,
    ) -> Result<Vec<Trade>> {
        let mut page = self
            .seek(product, subject, range.end.saturating_add(MARGIN))
            .await?;
        let stop = range.start.saturating_sub(MARGIN);
        let mut found = Vec::new();
        while let Some(oldest) = page.last().copied() {
            found.extend(page.iter().filter(|t| range.contains(t.time)).copied());
            if oldest.time < stop || oldest.id <= 1 {
                break;
            }
            page = self.page(product, subject, Some(oldest.id)).await?;
        }
        found.sort_by_key(|t| (t.time, t.id));
        Ok(found)
    }
}
