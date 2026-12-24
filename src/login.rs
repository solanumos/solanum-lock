use std::ffi::{CStr, OsString};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use solanum_common::events::Kind;
use solanum_common::fs;
use solanum_common::privilege::{self, DISMISSED, NOT_ALLOWED};
use solanum_common::words::{self, t};

pub const WORD: &CStr = c"login-clock";
const OVER: &str = "/usr/share/sddm/themes/solanum/theme.conf.user";
const HOURS: [&str; 2] = ["24h", "12h"];
const MOST: u64 = 64 << 10;
const PATIENCE: Duration = Duration::from_secs(10 * 60);

fn chosen(text: &str) -> &'static str {
    let mut general = false;
    let mut found = HOURS[0];
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            general = line == "[General]";
        }
        let pair = line.split_once('=').filter(|_| general);
        if let Some((_, value)) = pair.filter(|(key, _)| key.trim() == "clock") {
            let half = value.trim() == HOURS[1];
            found = HOURS[usize::from(half)];
        }
    }
    found
}

fn why(code: Option<i32>, said: &str) -> String {
    match code {
        Some(DISMISSED | NOT_ALLOWED) => t(
            "No administrator allowed it, so the login screen stays as it is",
            &[],
        ),
        _ => t("The login screen didn't change: %s", &[&said]),
    }
}

fn set(hours: &str) -> Result<(), String> {
    let root = privilege::root("lock").verb("login-clock", &[hours]);
    let mut events = root
        .within(PATIENCE)
        .run()
        .map_err(|error| why(None, &error.to_string()))?;
    let failed = events.by_ref().filter(|event| event.kind == Kind::Fail);
    let said = failed.last().map(|event| event.text);
    let ending = events.end();
    if ending.ok() {
        return Ok(());
    }
    let said = said.unwrap_or_else(|| ending.to_string());
    Err(why(ending.code, &said))
}

pub fn run(rest: &[OsString]) -> ExitCode {
    words::start("lock");
    let rest: Vec<&str> = rest.iter().filter_map(|word| word.to_str()).collect();
    match rest.as_slice() {
        [] => {
            let text = fs::read_text(Path::new(OVER), MOST).unwrap_or_default();
            println!("{}", chosen(&text));
            ExitCode::SUCCESS
        }
        [hours] if HOURS.contains(hours) => match set(hours) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: solanum-lock login-clock [24h|12h]");
            ExitCode::from(2)
        }
    }
}
