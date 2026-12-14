//! Times as the page wrote them (`src/lib/mail.js`: `when`, `fullDate`,
//! `clock`), in the person's locale from the same CLDR data the page's
//! `Intl` used (ICU 2, as ewe Settings does): a list row's "now", "5 min",
//! "10:16 AM", "Yesterday", "Fri", "Nov 17" (+ the year when it isn't this
//! one), and an open message's "Thursday, November 27, 2026 · 02:20 PM".
//!
//! The demo (shots, tests) reads a pinned clock in Tbilisi and en-US, as the
//! reference shots did; everything else reads the machine's zone and
//! `LC_ALL`/`LC_TIME`/`LANG`.

use icu_calendar::Date;
use icu_datetime::fieldsets::{E, MD, T, YMD, YMDE};
use icu_datetime::input::{DateTime, Time};
use icu_datetime::options::Alignment;
use icu_datetime::{DateTimeFormatter, DateTimeFormatterPreferences};
use icu_locale_core::Locale;

/// One formatter's answer, "" when the region has none. A date or time never
/// carries CLDR's narrow no-break space (the browsers' compatibility fix).
macro_rules! fmt {
    ($loc:expr, $set:expr, $d:expr) => {{
        let prefs: DateTimeFormatterPreferences = ($loc).into();
        match (DateTimeFormatter::try_new(prefs, $set), input($d)) {
            (Ok(f), Some(dt)) => f.format(&dt).to_string().replace('\u{202f}', " "),
            _ => String::new(),
        }
    }};
}

/// Where and how the window tells time.
#[derive(Debug, Clone, PartialEq)]
pub struct Clock {
    /// `Some(ms)`: the demo's pinned now.
    pub pinned: Option<i64>,
    /// A fixed offset (the demo's Tbilisi) instead of the system zone.
    pub offset_hours: Option<i8>,
    /// The BCP 47 tag dates are written in.
    pub tag: String,
}

impl Clock {
    /// The machine's clock, zone and language.
    pub fn system() -> Clock {
        Clock {
            pinned: None,
            offset_hours: None,
            tag: default_tag(),
        }
    }

    /// The demo's: 2026-12-13 10:30, Tbilisi, en-US.
    pub fn demo() -> Clock {
        Clock {
            pinned: Some(crate::demo::NOW),
            offset_hours: Some(crate::demo::OFFSET_HOURS),
            tag: "en-US".into(),
        }
    }

    pub fn now(&self) -> i64 {
        self.pinned
            .unwrap_or_else(|| jiff::Timestamp::now().as_millisecond())
    }

    fn zoned(&self, ms: i64) -> Option<jiff::ZonedDateTime> {
        let ts = jiff::Timestamp::from_millisecond(ms).ok()?;
        let tz = match self.offset_hours {
            Some(h) => jiff::tz::TimeZone::fixed(jiff::tz::offset(h)),
            None => jiff::tz::TimeZone::system(),
        };
        Some(ts.to_zoned_datetime(tz))
    }

    /// A list row's "when": now · 5 min · 10:16 AM · Yesterday · Fri · Nov 17
    /// · Nov 17, 2025.
    pub fn when(&self, ts: i64) -> String {
        if ts == 0 {
            return String::new();
        }
        let now = self.now();
        let mins = (now - ts).div_euclid(60_000);
        if mins < 1 && mins > -5 {
            return "now".into();
        }
        if (1..60).contains(&mins) {
            return format!("{mins} min");
        }
        let (Some(d), Some(n)) = (self.zoned(ts), self.zoned(now)) else {
            return String::new();
        };
        let Some(loc) = parse(&self.tag) else {
            return String::new();
        };
        if d.date() == n.date() {
            return clock_text(&loc, &d);
        }
        let days = d.date().until(n.date()).map(|s| s.get_days()).unwrap_or(0);
        if days == 1 {
            return "Yesterday".into();
        }
        if days > 1 && days < 7 {
            return fmt!(&loc, E::medium(), &d);
        }
        if d.year() != n.year() {
            fmt!(&loc, YMD::medium(), &d)
        } else {
            fmt!(&loc, MD::medium(), &d)
        }
    }

