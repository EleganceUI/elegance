//! Days of the calendar, without a time or a time zone: what a birthday or a due date is.

use std::cell::Cell;
use std::error::Error;
use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

/// A day of the Gregorian calendar, from the year 1 to 9999. It is written `2026-12-30`, and read from that.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    /// The days since 1970-01-01.
    days: i32,
}

/// A day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    /// All of them, from Monday.
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    /// Its name in English.
    pub fn name(self) -> &'static str {
        match self {
            Self::Monday => "Monday",
            Self::Tuesday => "Tuesday",
            Self::Wednesday => "Wednesday",
            Self::Thursday => "Thursday",
            Self::Friday => "Friday",
            Self::Saturday => "Saturday",
            Self::Sunday => "Sunday",
        }
    }

    /// The day of the week that is `days` after this one, or before it where that is negative.
    pub fn add_days(self, days: i32) -> Self {
        Self::ALL[(self as i32 + days.rem_euclid(7)) as usize % 7]
    }
}

const MONTHS: [&str; 12] = [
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

/// The days of 400 years, after which the calendar repeats itself.
const DAYS_OF_ERA: i32 = 146_097;

/// The days from 0000-03-01 to 1970-01-01. Counted from a March, the day that a leap year adds is the last of its year.
const DAYS_BEFORE_1970: i32 = 719_468;

impl Date {
    /// The first day there is: 0001-01-01.
    pub const MIN: Self = Self { days: -719_162 };
    /// The last day there is: 9999-12-31.
    pub const MAX: Self = Self { days: 2_932_896 };

    /// The day, with the month and the day counted from 1; none where there is no such day.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        let is_there = (1..=9999).contains(&year)
            && (1..=12).contains(&month)
            && (1..=days_of_month(year, month)).contains(&day);

        is_there.then(|| Self::of(year, month, day))
    }

    fn of(year: i32, month: u32, day: u32) -> Self {
        let (month, day) = (month as i32, day as i32);
        let year = if month <= 2 { year - 1 } else { year };
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

        Self {
            days: era * DAYS_OF_ERA + day_of_era - DAYS_BEFORE_1970,
        }
    }

    /// The day it is where the user is, by the clock and the time zone of the system.
    pub fn today() -> Self {
        TODAY
            .with(Cell::get)
            .or_else(|| SOURCE.get().and_then(|source| source()))
            .or_else(system::today)
            .unwrap_or_else(today_in_utc)
    }

    /// The year, the month and the day, the last two counted from 1.
    fn parts(self) -> (i32, u32, u32) {
        let days = self.days + DAYS_BEFORE_1970;
        let era = days.div_euclid(DAYS_OF_ERA);
        let day_of_era = days.rem_euclid(DAYS_OF_ERA);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_from_march = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
        let month = (month_from_march + 2) % 12 + 1;
        let year = year_of_era + era * 400 + i32::from(month <= 2);

        (year, month as u32, day as u32)
    }

    pub fn year(self) -> i32 {
        self.parts().0
    }

    /// The month, where January is 1.
    pub fn month(self) -> u32 {
        self.parts().1
    }

    /// The day of the month, from 1.
    pub fn day(self) -> u32 {
        self.parts().2
    }

    /// The name of its month in English.
    pub fn month_name(self) -> &'static str {
        MONTHS[self.month() as usize - 1]
    }

    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday.
        Weekday::Thursday.add_days(self.days)
    }

    /// The day that is `days` after this one, or before it where that is negative. It ends at [`Date::MIN`] and
    /// [`Date::MAX`].
    pub fn add_days(self, days: i32) -> Self {
        Self {
            days: self
                .days
                .saturating_add(days)
                .clamp(Self::MIN.days, Self::MAX.days),
        }
    }

    /// The same day `months` later, or earlier where that is negative. In a month that is shorter, it is the last day:
    /// a month after January 31 is February 28. It ends at [`Date::MIN`] and [`Date::MAX`].
    pub fn add_months(self, months: i32) -> Self {
        let (year, month, day) = self.parts();
        let month = (year * 12 + month as i32 - 1).saturating_add(months);
        let (year, month) = (month.div_euclid(12), month.rem_euclid(12) as u32 + 1);

        if year < 1 {
            Self::MIN
        } else if year > 9999 {
            Self::MAX
        } else {
            Self::of(year, month, day.min(days_of_month(year, month)))
        }
    }

    /// How many days it is after `other`, or before it where that is negative.
    pub fn days_since(self, other: Self) -> i32 {
        self.days - other.days
    }

    /// The first day of its month.
    pub fn start_of_month(self) -> Self {
        self.add_days(1 - self.day() as i32)
    }

    /// The first day of its week, where weeks begin on `first`.
    pub fn start_of_week(self, first: Weekday) -> Self {
        self.add_days(-(self.weekday() as i32 - first as i32).rem_euclid(7))
    }
}

