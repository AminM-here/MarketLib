//! Pure operations on coverage ranges and records.

use marketlib_core::{Error, Records, Result, TimeRange};

/// Adds `new` to a sorted, non-overlapping list, joining touching ranges.
pub fn add(ranges: &mut Vec<TimeRange>, mut new: TimeRange) {
    if new.is_empty() {
        return;
    }
    ranges.retain(|r| {
        let touches = r.start <= new.end && new.start <= r.end;
        if touches {
            new = TimeRange {
                start: new.start.min(r.start),
                end: new.end.max(r.end),
            };
        }
        !touches
    });
    let at = ranges.partition_point(|r| r.start < new.start);
    ranges.insert(at, new);
}

pub fn remove(ranges: &mut Vec<TimeRange>, cut: TimeRange) {
    if cut.is_empty() {
        return;
    }
    *ranges = ranges.iter().flat_map(|r| r.subtract(&[cut])).collect();
}

/// Replaces the records of `existing` inside `range` with those of `new`.
pub fn replace(existing: &mut Records, range: TimeRange, new: &Records) -> Result<()> {
    match (existing, new) {
        (Records::Bars(old), Records::Bars(new)) => {
            old.retain(|b| !range.contains(b.time));
            old.extend(new.iter().filter(|b| range.contains(b.time)));
            old.sort_by_key(|b| b.time);
        }
        (Records::Trades(old), Records::Trades(new)) => {
            old.retain(|t| !range.contains(t.time));
            old.extend(new.iter().filter(|t| range.contains(t.time)));
            old.sort_by_key(|t| (t.time, t.id));
        }
        _ => return Err(Error::Storage("record type does not match the dataset".into())),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use marketlib_core::Timestamp;

    fn r(a: i64, b: i64) -> TimeRange {
        TimeRange {
            start: Timestamp(a),
            end: Timestamp(b),
        }
    }

    #[test]
    fn coverage_joins_and_splits() {
        let mut c = Vec::new();
        add(&mut c, r(0, 2));
        add(&mut c, r(5, 7));
        add(&mut c, r(2, 5));
        assert_eq!(c, vec![r(0, 7)]);
        remove(&mut c, r(3, 4));
        assert_eq!(c, vec![r(0, 3), r(4, 7)]);
    }
}
