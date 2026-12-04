use std::fmt;
use std::time::Duration;

use chrono::{DateTime, Datelike, LocalResult, NaiveDateTime, TimeDelta, TimeZone, Timelike};

use crate::Cron;

/// When a task runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Schedule {
    /// Every this long, the first turn one period after the bot connects.
    Every(Duration),
    /// At the minutes a cron expression names, in the machine's time zone.
    Cron(Cron),
}

impl fmt::Display for Schedule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Every(period) => {
                let seconds = period.as_secs();
                match seconds {
                    s if s % 86_400 == 0 => write!(f, "every {}d", s / 86_400),
                    s if s % 3_600 == 0 => write!(f, "every {}h", s / 3_600),
                    s if s % 60 == 0 => write!(f, "every {}m", s / 60),
                    s => write!(f, "every {s}s"),
                }
            }
            Self::Cron(cron) => write!(f, "cron {}", cron.expression()),
        }
    }
}

/// The first minute after `after` that `cron` names, or `None` when none comes round within
/// four years.
///
/// A minute skipped by a daylight-saving jump is skipped; a repeated one runs once.
pub fn next_run<Tz: TimeZone>(cron: &Cron, after: &DateTime<Tz>) -> Option<DateTime<Tz>> {
    let zone = after.timezone();
    let start = after.naive_local();
    let mut at: NaiveDateTime = start.with_second(0)?.with_nanosecond(0)? + TimeDelta::minutes(1);
    let limit = at + TimeDelta::days(4 * 366);

    while at < limit {
        if !cron.matches_day(at.day(), at.month(), at.weekday().num_days_from_sunday()) {
            at = at.date().succ_opt()?.and_hms_opt(0, 0, 0)?;
            continue;
        }
        if !cron.matches_hour(at.minute(), at.hour()) {
            at += TimeDelta::minutes(1);
            continue;
        }
        match zone.from_local_datetime(&at) {
            LocalResult::Single(moment) | LocalResult::Ambiguous(moment, _) => return Some(moment),
            LocalResult::None => at += TimeDelta::minutes(1),
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};

    use super::*;

    #[test]
    fn the_next_matching_minute_is_strictly_later() {
        let cron = Cron::parse("30 9 * * *").unwrap();
        let at = Utc.with_ymd_and_hms(2026, 12, 4, 9, 30, 0).unwrap();
        assert_eq!(next_run(&cron, &at), Some(Utc.with_ymd_and_hms(2026, 12, 5, 9, 30, 0).unwrap()));

        let at = Utc.with_ymd_and_hms(2026, 12, 4, 9, 29, 59).unwrap();
        assert_eq!(next_run(&cron, &at), Some(Utc.with_ymd_and_hms(2026, 12, 4, 9, 30, 0).unwrap()));
    }

    #[test]
    fn a_leap_day_is_found() {
        let cron = Cron::parse("0 0 29 2 *").unwrap();
        let at = Utc.with_ymd_and_hms(2026, 12, 4, 0, 0, 0).unwrap();
        assert_eq!(next_run(&cron, &at), Some(Utc.with_ymd_and_hms(2028, 2, 29, 0, 0, 0).unwrap()));
    }

    #[test]
    fn schedules_read_naturally() {
        assert_eq!(Schedule::Every(Duration::from_secs(10)).to_string(), "every 10s");
        assert_eq!(Schedule::Every(Duration::from_secs(300)).to_string(), "every 5m");
        assert_eq!(Schedule::Every(Duration::from_secs(7_200)).to_string(), "every 2h");
        assert_eq!(Schedule::Cron(Cron::parse("@daily").unwrap()).to_string(), "cron @daily");
    }
}
