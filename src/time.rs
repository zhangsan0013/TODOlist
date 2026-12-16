use std::ptr::null;
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    TzSpecificLocalTimeToSystemTime, TIME_ZONE_INFORMATION,
};

const MINUTE: u64 = 600_000_000;
const FORMAT_ERROR: &str = "请输入有效日期，例如 2026-12-20 或 2026-12-20 09:30";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    Day(u16, u16, u16),
    // Windows FILETIME 起点至截止时刻的 UTC 分钟数，跨时区保持同一时刻。
    Instant(u64),
}

pub struct Clock {
    day: (u16, u16, u16),
    minute: u64,
}

fn ticks(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

impl Clock {
    pub fn now() -> Self {
        let mut local = SYSTEMTIME::default();
        let mut utc = FILETIME::default();
        unsafe {
            GetLocalTime(&mut local);
            GetSystemTimeAsFileTime(&mut utc);
        }
        Self {
            day: (local.wYear, local.wMonth, local.wDay),
            minute: ticks(utc) / MINUTE,
        }
    }
}

pub fn next_refresh_ms(due: impl Iterator<Item = Due>) -> u32 {
    let mut local = SYSTEMTIME::default();
    let mut utc = FILETIME::default();
    unsafe {
        GetLocalTime(&mut local);
        GetSystemTimeAsFileTime(&mut utc);
    }
    // 当天发生夏令时切换时，到下个本地零点可能不足或超过 24 小时。
    let mut wall = FILETIME::default();
    let mut midnight_utc = SYSTEMTIME::default();
    let mut next = FILETIME::default();
    let day = 1440 * MINUTE;
    let now = ticks(utc);
    unsafe {
        SystemTimeToFileTime(&local, &mut wall);
    }
    let midnight = from_ticks((ticks(wall) / day + 1) * day).unwrap();
    let mut delay = if unsafe {
        TzSpecificLocalTimeToSystemTime(null(), &midnight, &mut midnight_utc) != 0
            && SystemTimeToFileTime(&midnight_utc, &mut next) != 0
    } && ticks(next) > now
    {
        (ticks(next) - now) / 10_000 + 1
    } else {
        // 部分时区直接跳过零点，一小时后重新按系统时间计算。
        3_600_000
    };
    for d in due {
        if let Due::Instant(n) = d {
            if let Some(wait) = (n * MINUTE).checked_sub(now) {
                delay = delay.min(wait / 10_000 + 1);
            }
        }
    }
    delay as u32
}

fn from_ticks(value: u64) -> Option<SYSTEMTIME> {
    let ft = FILETIME {
        dwLowDateTime: value as u32,
        dwHighDateTime: (value >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    (unsafe { FileTimeToSystemTime(&ft, &mut utc) } != 0).then_some(utc)
}

fn in_zone(utc: &SYSTEMTIME, zone: *const TIME_ZONE_INFORMATION) -> Option<SYSTEMTIME> {
    let mut local = SYSTEMTIME::default();
    (unsafe { SystemTimeToTzSpecificLocalTime(zone, utc, &mut local) } != 0).then_some(local)
}

pub fn stamp(t: SYSTEMTIME, timed: bool) -> String {
    let day = format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay);
    if timed {
        format!("{day} {:02}:{:02}", t.wHour, t.wMinute)
    } else {
        day
    }
}

pub fn creation_text(seconds: u64) -> Option<String> {
    let value = seconds
        .checked_add(11_644_473_600)?
        .checked_mul(10_000_000)?;
    let utc = from_ticks(value)?;
    Some(stamp(in_zone(&utc, null())?, true))
}

pub fn parse_parts(text: &str) -> Result<(SYSTEMTIME, bool), String> {
    let b = text.as_bytes();
    let timed = b.len() == 16;
    if !(b.len() == 10 || timed)
        || !text.is_ascii()
        || b[4] != b'-'
        || b[7] != b'-'
        || (timed && (b[10] != b' ' || b[13] != b':'))
    {
        return Err(FORMAT_ERROR.into());
    }
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<u16>().ok())
            .flatten()
            .ok_or(FORMAT_ERROR)
    };
    let t = SYSTEMTIME {
        wYear: number(&text[..4])?,
        wMonth: number(&text[5..7])?,
        wDay: number(&text[8..10])?,
        wHour: if timed { number(&text[11..13])? } else { 0 },
        wMinute: if timed { number(&text[14..])? } else { 0 },
        ..SYSTEMTIME::default()
    };
    let mut ft = FILETIME::default();
    if unsafe { SystemTimeToFileTime(&t, &mut ft) } == 0 {
        return Err(FORMAT_ERROR.into());
    }
    Ok((t, timed))
}

impl Due {
    pub fn parse(text: &str) -> Result<Option<Self>, String> {
        if text.trim().is_empty() {
            return Ok(None);
        }
        let (t, timed) = parse_parts(text.trim())?;
        Self::from_local(t, timed, null()).map(Some)
    }

