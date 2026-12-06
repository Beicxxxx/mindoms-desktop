//! Menu bar clock text (MB-25).

use crate::settings::{ClockStyle, HourCycle};

/// A local date and time, read by the caller from the system clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    /// 1–12.
    pub month: u8,
    pub day: u8,
    /// 0 = Sunday … 6 = Saturday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Clock language. Only the two first-class locales.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockLocale {
    ZhCn,
    EnUs,
}

const EN_WD: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const EN_WD_LONG: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const EN_MON: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const EN_MON_LONG: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const ZH_WD: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
const ZH_WD_LONG: [&str; 7] = [
    "星期日",
    "星期一",
    "星期二",
    "星期三",
    "星期四",
    "星期五",
    "星期六",
];

/// Options for [`format`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockOptions {
    pub style: ClockStyle,
    pub hours: HourCycle,
    pub seconds: bool,
    /// Result of the Windows regional setting, used when `hours` is `Auto`.
    pub system_uses_24h: bool,
}

fn time_part(t: &LocalTime, loc: ClockLocale, use24: bool, seconds: bool) -> String {
    let sec = if seconds {
        format!(":{:02}", t.second)
    } else {
        String::new()
    };
    if use24 {
        return format!("{:02}:{:02}{sec}", t.hour, t.minute);
    }
    let h12 = match t.hour % 12 {
        0 => 12,
        h => h,
    };
    let pm = t.hour >= 12;
    match loc {
        ClockLocale::EnUs => format!(
            "{h12}:{:02}{sec} {}",
            t.minute,
            if pm { "PM" } else { "AM" }
        ),
        ClockLocale::ZhCn => format!(
            "{}{h12}:{:02}{sec}",
            if pm { "下午" } else { "上午" },
            t.minute
        ),
    }
}

/// Text shown in the menu bar, e.g. `12月5日 周六 17:45` or `Sat Dec 5 17:45`.
pub fn format(t: &LocalTime, loc: ClockLocale, o: &ClockOptions) -> String {
    let use24 = match o.hours {
        HourCycle::Auto => o.system_uses_24h,
        HourCycle::H24 => true,
        HourCycle::H12 => false,
    };
    let time = time_part(t, loc, use24, o.seconds);
    if o.style == ClockStyle::TimeOnly {
        return time;
    }
    let wd = (t.weekday % 7) as usize;
    let mon = (t.month.clamp(1, 12) - 1) as usize;
    match loc {
        ClockLocale::ZhCn => format!("{}月{}日 {} {time}", t.month, t.day, ZH_WD[wd]),
        ClockLocale::EnUs => format!("{} {} {} {time}", EN_WD[wd], EN_MON[mon], t.day),
    }
}

/// Long date for the clock's right-click menu.
pub fn long_date(t: &LocalTime, loc: ClockLocale) -> String {
    let wd = (t.weekday % 7) as usize;
    let mon = (t.month.clamp(1, 12) - 1) as usize;
    match loc {
        ClockLocale::ZhCn => format!("{}年{}月{}日 {}", t.year, t.month, t.day, ZH_WD_LONG[wd]),
        ClockLocale::EnUs => format!(
            "{}, {} {}, {}",
            EN_WD_LONG[wd], EN_MON_LONG[mon], t.day, t.year
        ),
    }
}

/// Whether a Windows short-time pattern (`LOCALE_SSHORTTIME`, e.g. `HH:mm` or `h:mm tt`) uses
/// a 24-hour clock.
pub fn pattern_is_24h(pattern: &str) -> bool {
    pattern.contains('H')
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: LocalTime = LocalTime {
        year: 2026,
        month: 12,
        day: 5,
        weekday: 6,
        hour: 17,
        minute: 45,
        second: 9,
    };

    fn opts(hours: HourCycle) -> ClockOptions {
        ClockOptions {
            style: ClockStyle::Full,
            hours,
            seconds: false,
            system_uses_24h: true,
        }
    }

    // MB-25 examples from the spec.
    #[test]
    fn default_formats() {
        assert_eq!(
            format(&T, ClockLocale::ZhCn, &opts(HourCycle::Auto)),
            "12月5日 周六 17:45"
        );
        assert_eq!(
            format(&T, ClockLocale::EnUs, &opts(HourCycle::Auto)),
            "Sat Dec 5 17:45"
        );
    }

    #[test]
    fn twelve_hour_and_seconds() {
        let mut o = opts(HourCycle::H12);
        assert_eq!(format(&T, ClockLocale::EnUs, &o), "Sat Dec 5 5:45 PM");
        assert_eq!(format(&T, ClockLocale::ZhCn, &o), "12月5日 周六 下午5:45");
        o.seconds = true;
        o.style = ClockStyle::TimeOnly;
        assert_eq!(format(&T, ClockLocale::EnUs, &o), "5:45:09 PM");
        let midnight = LocalTime { hour: 0, ..T };
        assert_eq!(
            format(&midnight, ClockLocale::EnUs, &opts(HourCycle::H12)),
            "Sat Dec 5 12:45 AM"
        );
    }

    #[test]
    fn auto_follows_system() {
        let mut o = opts(HourCycle::Auto);
        o.system_uses_24h = false;
        assert_eq!(format(&T, ClockLocale::EnUs, &o), "Sat Dec 5 5:45 PM");
        assert!(pattern_is_24h("HH:mm"));
        assert!(!pattern_is_24h("h:mm tt"));
    }

    #[test]
    fn long_dates() {
        assert_eq!(long_date(&T, ClockLocale::ZhCn), "2026年12月5日 星期六");
        assert_eq!(
            long_date(&T, ClockLocale::EnUs),
            "Saturday, December 5, 2026"
        );
    }
}
