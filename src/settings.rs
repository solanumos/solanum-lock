use solanum_common::config::Conf;

use crate::text;

pub const MESSAGE: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    Large,
    Small,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notes {
    Count,
    Text,
    Hidden,
}

pub struct Settings {
    pub clock: Clock,
    pub half: bool,
    pub date: bool,
    pub name: bool,
    pub message: String,
    pub dots: bool,
    pub finger: bool,
    pub layout: bool,
    pub caps_lock: bool,
    pub battery: bool,
    pub track: bool,
    pub weather: bool,
    pub notes: Notes,
    pub power: bool,
}

impl Settings {
    pub fn load() -> Settings {
        let conf = Conf::load("lock", "lock.conf");
        let clock = match conf.word("clock", &["large", "small", "none"]).as_deref() {
            Some("small") => Clock::Small,
            Some("none") => Clock::Hidden,
            _ => Clock::Large,
        };
        let hours = conf.word("hours", &["24h", "12h"]);
        let half = hours.as_deref() == Some("12h");
        let notes = match conf.word("notes", &["count", "text", "none"]).as_deref() {
            Some("text") => Notes::Text,
            Some("none") => Notes::Hidden,
            _ => Notes::Count,
        };
        Settings {
            clock,
            half,
            date: conf.yes("date").unwrap_or(true),
            name: conf.yes("name").unwrap_or(true),
            message: text::line(conf.text("message").unwrap_or_default(), MESSAGE),
            dots: conf.yes("dots").unwrap_or(true),
            finger: conf.yes("finger").unwrap_or(true),
            layout: conf.yes("layout").unwrap_or(true),
            caps_lock: conf.yes("caps_lock").unwrap_or(true),
            battery: conf.yes("battery").unwrap_or(true),
            track: conf.yes("track").unwrap_or(true),
            weather: conf.yes("weather").unwrap_or(true),
            notes,
            power: conf.yes("power").unwrap_or(true),
        }
    }
}
