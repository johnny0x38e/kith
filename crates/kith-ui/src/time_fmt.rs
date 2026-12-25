//! Local timezone capture and shared timestamp formatting for desktop and web clients.
#![cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]

use time::{OffsetDateTime, UtcOffset};

#[cfg(not(target_family = "wasm"))]
static LOCAL_OFFSET: std::sync::OnceLock<UtcOffset> = std::sync::OnceLock::new();

#[cfg(any(feature = "gpui", feature = "web"))]
static TABULAR_NUMERALS: std::sync::LazyLock<gpui_kit::FontFeatures> =
    std::sync::LazyLock::new(|| gpui_kit::FontFeatures(std::sync::Arc::new(vec![("tnum".to_owned(), 1)])));

/// Inter's default figures are proportional. Tabular numerals keep ticking elapsed seconds and
/// aligned timestamp columns at a steady width.
#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn tabular_numerals() -> gpui_kit::FontFeatures {
    TABULAR_NUMERALS.clone()
}

/// Capture the system local UTC offset before the process spawns worker threads.
///
/// On Unix, `UtcOffset::current_local_offset()` fails once multiple threads are running and falls
/// back to UTC. Call this at the start of `main()` in the desktop binary.
#[cfg(feature = "gpui")]
pub fn capture_local_offset() -> UtcOffset {
    #[cfg(not(target_family = "wasm"))]
    {
        *LOCAL_OFFSET.get_or_init(|| UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC))
    }
    #[cfg(target_family = "wasm")]
    {
        local_offset()
    }
}

/// Return the local UTC offset for the current device or browser.
pub(crate) fn local_offset() -> UtcOffset {
    #[cfg(not(target_family = "wasm"))]
    {
        LOCAL_OFFSET.get().copied().unwrap_or_else(|| UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC))
    }
    #[cfg(all(target_family = "wasm", feature = "web"))]
    {
        // JavaScript returns minutes west of UTC (UTC+8 is -480), so negate for `UtcOffset`.
        let west_minutes = js_sys::Date::new_0().get_timezone_offset();
        let east_seconds = -(west_minutes.round() as i32).saturating_mul(60);
        UtcOffset::from_whole_seconds(east_seconds).unwrap_or(UtcOffset::UTC)
    }
    #[cfg(all(target_family = "wasm", not(feature = "web")))]
    {
        UtcOffset::UTC
    }
}

/// Return the current wall-clock time as Unix milliseconds.
pub(crate) fn now_ms() -> i64 {
    #[cfg(not(target_family = "wasm"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
    }
    #[cfg(all(target_family = "wasm", feature = "web"))]
    {
        js_sys::Date::now() as i64
    }
    #[cfg(all(target_family = "wasm", not(feature = "web")))]
    {
        0
    }
}

/// Convert a positive Unix millisecond timestamp into a local [`OffsetDateTime`].
pub(crate) fn to_local(ms: i64, offset: UtcOffset) -> Option<OffsetDateTime> {
    if ms <= 0 {
        return None;
    }
    to_local_any(ms, offset)
}

/// Convert any valid Unix millisecond timestamp (including epoch `0`) into a local [`OffsetDateTime`].
pub(crate) fn to_local_any(ms: i64, offset: UtcOffset) -> Option<OffsetDateTime> {
    let nanos = i128::from(ms) * 1_000_000;
    OffsetDateTime::from_unix_timestamp_nanos(nanos).ok().map(|utc| utc.to_offset(offset))
}

/// Return `(year, month, day)` in the given offset for a positive timestamp.
pub(crate) fn local_day_key(ms: i64, offset: UtcOffset) -> Option<(i32, u8, u8)> {
    let dt = to_local(ms, offset)?;
    Some((dt.year(), u8::from(dt.month()), dt.day()))
}

/// Calendar buckets used when grouping sidebar sessions by time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TimeBucket {
    Today,
    Yesterday,
    Last7Days,
    Last30Days,
    Older,
}