    fn from_local(
        t: SYSTEMTIME,
        timed: bool,
        zone: *const TIME_ZONE_INFORMATION,
    ) -> Result<Self, String> {
        if !timed {
            return Ok(Self::Day(t.wYear, t.wMonth, t.wDay));
        }
        let mut utc = SYSTEMTIME::default();
        if unsafe { TzSpecificLocalTimeToSystemTime(zone, &t, &mut utc) } == 0 {
            return Err(FORMAT_ERROR.into());
        }
        if in_zone(&utc, zone).map(|local| stamp(local, true)) != Some(stamp(t, true)) {
            return Err("该时刻在当前时区不存在，请重新选择".into());
        }
        Self::from_utc(utc)
    }

    fn from_utc(utc: SYSTEMTIME) -> Result<Self, String> {
        let mut ft = FILETIME::default();
        if unsafe { SystemTimeToFileTime(&utc, &mut ft) } == 0
            || !(1601..=9999).contains(&utc.wYear)
        {
            return Err(FORMAT_ERROR.into());
        }
        Ok(Self::Instant(ticks(ft) / MINUTE))
    }

    pub fn decode(value: &str) -> Result<Self, String> {
        let raw = value.strip_suffix('Z');
        let (t, timed) = parse_parts(raw.unwrap_or(value))?;
        match (raw, timed) {
            (Some(_), true) => Self::from_utc(t),
            (None, false) => Ok(Self::Day(t.wYear, t.wMonth, t.wDay)),
            _ => Err("截止时间精度或时区标识不正确".into()),
        }
    }

    pub fn encode(self) -> String {
        match self {
            Self::Day(y, m, d) => format!("{y:04}-{m:02}-{d:02}"),
            Self::Instant(n) => format!("{}Z", stamp(from_ticks(n * MINUTE).unwrap(), true)),
        }
    }

    pub fn local(self) -> String {
        match self {
            Self::Day(..) => self.encode(),
            Self::Instant(n) => in_zone(&from_ticks(n * MINUTE).unwrap(), null())
                .map(|t| stamp(t, true))
                .unwrap_or_else(|| self.encode()),
        }
    }

    pub fn overdue(self, now: &Clock) -> bool {
        match self {
            Self::Day(y, m, d) => now.day > (y, m, d),
            Self::Instant(n) => now.minute >= n,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validation_and_precision() {
        assert_eq!(Due::parse(" ").unwrap(), None);
        for input in [
            "2024-02-29",
            "2026-12-20",
            "2026-12-20 00:00",
            "2026-01-31 23:59",
        ] {
            let due = Due::parse(input).unwrap().unwrap();
            assert_eq!(due.local(), input);
            assert_eq!(Due::decode(&due.encode()).unwrap(), due);
        }
        for bad in [
            "2026-02-29",
            "2026-04-31",
            "2026-00-01",
            "2031-01-01 24:00",
            "2026-01-01 12:60",
            "2026-01-+1",
            "2026年12月",
            "2026-01-01Z",
        ] {
            assert!(Due::parse(bad).is_err(), "{bad}");
        }
        assert!(Due::decode("2026-12-20 00:00").is_err());
    }
    #[test]
    fn end_of_local_day_is_not_midnight_at_the_start() {
        for (date, next) in [("2024-02-29", (2024, 3, 1)), ("2026-12-31", (2027, 1, 1))] {
            let day = Due::decode(date).unwrap();
            let midnight = Due::decode(&format!("{date} 00:00Z")).unwrap();
            let Due::Instant(minute) = midnight else {
                unreachable!()
            };
            let Due::Day(y, m, d) = day else {
                unreachable!()
            };
            let clock = Clock {
                day: (y, m, d),
                minute,
            };
            assert!(midnight.overdue(&clock));
            assert!(!day.overdue(&clock));
            assert!(!day.overdue(&Clock {
                minute: minute + 1439,
                ..clock
            }));
            assert!(day.overdue(&Clock {
                day: next,
                minute: minute + 1440
            }));
        }
    }
    #[test]
    fn hong_kong_to_tokyo_preserves_the_instant() {
        let hong_kong = TIME_ZONE_INFORMATION {
            Bias: -480,
            ..Default::default()
        };
        let tokyo = TIME_ZONE_INFORMATION {
            Bias: -540,
            ..Default::default()
        };
        let (time, timed) = parse_parts("2026-12-20 09:00").unwrap();
        let due = Due::from_local(time, timed, &hong_kong).unwrap();
        assert_eq!(due.encode(), "2026-12-20 01:00Z");
        let Due::Instant(n) = due else { unreachable!() };
        let japan = in_zone(&from_ticks(n * MINUTE).unwrap(), &tokyo).unwrap();
        assert_eq!(stamp(japan, true), "2026-12-20 10:00");
    }
}