fn days_of_month(year: i32, month: u32) -> u32 {
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);

    match month {
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => 31,
    }
}

impl fmt::Display for Date {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.parts();

        // As one text, which keeps to a width that it is given.
        formatter.pad(&format!("{year:04}-{month:02}-{day:02}"))
    }
}

impl fmt::Debug for Date {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

/// A text that is not a day as [`Date`] writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseDateError;

impl fmt::Display for ParseDateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("not a day such as 2026-12-30")
    }
}

impl Error for ParseDateError {}

impl FromStr for Date {
    type Err = ParseDateError;

    fn from_str(text: &str) -> Result<Self, ParseDateError> {
        let mut parts = text.split('-');
        let mut number = |digits: usize| {
            let part = parts.next().ok_or(ParseDateError)?;

            if part.len() != digits || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(ParseDateError);
            }

            part.parse::<u32>().map_err(|_| ParseDateError)
        };
        let (year, month, day) = (number(4)?, number(2)?, number(2)?);

        if parts.next().is_some() {
            return Err(ParseDateError);
        }

        Self::new(year as i32, month, day).ok_or(ParseDateError)
    }
}

/// Where today comes from when the host says so, which is the only way on the web.
static SOURCE: OnceLock<fn() -> Option<Date>> = OnceLock::new();

thread_local! {
    static TODAY: Cell<Option<Date>> = const { Cell::new(None) };
}

/// Says which day it is, for a host whose clock the program cannot read by itself: a browser. It is for the process,
/// once; false when a source was set before.
pub fn set_today_source(source: fn() -> Option<Date>) -> bool {
    SOURCE.set(source).is_ok()
}

/// Makes [`Date::today`] return `date` on this thread, or the day of the system again with `None`. For tests.
pub fn set_today_override(date: Option<Date>) {
    TODAY.with(|today| today.set(date));
}

/// Today in UTC, where nothing says which time zone the user is in.
#[cfg(not(target_arch = "wasm32"))]
fn today_in_utc() -> Date {
    let since_1970 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let start = Date { days: 0 };

    start.add_days(i32::try_from(since_1970.as_secs() / 86_400).unwrap_or(i32::MAX))
}

/// `SystemTime::now` panics there, and a library does not: it is the first day until the host says which it is.
#[cfg(target_arch = "wasm32")]
fn today_in_utc() -> Date {
    Date { days: 0 }
}

/// Today from the C library, which knows the time zone.
#[cfg(all(unix, target_pointer_width = "64"))]
mod system {
    use super::Date;

    /// `struct tm`: what is read, and room for the rest of it.
    #[repr(C)]
    #[derive(Default)]
    struct BrokenDown {
        second: i32,
        minute: i32,
        hour: i32,
        day: i32,
        month: i32,
        year: i32,
        rest: [u64; 8],
    }

    unsafe extern "C" {
        fn time(seconds: *mut i64) -> i64;
        fn localtime_r(seconds: *const i64, into: *mut BrokenDown) -> *mut BrokenDown;
    }

    pub(super) fn today() -> Option<Date> {
        let mut now = BrokenDown::default();

        // SAFETY: `time` takes no place to write to, and `localtime_r` fills the structure, which has the first fields
        // of `struct tm` and more room than the rest of it needs on any system.
        let is_read = unsafe {
            let seconds = time(std::ptr::null_mut());

            !localtime_r(&seconds, &mut now).is_null()
        };

        is_read
            .then(|| Date::new(now.year + 1900, now.month as u32 + 1, now.day as u32))
            .flatten()
    }
}

/// Today from `kernel32`, which every program on Windows is linked with.
#[cfg(windows)]
mod system {
    use super::Date;

