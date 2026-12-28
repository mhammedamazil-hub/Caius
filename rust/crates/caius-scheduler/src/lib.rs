//! Cron schedules for routines. Pure time logic; running them is the daemon's job.
#![forbid(unsafe_code)]

use croner::Cron;
use jiff::ZonedDateTime;
use std::str::FromStr;

#[derive(Debug, thiserror::Error)]
#[error("`{0}` is not a valid schedule: {1}. Example: `0 9 * * 1` is Mondays at 09:00.")]
pub struct BadSchedule(String, String);

/// Starts later than this count as missed (the computer was asleep or off).
const LATE_MS: i64 = 120_000;

pub fn check(spec: &str) -> Result<Cron, BadSchedule> {
    Cron::from_str(spec).map_err(|e| BadSchedule(spec.into(), e.to_string()))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Due {
    No,
    Run,
    /// Missed while away and configured to be skipped.
    Skip,
}

/// Is a routine due? Any number of missed starts collapses into one run (RT-04).
pub fn due(spec: &str, last: ZonedDateTime, now: &ZonedDateTime, run_missed: bool) -> Result<Due, BadSchedule> {
    let cron = check(spec)?;
    let mut latest = None;
    for t in cron.iter_after(last).take(10_000) {
        if t > *now {
            break;
        }
        latest = Some(t);
    }
    Ok(match latest {
        None => Due::No,
        Some(t) if run_missed || now.timestamp().as_millisecond() - t.timestamp().as_millisecond() <= LATE_MS => {
            Due::Run
        }
        Some(_) => Due::Skip,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> ZonedDateTime {
        format!("{s}[UTC]").parse().unwrap()
    }

    #[test]
    fn due_missed_and_skipped() {
        let last = t("2026-01-01T08:00:00Z");
        assert_eq!(due("0 9 * * *", last.clone(), &t("2026-01-01T08:59:00Z"), true).unwrap(), Due::No);
        assert_eq!(due("0 9 * * *", last.clone(), &t("2026-01-01T09:00:20Z"), false).unwrap(), Due::Run);
        assert_eq!(due("0 9 * * *", last.clone(), &t("2026-01-04T12:00:00Z"), true).unwrap(), Due::Run);
        assert_eq!(due("0 9 * * *", last.clone(), &t("2026-01-04T12:00:00Z"), false).unwrap(), Due::Skip);
        assert!(check("whenever").is_err());
    }
}
