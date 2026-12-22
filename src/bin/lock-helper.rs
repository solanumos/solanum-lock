use std::error::Error;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::process::ExitCode;

use solanum_common::fs as atomic;
use solanum_common::privilege::{Call, Helper};
use solanum_common::words::{self, t};

const THEME: &str = "/usr/share/sddm/themes/solanum/theme.conf";
const OVER: &str = "/usr/share/sddm/themes/solanum/theme.conf.user";
const SECTION: &str = "[General]";
const KEY: &str = "clock";
const WHOLE: &str = "24h";
const MOST: u64 = 64 << 10;

fn read(path: &str) -> io::Result<Option<String>> {
    match atomic::read_text(Path::new(path), MOST) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn without(before: &str) -> Vec<&str> {
    let mut general = false;
    let mut kept = Vec::new();
    for line in before.lines() {
        let bare = line.trim();
        if bare.starts_with('[') {
            general = bare == SECTION;
        }
        let key = bare.split_once('=').map(|(key, _)| key.trim());
        if !general || key != Some(KEY) {
            kept.push(line);
        }
    }
    kept
}

fn changed(before: &str, hours: &str) -> String {
    let mut lines = without(before);
    let line = format!("{KEY}={hours}");
    if hours != WHOLE {
        let at = lines.iter().position(|line| line.trim() == SECTION);
        let at = at.unwrap_or_else(|| {
            lines.insert(0, SECTION);
            0
        });
        lines.insert(at + 1, &line);
    }
    let empty = |line: &&str| line.trim().is_empty() || line.trim() == SECTION;
    if lines.iter().all(empty) {
        return String::new();
    }
    lines.iter().flat_map(|line| [*line, "\n"]).collect()
}

fn login_clock(call: &Call) -> Result<(), Box<dyn Error>> {
    let hours = call.args.first().map_or(WHOLE, String::as_str);
    if hours != WHOLE && !Path::new(THEME).is_file() {
        let missing = "there's no %s, so the login screen isn't Solanum's";
        return Err(t(missing, &[&THEME]).into());
    }
    let before = read(OVER)?;
    let text = changed(before.as_deref().unwrap_or_default(), hours);
    if !text.is_empty() {
        atomic::install(Path::new(OVER), text.as_bytes(), 0o644)?;
    } else if before.is_some() {
        fs::remove_file(OVER)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    words::start("lock");
    Helper::new("lock")
        .verb("login-clock", "24h|12h", login_clock)
        .describe(
            &t("Change the login screen's clock", &[]),
            &t(
                "Changing the login screen's clock needs an administrator",
                &[],
            ),
        )
        .serve()
}
