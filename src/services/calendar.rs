//! Local civil clock and calendar. No date/time setting operations.
use jiff::{Zoned, civil::Date};

pub(crate) fn clock() -> String {
    let now = Zoned::now();
    format!("{:02}:{:02}", now.hour(), now.minute())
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
