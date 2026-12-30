//! Local civil clock and calendar formatting. No date/time setting operations.
use crate::panel_layout::DateFormat;
use jiff::{Zoned, civil::Date};

/// Format the current local time and optional date according to taskbar settings.
pub(crate) fn format_clock(use_24h: bool, date_format: DateFormat) -> String {
    let now = Zoned::now();
    format_time_and_date(now.hour(), now.minute(), now.date(), use_24h, date_format)
}

/// Pure formatter for testing 12/24-hour clock and date layouts deterministically.
pub(crate) fn format_time_and_date(
    hour: i8,
    minute: i8,
    date: Date,
    use_24h: bool,
    date_format: DateFormat,
) -> String {
    let time = if use_24h {
        format!("{hour:02}:{minute:02}")
    } else {
        let (h12, suffix) = match hour {
            0 => (12, "AM"),
            1..=11 => (hour, "AM"),
            12 => (12, "PM"),
            _ => (hour - 12, "PM"),
        };
        format!("{h12}:{minute:02} {suffix}")
    };
    match date_format {
        DateFormat::None => time,
        DateFormat::Short => format!(
            "{} {} {:02} · {time}",
            weekday_short(date),
            month_short(date),
            date.day()
        ),
        DateFormat::Iso => format!(
            "{:04}-{:02}-{:02} · {time}",
            date.year(),
            date.month(),
            date.day()
        ),
    }
}

pub(crate) fn weekday_short(date: Date) -> &'static str {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    DAYS[date.weekday().to_monday_zero_offset() as usize]
}

pub(crate) fn weekday_long(date: Date) -> &'static str {
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    DAYS[date.weekday().to_monday_zero_offset() as usize]
}

pub(crate) fn month_short(date: Date) -> &'static str {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    MONTHS[date.month() as usize - 1]
}

pub(crate) fn month_grid(date: Date) -> [Option<i8>; 42] {
    let first = date.first_of_month();
    let start = first.weekday().to_monday_zero_offset() as usize;
    let mut result = [None; 42];
    for day in 1..=first.days_in_month() {
        result[start + day as usize - 1] = Some(day);
    }
    result
}

pub(crate) fn move_month(date: Date, delta: i32) -> Date {
    let months = i32::from(date.year()) * 12 + i32::from(date.month()) - 1;
    let new = months.saturating_add(delta);
    i16::try_from(new.div_euclid(12))
        .ok()
        .and_then(|y| Date::new(y, (new.rem_euclid(12) + 1) as i8, 1).ok())
        .unwrap_or(date)
}

pub(crate) fn move_days(date: Date, delta: i64) -> Date {
    date.checked_add(jiff::Span::new().days(delta))
        .unwrap_or(date)
}

pub(crate) fn month_title(date: Date) -> String {
    let labels = [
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
    format!("{} {}", labels[date.month() as usize - 1], date.year())
}

/// Human-readable full date summary for the calendar popover's selected date.
pub(crate) fn selected_summary(selected: Date, today: Date) -> String {
    let full = format!(
        "{}, {} {}, {}",
        weekday_long(selected),
        month_short(selected),
        selected.day(),
        selected.year()
    );
    let diff = selected
        .until(today)
        .ok()
        .map(|s| -s.get_days())
        .unwrap_or(0);
    let rel = match diff {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        n if n > 1 => format!("In {n} days"),
        n => format!("{} days ago", -n),
    };
    format!("{full} · {rel}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_rollover_and_leap_day() {
        let dec = Date::new(2026, 12, 26).unwrap();
        assert_eq!(move_month(dec, 1), Date::new(2027, 1, 1).unwrap());
        assert_eq!(move_month(dec, -1), Date::new(2026, 11, 1).unwrap());
        let feb = Date::new(2024, 2, 1).unwrap();
        let g = month_grid(feb);
        assert_eq!(g[3], Some(1));
        assert_eq!(g.iter().flatten().count(), 29);
        assert_eq!(
            month_grid(Date::new(2025, 2, 1).unwrap())
                .iter()
                .flatten()
                .count(),
            28
        );
    }

    #[test]
    fn formats_12h_24h_and_dates() {
        let d = Date::new(2026, 12, 29).unwrap();
        assert_eq!(
            format_time_and_date(0, 5, d, true, DateFormat::None),
            "00:05"
        );
        assert_eq!(
            format_time_and_date(0, 5, d, false, DateFormat::None),
            "12:05 AM"
        );
        assert_eq!(
            format_time_and_date(15, 42, d, false, DateFormat::Short),
            "Tue Dec 29 · 3:42 PM"
        );
        assert_eq!(
            format_time_and_date(15, 42, d, true, DateFormat::Iso),
            "2026-12-29 · 15:42"
        );
    }

    #[test]
    fn selected_date_summary_handles_relative_days() {
        let today = Date::new(2026, 12, 29).unwrap();
        assert!(selected_summary(today, today).ends_with("Today"));
        assert!(selected_summary(move_days(today, 1), today).ends_with("Tomorrow"));
        assert!(selected_summary(move_days(today, -1), today).ends_with("Yesterday"));
        assert!(selected_summary(move_days(today, 5), today).ends_with("In 5 days"));
    }
}
