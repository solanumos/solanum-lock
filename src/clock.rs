use std::ffi::CStr;
use std::time::Duration;

use solanum_common::words::t;

const LONGEST: Duration = Duration::from_secs(5);
const LATE: Duration = Duration::from_millis(50);

pub struct Time {
    pub clock: String,
    pub date: String,
    pub wait: Duration,
}

pub fn start() {
    unsafe { libc::setlocale(libc::LC_TIME, c"".as_ptr()) };
}

fn format(at: &libc::tm, pattern: &CStr) -> String {
    let mut room = [0u8; 256];
    let length =
        unsafe { libc::strftime(room.as_mut_ptr().cast(), room.len(), pattern.as_ptr(), at) };
    String::from_utf8_lossy(&room[..length.min(room.len())]).into_owned()
}

fn hours(at: &libc::tm, half: bool) -> String {
    if !half {
        return format(at, c"%H:%M");
    }
    let part = if at.tm_hour < 12 { "AM" } else { "PM" };
    format!("{} {}", format(at, c"%-I:%M"), t(part, &[]))
}

pub fn now(half: bool) -> Time {
    let seconds = unsafe { libc::time(std::ptr::null_mut()) };
    let mut at: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&seconds, &mut at) }.is_null() {
        return Time {
            clock: String::new(),
            date: String::new(),
            wait: LONGEST,
        };
    }
    let left = u64::try_from(60 - at.tm_sec.clamp(0, 59)).unwrap_or(60);
    Time {
        clock: hours(&at, half),
        date: format(&at, c"%A %-d %B"),
        wait: Duration::from_secs(left).min(LONGEST) + LATE,
    }
}
