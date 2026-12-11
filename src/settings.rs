use solanum_common::config::Conf;

use crate::text;

pub const MESSAGE: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    Large,
    Small,
    Hidden,
}

pub struct Settings {
    pub clock: Clock,
    pub date: bool,
    pub name: bool,
    pub message: String,
}

impl Settings {
    pub fn load() -> Settings {
        let conf = Conf::load("lock", "lock.conf");
        let clock = match conf.word("clock", &["large", "small", "none"]).as_deref() {
            Some("small") => Clock::Small,
            Some("none") => Clock::Hidden,
            _ => Clock::Large,
        };
        Settings {
            clock,
            date: conf.yes("date").unwrap_or(true),
            name: conf.yes("name").unwrap_or(true),
            message: text::line(conf.text("message").unwrap_or_default(), MESSAGE),
        }
    }
}
