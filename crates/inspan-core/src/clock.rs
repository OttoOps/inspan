use std::sync::{Mutex, OnceLock};

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
}

pub struct FakeClock(Mutex<Timestamp>);

impl FakeClock {
    pub fn at(iso: &str) -> FakeClock {
        FakeClock(Mutex::new(parse_ts(iso).expect("valid timestamp")))
    }

    pub fn set(&self, iso: &str) {
        *self.0.lock().unwrap() = parse_ts(iso).expect("valid timestamp");
    }

    pub fn advance_minutes(&self, minutes: i64) {
        let mut t = self.0.lock().unwrap();
        *t = plus_minutes(*t, minutes as f64);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        *self.0.lock().unwrap()
    }
}

pub fn iso(t: Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn parse_ts(s: &str) -> Option<Timestamp> {
    s.parse::<Timestamp>().ok()
}

pub fn plus_minutes(t: Timestamp, minutes: f64) -> Timestamp {
    t.checked_add(SignedDuration::from_secs_f64(minutes * 60.0)).unwrap_or(t)
}

pub fn minutes_since(clock: &dyn Clock, s: Option<&str>) -> Option<f64> {
    let t = parse_ts(s?)?;
    Some(clock.now().duration_since(t).as_secs_f64() / 60.0)
}

static PINNED_ZONE: OnceLock<TimeZone> = OnceLock::new();

pub fn pin_local_zone(tz: TimeZone) {
    let _ = PINNED_ZONE.set(tz);
}

pub fn local_zone() -> &'static TimeZone {
    static TZ: OnceLock<TimeZone> = OnceLock::new();
    PINNED_ZONE.get().unwrap_or_else(|| {
        TZ.get_or_init(|| {
            let (tz, warnings) = resolve_zone(std::env::var("INSPAN_TZ").ok().as_deref(), TimeZone::try_system);
            for warning in warnings {
                if tracing::dispatcher::has_been_set() {
                    tracing::warn!("{warning}");
                } else {
                    eprintln!("warning: {warning}");
                }
            }
            tz
        })
    })
}

fn resolve_zone(name: Option<&str>, system: impl FnOnce() -> Result<TimeZone, jiff::Error>) -> (TimeZone, Vec<String>) {
    let mut warnings = Vec::new();
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        match TimeZone::get(name) {
            Ok(tz) => return (tz, warnings),
            Err(e) => warnings
                .push(format!("INSPAN_TZ {name:?} is not a known time zone ({e}), so times use the system zone")),
        }
    }
    match system() {
        Ok(tz) => (tz, warnings),
        Err(e) => {
            warnings.push(format!("the system time zone could not be read ({e}), so times use UTC"));
            (TimeZone::UTC, warnings)
        }
    }
}

pub fn local_clock(s: &str) -> String {
    match parse_ts(s) {
        Some(t) => t.to_zoned_datetime(local_zone().clone()).strftime("%H:%M %Z").to_string(),
        None => "-".into(),
    }
}

pub fn local_datetime(t: Timestamp) -> String {
    t.to_zoned_datetime(local_zone().clone()).strftime("%Y-%m-%d %H:%M %Z").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn denver() -> Result<TimeZone, jiff::Error> {
        TimeZone::get("America/Denver")
    }

    fn unreadable() -> Result<TimeZone, jiff::Error> {
        Err(jiff::Error::from_args(format_args!("no zone here")))
    }

    #[test]
    fn an_unset_zone_uses_the_system_zone() {
        for name in [None, Some("")] {
            let (tz, warnings) = resolve_zone(name, denver);
            assert_eq!(tz.iana_name(), Some("America/Denver"));
            assert!(warnings.is_empty(), "{warnings:?}");
        }
    }

    #[test]
    fn inspan_tz_overrides_the_system_zone() {
        let (tz, warnings) = resolve_zone(Some("Europe/Berlin"), denver);
        assert_eq!(tz.iana_name(), Some("Europe/Berlin"));
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn an_unknown_inspan_tz_warns_and_uses_the_system_zone() {
        let (tz, warnings) = resolve_zone(Some("Mars/Olympus"), denver);
        assert_eq!(tz.iana_name(), Some("America/Denver"));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with(r#"INSPAN_TZ "Mars/Olympus" is not a known time zone"#), "{warnings:?}");
    }

    #[test]
    fn an_unreadable_system_zone_falls_back_to_utc() {
        let (tz, warnings) = resolve_zone(Some("Mars/Olympus"), unreadable);
        assert_eq!(tz, TimeZone::UTC);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[1].starts_with("the system time zone could not be read"), "{warnings:?}");
    }
}
