//! この PC の時刻を、分の単位で扱う。曜日と日付の計算もここで行う。

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub const DAY: i64 = 24 * 60;

/// この PC の時刻での、1970-01-01 00:00 からの分
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Minute(pub i64);

impl Minute {
    pub fn now() -> Self {
        let mut t = SYSTEMTIME::default();
        // SAFETY: t は書き込める有効な領域
        unsafe { GetLocalTime(&mut t) };
        Self::new(
            (t.wYear.into(), t.wMonth.into(), t.wDay.into()),
            i64::from(t.wHour) * 60 + i64::from(t.wMinute),
        )
    }

    /// 年月日と、その日の 0 時からの分
    pub fn new((year, month, day): (i64, i64, i64), minute: i64) -> Self {
        // 3 月を年の始めとみなすと、うるう日が年の終わりに来て、月の長さが式で求まる
        let year = if month <= 2 { year - 1 } else { year };
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        let days = year * 365 + year.div_euclid(4) - year.div_euclid(100)
            + year.div_euclid(400)
            + day_of_year
            // 0000-03-01 から 1970-01-01 までの日数
            - 719_468;
        Self(days * DAY + minute)
    }

    /// その日の 0 時
    pub fn midnight(self) -> Self {
        Self(self.0.div_euclid(DAY) * DAY)
    }

    /// 曜日（日曜が 0）
    pub fn weekday(self) -> usize {
        // 1970-01-01 は木曜
        (self.0.div_euclid(DAY) + 4).rem_euclid(7) as usize
    }

    fn date(self) -> (i64, i64, i64) {
        let days = self.0.div_euclid(DAY) + 719_468;
        let era = days.div_euclid(146_097);
        let of_era = days.rem_euclid(146_097);
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        (year + era * 400 + i64::from(month <= 2), month, day)
    }

    /// `2026-01-02（金）09:00` の形
    pub fn label(self) -> String {
        let (year, month, day) = self.date();
        let minute = self.0.rem_euclid(DAY);
        format!(
            "{year:04}-{month:02}-{day:02}（{}）{}",
            WEEKDAYS[self.weekday()],
            time_label(minute)
        )
    }
}

pub const WEEKDAYS: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];

/// その日の 0 時からの分を、`09:00` の形にする
pub fn time_label(minute: i64) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// `9:00` の形を、その日の 0 時からの分にする。全角で打たれたものも読む
pub fn parse_time(text: &str) -> Result<i64, String> {
    let half: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='：' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            _ => c,
        })
        .collect();
    let number = |text: &str, limit: i64| {
        let digits = (1..=2).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        let value = digits.then(|| text.parse::<i64>().ok()).flatten()?;
        (value < limit).then_some(value)
    };
    half.split_once(':')
        .filter(|(_, minute)| minute.len() == 2)
        .and_then(|(hour, minute)| Some(number(hour, 24)? * 60 + number(minute, 60)?))
        .ok_or_else(|| "時刻は 09:00 のように入れてください".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_dates_both_ways() {
        assert_eq!(Minute::new((1970, 1, 1), 0), Minute(0));
        assert_eq!(
            Minute::new((2027, 1, 1), 9 * 60).label(),
            "2027-01-01（金）09:00"
        );
        assert_eq!(
            Minute::new((2028, 2, 29), 5).label(),
            "2028-02-29（火）00:05"
        );
        // 続く日は、日付も曜日も 1 つずつ進む
        let mut day = Minute::new((1999, 12, 30), 0);
        for _ in 0..1000 {
            let (y, m, d) = day.date();
            assert_eq!(Minute::new((y, m, d), 0), day);
            let next = Minute(day.0 + DAY);
            assert_eq!((day.weekday() + 1) % 7, next.weekday());
            day = next;
        }
        assert_eq!(Minute(DAY + 61).midnight(), Minute(DAY));
    }

    #[test]
    fn reads_times() {
        assert_eq!(parse_time("9:05"), Ok(545));
        assert_eq!(parse_time(" ２３：５９ "), Ok(23 * 60 + 59));
        for wrong in [
            "", "9", "24:00", "9:60", "9:5", "+9:00", "009:00", "9:00:00",
        ] {
            assert!(parse_time(wrong).is_err(), "{wrong}");
        }
    }
}