impl TimeBucket {
    pub(crate) const ALL: [Self; 5] = [Self::Today, Self::Yesterday, Self::Last7Days, Self::Last30Days, Self::Older];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Yesterday => "yesterday",
            Self::Last7Days => "last_7_days",
            Self::Last30Days => "last_30_days",
            Self::Older => "older",
        }
    }

    #[cfg(any(feature = "gpui", feature = "web"))]
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Today => "time-today",
            Self::Yesterday => "time-yesterday",
            Self::Last7Days => "time-last-7-days",
            Self::Last30Days => "time-last-30-days",
            Self::Older => "time-older",
        }
    }
}

/// Classify `ms` into a calendar bucket relative to `now_ms` in `offset`.
pub(crate) fn time_bucket_at(ms: i64, now_ms: i64, offset: UtcOffset) -> TimeBucket {
    let (Some(item), Some(today)) = (to_local(ms, offset), to_local_any(now_ms, offset)) else {
        return TimeBucket::Older;
    };
    let delta = today.date().to_julian_day() - item.date().to_julian_day();
    match delta {
        ..=0 => TimeBucket::Today,
        1 => TimeBucket::Yesterday,
        2..=6 => TimeBucket::Last7Days,
        7..=29 => TimeBucket::Last30Days,
        _ => TimeBucket::Older,
    }
}

/// Format a compact relative age for sidebar rows and the command palette.
pub(crate) fn format_relative_short_at(ms: i64, now_ms: i64, offset: UtcOffset, just_now_label: &str) -> String {
    if ms <= 0 {
        return String::new();
    }
    let diff_secs = (now_ms - ms).max(0) / 1000;
    if diff_secs < 60 {
        return just_now_label.to_owned();
    }
    if diff_secs < 3600 {
        return format!("{}m", diff_secs / 60);
    }
    if diff_secs < 86_400 {
        return format!("{}h", diff_secs / 3600);
    }
    if diff_secs < 7 * 86_400 {
        return format!("{}d", diff_secs / 86_400);
    }
    let Some(item) = to_local(ms, offset) else {
        return String::new();
    };
    let same_year = to_local_any(now_ms, offset).is_some_and(|now| now.year() == item.year());
    if same_year {
        format!("{:02}-{:02}", u8::from(item.month()), item.day())
    } else {
        format!("{:04}-{:02}-{:02}", item.year(), u8::from(item.month()), item.day())
    }
}

/// Format a positive timestamp as `HH:MM` in `offset`.
pub(crate) fn format_clock_hm_at(ms: i64, offset: UtcOffset) -> String {
    let Some(dt) = to_local(ms, offset) else {
        return String::new();
    };
    format!("{:02}:{:02}", dt.hour(), dt.minute())
}

/// Format any valid timestamp as `YYYY-MM-DD HH:MM` in `offset`.
pub(crate) fn format_datetime_hm_at(ms: i64, offset: UtcOffset) -> String {
    let Some(dt) = to_local_any(ms, offset) else {
        return String::new();
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", dt.year(), u8::from(dt.month()), dt.day(), dt.hour(), dt.minute())
}

/// Format a positive timestamp as `YYYY-MM-DD HH:MM:SS` in `offset`.
pub(crate) fn format_datetime_hms_at(ms: i64, offset: UtcOffset) -> String {
    let Some(dt) = to_local(ms, offset) else {
        return String::new();
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        dt.year(),
        u8::from(dt.month()),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    )
}

fn short_month_en(month: time::Month) -> &'static str {
    match month {
        time::Month::January => "Jan",
        time::Month::February => "Feb",
        time::Month::March => "Mar",
        time::Month::April => "Apr",
        time::Month::May => "May",
        time::Month::June => "Jun",
        time::Month::July => "Jul",
        time::Month::August => "Aug",
        time::Month::September => "Sep",
        time::Month::October => "Oct",
        time::Month::November => "Nov",
        time::Month::December => "Dec",
    }
}

