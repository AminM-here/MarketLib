use std::time::Duration;

use crate::{Error, Result};

const NANOS: i64 = 1_000_000_000;

/// Nanoseconds since the Unix epoch, UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Timestamp(pub i64);

impl Timestamp {
    pub fn from_secs(secs: i64) -> Self {
        Self(secs.saturating_mul(NANOS))
    }

    pub fn saturating_add(self, d: Duration) -> Self {
        Self(self.0.saturating_add(nanos(d)))
    }

    pub fn saturating_sub(self, d: Duration) -> Self {
        Self(self.0.saturating_sub(nanos(d)))
    }

    /// Rounds down to a multiple of `resolution`, counted from the epoch.
    pub fn align_down(self, resolution: Resolution) -> Self {
        Self(self.0.saturating_sub(self.0.rem_euclid(resolution.nanos())))
    }

    pub fn align_up(self, resolution: Resolution) -> Self {
        let down = self.align_down(resolution);
        if down == self {
            self
        } else {
            Self(down.0.saturating_add(resolution.nanos()))
        }
    }
}

fn nanos(d: Duration) -> i64 {
    i64::try_from(d.as_nanos()).unwrap_or(i64::MAX)
}

/// Bar length in whole seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Resolution(u32);

impl Resolution {
    pub const SECOND: Self = Self(1);
    pub const MINUTE: Self = Self(60);
    pub const HOUR: Self = Self(3_600);
    pub const DAY: Self = Self(86_400);

    pub fn from_secs(secs: u32) -> Result<Self> {
        match secs {
            0 => Err(Error::Invalid("resolution must be positive".into())),
            s => Ok(Self(s)),
        }
    }

    pub fn secs(self) -> u32 {
        self.0
    }

    pub fn nanos(self) -> i64 {
        i64::from(self.0) * NANOS
    }

    pub fn duration(self) -> Duration {
        Duration::from_secs(self.0.into())
    }

    /// Whether bars of this length can be built from bars of length `finer`.
    pub fn is_built_from(self, finer: Self) -> bool {
        finer < self && self.0.is_multiple_of(finer.0)
    }
}

/// Half-open range: includes `start`, excludes `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    pub start: Timestamp,
    pub end: Timestamp,
}

impl TimeRange {
    pub fn new(start: Timestamp, end: Timestamp) -> Result<Self> {
        if start > end {
            return Err(Error::Invalid("range starts after it ends".into()));
        }
        Ok(Self { start, end })
    }

    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    pub fn contains(&self, t: Timestamp) -> bool {
        self.start <= t && t < self.end
    }

    /// The parts of this range not in `covered`, which must be sorted by start.
    pub fn subtract(&self, covered: &[TimeRange]) -> Vec<TimeRange> {
        let mut gaps = Vec::new();
        let mut cursor = self.start;
        for c in covered {
            if c.end <= cursor || c.start >= self.end {
                continue;
            }
            if c.start > cursor {
                gaps.push(TimeRange {
                    start: cursor,
                    end: c.start,
                });
            }
            cursor = c.end;
        }
        if cursor < self.end {
            gaps.push(TimeRange {
                start: cursor,
                end: self.end,
            });
        }
        gaps
    }

    /// Consecutive pieces no longer than `span`.
    pub fn split(self, span: Duration) -> impl Iterator<Item = TimeRange> {
        let mut start = self.start;
        std::iter::from_fn(move || {
            if start >= self.end {
                return None;
            }
            let end = start.saturating_add(span).min(self.end);
            let piece = TimeRange { start, end };
            start = end;
            Some(piece)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(a: i64, b: i64) -> TimeRange {
        TimeRange {
            start: Timestamp(a),
            end: Timestamp(b),
        }
    }

    #[test]
    fn subtract_finds_gaps() {
        assert_eq!(r(0, 10).subtract(&[r(2, 4), r(6, 20)]), vec![r(0, 2), r(4, 6)]);
        assert!(r(2, 4).subtract(&[r(0, 10)]).is_empty());
    }

    #[test]
    fn alignment_works_before_the_epoch() {
        let t = Timestamp::from_secs(-30);
        assert_eq!(t.align_down(Resolution::MINUTE), Timestamp::from_secs(-60));
        assert_eq!(t.align_up(Resolution::MINUTE), Timestamp::from_secs(0));
    }
}
