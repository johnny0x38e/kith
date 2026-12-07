//! Retry policy for model requests (two layers, one budget).
//!
//! Layer 1: `Provider::stream` itself failed (connect, timeout, HTTP 429/5xx).
//! Layer 2: the stream broke after some events (mid-stream disconnect, overloaded).
//!
//! Both share a single attempt counter. A step is never replayed once a tool call of that step has
//! started executing — that rule is enforced by the agent loop, which only calls into this module
//! around the model request / stream.

use super::ProviderError;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Maximum attempts (initial try + retries) per model request.
pub const MAX_ATTEMPTS: u32 = 5;
/// Exponential backoff start.
pub const INITIAL_BACKOFF: Duration = Duration::from_secs(1);
/// Cap on a single backoff (not counting `Retry-After`).
pub const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// Longest `Retry-After` we will honour; longer values fail instead of waiting.
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(5 * 60);
/// ± fraction applied to exponential backoff (not to `Retry-After`).
pub const JITTER_RATIO: f64 = 0.2;

#[derive(Debug, Clone)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    pub max_retry_after: Duration,
    /// 0 disables jitter (tests). Production default is [`JITTER_RATIO`].
    pub jitter_ratio: f64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: MAX_ATTEMPTS,
            initial_backoff: INITIAL_BACKOFF,
            max_backoff: MAX_BACKOFF,
            max_retry_after: MAX_RETRY_AFTER,
            jitter_ratio: JITTER_RATIO,
        }
    }
}

impl RetryPolicy {
    /// Tests: same numbers, no jitter, so sleeps are exact under `tokio::time::pause`.
    pub fn deterministic() -> Self {
        Self { jitter_ratio: 0.0, ..Self::default() }
    }

    /// Exponential delay after `failures` consecutive failures (1 → 1s, 2 → 2s, 3 → 4s, …), capped.
    pub fn exponential_backoff(&self, failures: u32) -> Duration {
        let shift = failures.saturating_sub(1).min(16);
        let base = self.initial_backoff.as_millis();
        let ms = base.saturating_mul(1u128 << shift).min(self.max_backoff.as_millis());
        Duration::from_millis(ms as u64)
    }

    fn with_jitter(&self, delay: Duration) -> Duration {
        if self.jitter_ratio <= 0.0 || delay.is_zero() {
            return delay;
        }
        let unit = jitter_unit();
        let factor = (1.0 - self.jitter_ratio) + (2.0 * self.jitter_ratio * unit);
        Duration::from_secs_f64((delay.as_secs_f64() * factor).max(0.0))
    }

    /// Delay before the next attempt. `Retry-After` wins when present, but values above
    /// [`Self::max_retry_after`] are rejected so the caller can fail instead of waiting.
    pub fn delay_after(&self, failures: u32, retry_after: Option<Duration>) -> Result<Duration, RetryAfterTooLong> {
        if let Some(ra) = retry_after {
            if ra > self.max_retry_after {
                return Err(RetryAfterTooLong(ra));
            }
            return Ok(ra);
        }
        Ok(self.with_jitter(self.exponential_backoff(failures)))
    }
}

/// `Retry-After` asked for a wait longer than the configured cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryAfterTooLong(pub Duration);

fn jitter_unit() -> f64 {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).subsec_nanos();
    (nanos % 10_000) as f64 / 10_000.0
}

impl ProviderError {
    /// Network/connect/timeout, 429, 5xx, provider overloaded. Not 4xx auth/validation or overflow.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::RateLimited(_) | Self::Transport(_) => true,
            Self::ContextOverflow | Self::Auth(_) | Self::Other(_) => false,
        }
    }

    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited(secs) => secs.map(Duration::from_secs),
            _ => None,
        }
    }
}

/// Parse a `Retry-After` header: delay-seconds or HTTP-date (IMF-fixdate, GMT/UTC).
pub fn parse_retry_after(raw: &str, now: SystemTime) -> Option<Duration> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let when = parse_imf_fixdate(raw)?;
    Some(when.duration_since(now).unwrap_or(Duration::ZERO))
}