/// Format a natural-day divider label relative to `now_ms` in `offset`.
pub(crate) fn format_day_label_at(
    ms: i64,
    now_ms: i64,
    offset: UtcOffset,
    is_zh: bool,
    today_label: &str,
    yesterday_label: &str,
) -> String {
    let (Some(item), Some(today)) = (to_local(ms, offset), to_local_any(now_ms, offset)) else {
        return String::new();
    };
    let delta = today.date().to_julian_day() - item.date().to_julian_day();
    if delta == 0 {
        return today_label.to_owned();
    }
    if delta == 1 {
        return yesterday_label.to_owned();
    }
    if item.year() == today.year() {
        if is_zh {
            format!("{}月{}日", u8::from(item.month()), item.day())
        } else {
            format!("{} {}", short_month_en(item.month()), item.day())
        }
    } else if is_zh {
        format!("{}年{}月{}日", item.year(), u8::from(item.month()), item.day())
    } else {
        format!("{} {}, {}", short_month_en(item.month()), item.day(), item.year())
    }
}

/// Format a timestamp for archived-session listings.
pub(crate) fn format_archive_time_at(ms: i64, offset: UtcOffset, is_zh: bool) -> String {
    let Some(local) = to_local_any(ms, offset) else {
        return String::new();
    };
    if is_zh {
        format!(
            "{}年{}月{}日，{:02}:{:02}",
            local.year(),
            u8::from(local.month()),
            local.day(),
            local.hour(),
            local.minute()
        )
    } else {
        format_datetime_hm_at(ms, offset)
    }
}

#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn format_relative_short(ms: i64) -> String {
    let now = now_ms();
    let offset = local_offset();
    let just_now = super::i18n::t("time-just-now");
    format_relative_short_at(ms, now, offset, &just_now)
}

#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn format_clock_hm(ms: i64) -> String {
    format_clock_hm_at(ms, local_offset())
}

#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn format_datetime_hm(ms: i64) -> String {
    format_datetime_hm_at(ms, local_offset())
}

#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn format_datetime_hms(ms: i64) -> String {
    format_datetime_hms_at(ms, local_offset())
}

#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn format_day_label(ms: i64) -> String {
    let now = now_ms();
    let offset = local_offset();
    let is_zh = super::i18n::ui_locale().starts_with("zh");
    let today = super::i18n::t("time-today");
    let yesterday = super::i18n::t("time-yesterday");
    format_day_label_at(ms, now, offset, is_zh, &today, &yesterday)
}

#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn format_history_time(ms: i64) -> String {
    let offset = local_offset();
    let hm = format_clock_hm_at(ms, offset);
    if hm.is_empty() {
        return String::new();
    }
    let day = format_day_label(ms);
    format!("{day} {hm}")
}