    /// `SYSTEMTIME`.
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        time: [u16; 4],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }

    pub(super) fn today() -> Option<Date> {
        let mut now = SystemTime::default();

        // SAFETY: the structure is the system's `SYSTEMTIME`, which the call fills.
        unsafe { GetLocalTime(&mut now) };

        Date::new(now.year.into(), now.month.into(), now.day.into())
    }
}

#[cfg(not(any(windows, all(unix, target_pointer_width = "64"))))]
mod system {
    pub(super) fn today() -> Option<super::Date> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> Date {
        text.parse().unwrap()
    }

    #[test]
    fn every_day_is_the_one_after_the_day_before() {
        let (mut year, mut month, mut day) = (1, 1, 1);
        let mut date = Date::MIN;

        loop {
            assert_eq!(date.parts(), (year, month, day));
            assert_eq!(Date::new(year, month, day), Some(date));

            if date == Date::MAX {
                break;
            }

            date = date.add_days(1);
            day += 1;

            if day > days_of_month(year, month) {
                (month, day) = (month + 1, 1);
            }

            if month > 12 {
                (year, month) = (year + 1, 1);
            }
        }

        assert_eq!((year, month, day), (9999, 12, 31));
    }

    #[test]
    fn a_day_that_is_not_in_the_calendar_is_none() {
        assert!(Date::new(2024, 2, 29).is_some());

        for (year, month, day) in [
            (2023, 2, 29),
            (1900, 2, 29),
            (2026, 13, 1),
            (2026, 0, 1),
            (2026, 4, 31),
            (2026, 4, 0),
            (0, 1, 1),
            (10_000, 1, 1),
        ] {
            assert_eq!(Date::new(year, month, day), None, "{year}-{month}-{day}");
        }
    }

    #[test]
    fn a_day_knows_its_weekday_and_the_start_of_its_week() {
        let day = date("2026-12-30");

        assert_eq!(day.weekday(), Weekday::Wednesday);
        assert_eq!(date("1970-01-01").weekday(), Weekday::Thursday);
        assert_eq!(date("1969-12-28").weekday(), Weekday::Sunday);
        assert_eq!(day.start_of_week(Weekday::Monday), date("2026-12-28"));
        assert_eq!(day.start_of_week(Weekday::Sunday), date("2026-12-27"));
        assert_eq!(day.start_of_week(Weekday::Wednesday), day);
        assert_eq!(day.start_of_month(), date("2026-12-01"));
    }

    #[test]
    fn months_later_is_the_same_day_or_the_last_of_the_month() {
        let day = date("2026-01-31");

        assert_eq!(day.add_months(1), date("2026-02-28"));
        assert_eq!(day.add_months(25), date("2028-02-29"));
        assert_eq!(day.add_months(-2), date("2025-11-30"));
        assert_eq!(day.add_months(12), date("2027-01-31"));
        assert_eq!(day.add_months(i32::MAX), Date::MAX);
        assert_eq!(day.add_months(i32::MIN), Date::MIN);
        assert_eq!(day.add_days(i32::MAX), Date::MAX);
        assert_eq!(day.add_days(i32::MIN), Date::MIN);
        assert_eq!(date("2026-03-01").days_since(day), 29);
    }

    #[test]
    fn a_day_is_read_as_it_is_written() {
        assert_eq!(date("0987-06-05").to_string(), "0987-06-05");
        assert_eq!(format!("{:>12}", date("2026-12-30")), "  2026-12-30");

        for text in [
            "",
            "2026-12",
            "2026-12-30-1",
            "26-12-30",
            "2026-2-3",
            "2026-02-30",
            "+026-01-01",
            "2026-12-30 ",
        ] {
            assert_eq!(text.parse::<Date>(), Err(ParseDateError), "{text:?}");
        }
    }

    #[test]
    fn today_is_what_the_system_says_unless_a_test_does() {
        // The two are at most a day apart, whatever the time zone is.
        assert!(Date::today().days_since(today_in_utc()).abs() <= 1);

        set_today_override(Some(date("2026-12-30")));
        assert_eq!(Date::today(), date("2026-12-30"));
        set_today_override(None);
        assert_ne!(Date::today(), date("0001-01-01"));
    }
}
