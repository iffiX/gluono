//! The dates S3 writes and reads, in UTC: SigV4's `20130524T000000Z`, the
//! HTTP date of `Last-Modified`, and the ISO 8601 date of a list.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::constants::{S3_MONTH_NAMES, TIME_DAY_SECONDS};

/// Returns SigV4's stamps of a moment: the date `20130524` and the time
/// `20130524T000000Z`.
pub(crate) fn amz_stamps(time: SystemTime) -> (String, String) {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let (year, month, day) = civil_from_days(seconds / TIME_DAY_SECONDS);
    let of_day = seconds % TIME_DAY_SECONDS;
    let date = format!("{year:04}{month:02}{day:02}");
    let stamp = format!(
        "{date}T{:02}{:02}{:02}Z",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60
    );
    (date, stamp)
}

/// Returns the moment of an HTTP date, `Fri, 24 May 2013 00:00:00 GMT`.
pub(super) fn parse_http_date(text: &str) -> Option<SystemTime> {
    let mut parts = text.split_whitespace();
    let _weekday = parts.next()?;
    let day: u64 = parts.next()?.parse().ok()?;
    let month = parts.next()?;
    let month = S3_MONTH_NAMES.iter().position(|name| *name == month)? as u64 + 1;
    let year: u64 = parts.next()?.parse().ok()?;
    let seconds = parse_clock(parts.next()?)?;
    (parts.next()? == "GMT" && parts.next().is_none())
        .then_some(())
        .and_then(|()| moment(year, month, day, seconds))
}

/// Returns the moment of an ISO 8601 date, `2013-05-24T00:00:00.000Z`.
pub(super) fn parse_iso_date(text: &str) -> Option<SystemTime> {
    let (date, clock) = text.strip_suffix('Z')?.split_once('T')?;
    let mut parts = date.split('-');
    let year: u64 = parts.next()?.parse().ok()?;
    let month: u64 = parts.next()?.parse().ok()?;
    let day: u64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let seconds = parse_clock(clock)?;
    let mut time = moment(year, month, day, seconds)?;
    if !fraction.is_empty() {
        let digits = fraction.get(..fraction.len().min(9))?;
        let nanos: u64 = format!("{digits:0<9}").parse().ok()?;
        time += Duration::from_nanos(nanos);
    }
    Some(time)
}

/// Returns the seconds into the day of `hh:mm:ss`.
fn parse_clock(text: &str) -> Option<u64> {
    let mut parts = text.split(':');
    let hours: u64 = parts.next()?.parse().ok()?;
    let minutes: u64 = parts.next()?.parse().ok()?;
    let seconds: u64 = parts.next()?.parse().ok()?;
    (parts.next().is_none() && hours < 24 && minutes < 60 && seconds < 61)
        .then_some(hours * 3600 + minutes * 60 + seconds)
}

/// Returns the moment of a date in 1970 or later and the seconds into its
/// day.
fn moment(year: u64, month: u64, day: u64, seconds: u64) -> Option<SystemTime> {
    if year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    UNIX_EPOCH.checked_add(Duration::from_secs(days * TIME_DAY_SECONDS + seconds))
}

/// Returns the days since 1970-01-01 of a date of 1970 or later. Howard
/// Hinnant's algorithm.
fn days_from_civil(year: u64, month: u64, day: u64) -> u64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year / 400;
    let year_of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    (era * 146_097 + day_of_era).saturating_sub(719_468)
}

/// Returns the date of a count of days since 1970-01-01. Howard Hinnant's
/// algorithm.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let days = days + 719_468;
    let era = days / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn the_stamps_of_aws_examples() {
        assert_eq!(
            amz_stamps(at(1_369_353_600)),
            ("20130524".to_owned(), "20130524T000000Z".to_owned())
        );
        assert_eq!(amz_stamps(at(1_798_011_932)).1, "20261223T074532Z");
        assert_eq!(amz_stamps(at(951_825_600)).1, "20000229T120000Z");
    }

    #[test]
    fn an_http_date_parses() {
        assert_eq!(
            parse_http_date("Fri, 24 May 2013 00:00:00 GMT"),
            Some(at(1_369_353_600))
        );
        assert_eq!(
            parse_http_date("Wed, 23 Dec 2026 07:45:32 GMT"),
            Some(at(1_798_011_932))
        );
        assert_eq!(parse_http_date("Fri, 24 Mai 2013 00:00:00 GMT"), None);
        assert_eq!(parse_http_date("Fri, 24 May 2013 00:00:00"), None);
    }

    #[test]
    fn an_iso_date_parses_with_and_without_its_fraction() {
        assert_eq!(
            parse_iso_date("2026-12-23T07:45:32.000Z"),
            Some(at(1_798_011_932))
        );
        assert_eq!(
            parse_iso_date("2026-12-23T07:45:32Z"),
            Some(at(1_798_011_932))
        );
        assert_eq!(
            parse_iso_date("2026-12-23T07:45:32.25Z"),
            Some(at(1_798_011_932) + Duration::from_millis(250))
        );
        assert_eq!(parse_iso_date("2026-12-23 07:45:32Z"), None);
        assert_eq!(parse_iso_date("2026-13-23T07:45:32Z"), None);
    }

    #[test]
    fn days_round_trip_over_four_centuries() {
        for days in (0..146_097 * 2).step_by(97) {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), days);
        }
    }
}