    /// Over an open message: "Thursday, November 27, 2026 · 02:20 PM".
    pub fn full_date(&self, ts: i64) -> String {
        let (Some(d), Some(loc)) = (self.zoned(ts), parse(&self.tag)) else {
            return String::new();
        };
        format!(
            "{} · {}",
            fmt!(&loc, YMDE::long(), &d),
            clock_text(&loc, &d)
        )
    }
}

/// The page's default locale (`navigator.language`): the session's language.
pub fn default_tag() -> String {
    ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
        .map(|v| bcp47(&v))
        .filter(|t| parse(t).is_some())
        .unwrap_or_else(|| "en-US".into())
}

/// A glibc locale name as Intl takes it: "en_GB.UTF-8" → "en-GB",
/// "sr_RS.UTF-8@latin" → "sr-Latn-RS".
pub fn bcp47(code: &str) -> String {
    let (base, modifier) = match code.split_once('@') {
        Some((b, m)) => (b, Some(m)),
        None => (code, None),
    };
    let base = base.split('.').next().unwrap_or("");
    let mut parts = base.split('_');
    let lang = parts.next().unwrap_or("");
    let region = parts.next().unwrap_or("");
    let script = match modifier {
        Some("latin") => "Latn",
        Some("cyrillic") => "Cyrl",
        _ => "",
    };
    [lang, script, region]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("-")
}

fn parse(tag: &str) -> Option<Locale> {
    if tag.is_empty() {
        return None;
    }
    tag.parse::<Locale>().ok()
}

fn input(d: &jiff::ZonedDateTime) -> Option<DateTime<icu_calendar::Iso>> {
    Some(DateTime {
        date: Date::try_new_iso(i32::from(d.year()), d.month() as u8, d.day() as u8).ok()?,
        time: Time::try_new(d.hour() as u8, d.minute() as u8, d.second() as u8, 0).ok()?,
    })
}

/// `{ hour: "2-digit", minute: "2-digit" }`: "10:16 AM", "09:05".
fn clock_text(loc: &Locale, d: &jiff::ZonedDateTime) -> String {
    fmt!(loc, T::hm().with_alignment(Alignment::Column), d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;
    const DAY: i64 = 24 * 60 * MIN;

    #[test]
    fn when_relative_then_the_day_then_the_date() {
        let c = Clock::demo();
        let now = crate::demo::NOW; // Sunday 13 December 2026, 10:30
        assert_eq!(c.when(now - 10_000), "now");
        assert_eq!(c.when(now - 5 * MIN), "5 min");
        assert_eq!(c.when(now - 3 * 60 * MIN), "07:30 AM");
        assert_eq!(c.when(now - DAY), "Yesterday");
        assert_eq!(c.when(now - 3 * DAY), "Thu");
        assert_eq!(c.when(now - 10 * DAY), "Dec 3");
        assert_eq!(c.when(now - 400 * DAY), "Nov 8, 2025");
        assert_eq!(c.when(0), "");
        let gb = Clock {
            tag: "en-GB".into(),
            ..Clock::demo()
        };
        assert_eq!(gb.when(now - 3 * 60 * MIN), "07:30");
        assert_eq!(gb.when(now - 10 * DAY), "3 Dec");
    }

    #[test]
    fn a_full_date_over_an_open_message() {
        let c = Clock::demo();
        assert_eq!(
            c.full_date(crate::demo::NOW - 14 * MIN),
            "Sunday, December 13, 2026 · 10:16 AM"
        );
    }

    #[test]
    fn glibc_names_become_tags() {
        assert_eq!(bcp47("en_GB.UTF-8"), "en-GB");
        assert_eq!(bcp47("ka_GE.UTF-8"), "ka-GE");
        assert_eq!(bcp47("sr_RS.UTF-8@latin"), "sr-Latn-RS");
    }
}