#[cfg(any(feature = "gpui", feature = "web"))]
pub(crate) fn format_archive_time(ms: i64) -> String {
    let is_zh = super::i18n::ui_locale().starts_with("zh");
    format_archive_time_at(ms, local_offset(), is_zh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::{Date, Month, Time};

    fn ts_ms(year: i32, month: Month, day: u8, hour: u8, min: u8, sec: u8, offset: UtcOffset) -> i64 {
        let dt = OffsetDateTime::new_in_offset(
            Date::from_calendar_date(year, month, day).unwrap(),
            Time::from_hms(hour, min, sec).unwrap(),
            offset,
        );
        (dt.unix_timestamp_nanos() / 1_000_000) as i64
    }

    #[test]
    fn relative_short_formats_all_ranges() {
        let offset = UtcOffset::from_hms(8, 0, 0).unwrap();
        let now = ts_ms(2026, Month::December, 25, 19, 30, 0, offset);

        assert_eq!(format_relative_short_at(0, now, offset, "刚刚"), "");
        assert_eq!(format_relative_short_at(now - 10_000, now, offset, "刚刚"), "刚刚");
        assert_eq!(format_relative_short_at(now - 5 * 60_000, now, offset, "now"), "5m");
        assert_eq!(format_relative_short_at(now - 3 * 3_600_000, now, offset, "now"), "3h");
        assert_eq!(format_relative_short_at(now - 2 * 86_400_000, now, offset, "now"), "2d");
        let same_year = ts_ms(2026, Month::December, 10, 10, 0, 0, offset);
        assert_eq!(format_relative_short_at(same_year, now, offset, "now"), "12-10");
        let prev_year = ts_ms(2025, Month::December, 20, 10, 0, 0, offset);
        assert_eq!(format_relative_short_at(prev_year, now, offset, "now"), "2025-12-20");
    }

    #[test]
    fn clock_and_datetime_helpers_respect_offset() {
        let offset = UtcOffset::from_hms(8, 0, 0).unwrap();
        let ms = ts_ms(2026, Month::December, 25, 19, 24, 8, offset);

        assert_eq!(format_clock_hm_at(ms, offset), "19:24");
        assert_eq!(format_datetime_hm_at(ms, offset), "2026-12-25 19:24");
        assert_eq!(format_datetime_hms_at(ms, offset), "2026-12-25 19:24:08");
        assert_eq!(format_clock_hm_at(0, offset), "");
        assert_eq!(format_datetime_hms_at(0, offset), "");
        assert_eq!(format_datetime_hm_at(0, UtcOffset::UTC), "1970-01-01 00:00");
    }

    #[test]
    fn day_labels_and_buckets_use_local_calendar_day() {
        let offset = UtcOffset::from_hms(8, 0, 0).unwrap();
        let now = ts_ms(2026, Month::December, 25, 0, 10, 0, offset);
        let late_yesterday = ts_ms(2026, Month::December, 24, 23, 50, 0, offset);
        let five_days_ago = ts_ms(2026, Month::December, 20, 12, 0, 0, offset);
        let twenty_days_ago = ts_ms(2026, Month::December, 5, 12, 0, 0, offset);
        let prev_year = ts_ms(2025, Month::December, 20, 12, 0, 0, offset);

        assert_eq!(time_bucket_at(now - 60_000, now, offset), TimeBucket::Today);
        assert_eq!(time_bucket_at(late_yesterday, now, offset), TimeBucket::Yesterday);
        assert_eq!(time_bucket_at(five_days_ago, now, offset), TimeBucket::Last7Days);
        assert_eq!(time_bucket_at(twenty_days_ago, now, offset), TimeBucket::Last30Days);
        assert_eq!(time_bucket_at(prev_year, now, offset), TimeBucket::Older);

        assert_eq!(format_day_label_at(now, now, offset, true, "今天", "昨天"), "今天");
        assert_eq!(format_day_label_at(late_yesterday, now, offset, true, "今天", "昨天"), "昨天");
        assert_eq!(format_day_label_at(five_days_ago, now, offset, true, "今天", "昨天"), "12月20日");
        assert_eq!(format_day_label_at(five_days_ago, now, offset, false, "Today", "Yesterday"), "Dec 20");
        assert_eq!(format_day_label_at(prev_year, now, offset, true, "今天", "昨天"), "2025年12月20日");
        assert_eq!(format_day_label_at(prev_year, now, offset, false, "Today", "Yesterday"), "Dec 20, 2025");
    }

    #[test]
    fn archive_time_formats_zh_and_en() {
        let offset = UtcOffset::from_hms(8, 0, 0).unwrap();
        let ms = ts_ms(2026, Month::December, 25, 19, 24, 0, offset);
        assert_eq!(format_archive_time_at(ms, offset, true), "2026年12月25日，19:24");
        assert_eq!(format_archive_time_at(ms, offset, false), "2026-12-25 19:24");
    }
}