fn parse_imf_fixdate(s: &str) -> Option<SystemTime> {
    // "Wed, 21 Oct 2015 07:28:00 GMT"
    let rest = s.split_once(", ")?.1;
    let mut parts = rest.split_whitespace();
    let day: u32 = parts.next()?.parse().ok()?;
    let month = month_num(parts.next()?)?;
    let year: i32 = parts.next()?.parse().ok()?;
    let hms = parts.next()?;
    let tz = parts.next()?;
    if !tz.eq_ignore_ascii_case("GMT") && !tz.eq_ignore_ascii_case("UTC") {
        return None;
    }
    let mut t = hms.split(':');
    let hour: u32 = t.next()?.parse().ok()?;
    let min: u32 = t.next()?.parse().ok()?;
    let sec: u32 = t.next()?.parse().ok()?;
    if t.next().is_some() {
        return None;
    }
    let unix = unix_timestamp(year, month, day, hour, min, sec)?;
    if unix < 0 {
        return None;
    }
    Some(UNIX_EPOCH + Duration::from_secs(unix as u64))
}

fn month_num(m: &str) -> Option<u32> {
    Some(match m {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    })
}

fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn unix_timestamp(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    if hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let mut days: i64 = 0;
    if year >= 1970 {
        for y in 1970..year {
            days += if is_leap(y) { 366 } else { 365 };
        }
    } else {
        for y in year..1970 {
            days -= if is_leap(y) { 366 } else { 365 };
        }
    }
    for m in 1..month {
        days += i64::from(days_in_month(year, m));
    }
    days += i64::from(day) - 1;
    Some(days * 86_400 + i64::from(hour) * 3_600 + i64::from(min) * 60 + i64::from(sec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponential_sequence_and_cap() {
        let p = RetryPolicy::deterministic();
        assert_eq!(p.exponential_backoff(1), Duration::from_secs(1));
        assert_eq!(p.exponential_backoff(2), Duration::from_secs(2));
        assert_eq!(p.exponential_backoff(3), Duration::from_secs(4));
        assert_eq!(p.exponential_backoff(4), Duration::from_secs(8));
        assert_eq!(p.exponential_backoff(5), Duration::from_secs(16));
        assert_eq!(p.exponential_backoff(6), Duration::from_secs(30));
        assert_eq!(p.exponential_backoff(20), Duration::from_secs(30));
    }

    #[test]
    fn retry_after_seconds_wins_until_cap() {
        let p = RetryPolicy::deterministic();
        assert_eq!(p.delay_after(1, Some(Duration::from_secs(12))).unwrap(), Duration::from_secs(12));
        assert!(p.delay_after(1, Some(Duration::from_secs(301))).is_err());
        assert_eq!(p.delay_after(1, Some(Duration::from_secs(300))).unwrap(), Duration::from_secs(300));
        assert_eq!(p.delay_after(3, None).unwrap(), Duration::from_secs(4));
    }

    #[test]
    fn parse_retry_after_seconds_and_http_date() {
        let now = UNIX_EPOCH + Duration::from_secs(1_445_412_480); // 2015-10-21 07:28:00 GMT
        assert_eq!(parse_retry_after("7", now), Some(Duration::from_secs(7)));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:28:10 GMT", now), Some(Duration::from_secs(10)));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:27:00 GMT", now), Some(Duration::ZERO));
        assert!(parse_retry_after("not-a-date", now).is_none());
    }

    #[test]
    fn retryable_errors() {
        assert!(ProviderError::RateLimited(Some(2)).is_retryable());
        assert!(ProviderError::RateLimited(None).is_retryable());
        assert!(ProviderError::Transport("connection reset".into()).is_retryable());
        assert!(ProviderError::Transport("HTTP 500: boom".into()).is_retryable());
        assert!(ProviderError::Transport("HTTP 529: overloaded".into()).is_retryable());
        assert!(!ProviderError::Auth("HTTP 401".into()).is_retryable());
        assert!(!ProviderError::Other("HTTP 400: bad request".into()).is_retryable());
        assert!(!ProviderError::ContextOverflow.is_retryable());
    }
}
