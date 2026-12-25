use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use solanum_common::bus::dunst::{Dunst, Note};
use solanum_common::bus::logind::{Logind, Power};
use solanum_common::bus::mpris::{Mpris, Playback, Player};
use solanum_common::bus::upower::{Battery, Charge, Upower};
use solanum_common::bus::{Allowed, Bus, Props, Watch};
use solanum_common::pixels::Sender;
use solanum_common::run::Limit;
use solanum_common::sway::{EventType, Sway, ipc};
use solanum_common::{fs, log, paths, words};

use crate::screen::Message;
use crate::settings::Notes;
use crate::text;
use crate::you;

const AGAIN: Duration = Duration::from_secs(60);
const PATIENCE: Duration = Duration::from_secs(5);
const LINE: usize = 60;
const WEATHER: u64 = 64 * 1024;
const KEPT: Duration = Duration::from_secs(3 * 60 * 60);
const SHOWN: usize = 3;
const STAY: Duration = Duration::from_secs(10);
const LOW: u32 = 15;
const QUIET: [&str; 3] = ["do-not-disturb", "focus", "sharing"];
const POWERS: [Power; 3] = [Power::Suspend, Power::Restart, Power::PowerOff];
const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const DUNST: &str = "org.dunstproject.cmd0";
const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";

#[derive(PartialEq)]
pub struct Left {
    pub line: String,
    pub low: bool,
}

#[derive(Default, PartialEq)]
pub struct Noted {
    pub count: Option<String>,
    pub lines: Vec<String>,
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = thread::Builder::new().name(name.to_string()).spawn(work) {
        log::warn(format_args!("the lock's {name} line can't start: {error}"));
    }
}

fn wait_for(watch: &mut Option<Watch>, limit: Duration) -> bool {
    match watch {
        Some(watch) => watch.wait(limit).is_ok(),
        None => {
            thread::sleep(limit);
            true
        }
    }
}

fn wait(watch: &mut Option<Watch>) -> bool {
    wait_for(watch, AGAIN)
}

fn left(battery: &Battery) -> Left {
    let percent = battery.percent.round().clamp(0.0, 100.0) as u32;
    let drains = matches!(battery.charge, Charge::Discharging | Charge::Empty);
    let low = drains && percent <= LOW;
    let line = match battery.charge {
        Charge::Charging => words::t("Battery %d%%, charging", &[&percent]),
        _ if low => words::t("Battery %d%%. Plug in the charger", &[&percent]),
        _ => words::t("Battery %d%%", &[&percent]),
    };
    Left { line, low }
}

pub fn battery(sender: Sender<Message>) {
    spawn("battery", move || {
        let Ok(bus) = Bus::system() else {
            return;
        };
        let upower = Upower::new(&bus);
        let mut watch = upower.watch().ok();
        loop {
            let line = upower
                .display()
                .ok()
                .flatten()
                .map(|battery| left(&battery));
            if !sender.send(Message::Battery(line)) || !wait(&mut watch) {
                return;
            }
        }
    });
}

fn track_line(players: &[Player]) -> Option<String> {
    let player = players.iter().find(|player| {
        player.playback != Playback::Stopped && !text::plain(&player.title).is_empty()
    })?;
    let title = text::plain(&player.title);
    let artists = text::plain(&player.artists.join(", "));
    let said = if artists.is_empty() {
        title
    } else {
        format!("{title}, {artists}")
    };
    let said = match player.playback {
        Playback::Paused => words::t("Paused: %s", &[&said]),
        _ => said,
    };
    Some(text::cut(&said, LINE))
}

pub fn track(sender: Sender<Message>) {
    spawn("track", move || {
        let Ok(bus) = Bus::session() else {
            return;
        };
        let mpris = Mpris::new(&bus);
        let mut watch = mpris.watch().ok();
        loop {
            let line = mpris
                .players()
                .ok()
                .and_then(|players| track_line(&players));
            if !sender.send(Message::Track(line)) || !wait(&mut watch) {
                return;
            }
        }
    });
}

fn weather_line() -> Option<String> {
    let text = fs::read_text(&paths::cache().join("weather.json"), WEATHER).ok()?;
    let weather: serde_json::Value = serde_json::from_str(&text).ok()?;
    let fetched = Duration::from_secs(weather["fetched"].as_u64()?);
    let age = SystemTime::now().duration_since(UNIX_EPOCH.checked_add(fetched)?);
    let line = text::line(weather["summary"].as_str()?, LINE);
    (age.is_ok_and(|age| age < KEPT) && !line.is_empty()).then_some(line)
}

pub fn weather(sender: Sender<Message>) {
    spawn("weather", move || {
        while sender.send(Message::Weather(weather_line())) {
            thread::sleep(AGAIN);
        }
    });
}

pub fn waking(sender: Sender<Message>, weather: bool) {
    spawn("waking", move || {
        let Ok(mut watch) = Bus::system().and_then(|bus| Logind::new(&bus).watch()) else {
            return;
        };
        loop {
            if !sender.send(Message::Woke) {
                return;
            }
            if weather {
                sender.send(Message::Weather(weather_line()));
            }
            loop {
                match watch.wait(AGAIN) {
                    Ok(Some(signal)) if signal.member == "PrepareForSleep" => {
                        if let Ok(false) = signal.message.body().deserialize::<bool>() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
        }
    });
}

fn note_line(note: &Note) -> String {
    let summary = text::plain(&note.summary);
    let body = text::plain(&text::untagged(&note.body));
    let said = match (summary.is_empty(), body.is_empty()) {
        (false, false) => {
            let side = text::side(&summary);
            format!("{side}{} · {}", text::apart(&summary), text::apart(&body))
        }
        (false, true) => summary,
        _ => body,
    };
    let app = text::plain(&note.app);
    let said = match (app.is_empty(), said.is_empty()) {
        (false, false) => format!("{}: {}", text::apart(&app), text::apart(&said)),
        (false, true) => app,
        (true, false) => said,
        (true, true) => words::t("Notification", &[]),
    };
    text::cut(&said, LINE)
}

fn counted(count: usize) -> String {
    if count == 1 {
        words::t("1 notification", &[])
    } else {
        words::t("%d notifications", &[&count])
    }
}

fn quiet(bus: &Bus, dunst: &Dunst) -> bool {
    if dunst.paused().unwrap_or(false) {
        return true;
    }
    let rules: Vec<Props> = bus
        .call(NOTIFICATIONS, NOTIFICATIONS_PATH, DUNST, "RuleList", &())
        .unwrap_or_default();
    rules.iter().any(|rule| {
        let name = rule
            .get("name")
            .and_then(|value| <&str>::try_from(value).ok())
            .unwrap_or("");
        let on = rule
            .get("enabled")
            .and_then(|value| bool::try_from(value).ok())
            .unwrap_or(false);
        on && QUIET.contains(&name)
    })
}

struct Since {
    started: SystemTime,
    before: Option<(usize, usize)>,
    open: (usize, Instant),
}

impl Since {
    fn stay(&self) -> Duration {
        let (open, at) = self.open;
        if open == 0 {
            return Duration::ZERO;
        }
        STAY.saturating_sub(at.elapsed())
    }
}

fn noted(bus: &Bus, dunst: &Dunst, notes: Notes, since: &mut Since) -> Noted {
    let Ok(history) = dunst.history() else {
        return Noted::default();
    };
    let on_screen = dunst.shown().unwrap_or(0) as usize + dunst.waiting().unwrap_or(0) as usize;
    let fresh: Vec<&Note> = history
        .iter()
        .filter(|note| note.at >= since.started)
        .collect();
    let older = history.len() - fresh.len();
    let (before, shown_before) = *since.before.get_or_insert((older, on_screen));
    let still = shown_before.saturating_sub(older.saturating_sub(before));
    let open = on_screen.saturating_sub(still);
    let at = if open > since.open.0 {
        Instant::now()
    } else {
        since.open.1
    };
    since.open = (open, at);
    let stays = open > 0 && since.stay().is_zero();
    let count = fresh.len() + open;
    if count == 0 || quiet(bus, dunst) {
        return Noted::default();
    }
    if notes != Notes::Text || (fresh.is_empty() && !stays) {
        return Noted {
            count: Some(counted(count)),
            lines: Vec::new(),
        };
    }
    let mut lines: Vec<String> = fresh
        .iter()
        .take(SHOWN)
        .map(|note| note_line(note))
        .collect();
    let more = count - lines.len() - if stays { open } else { 0 };
    if more > 0 {
        lines.push(words::t("and %d more", &[&more]));
    }
    if stays {
        lines.push(match open {
            1 => words::t("1 notification is open on the desktop", &[]),
            _ => words::t("%d notifications are open on the desktop", &[&open]),
        });
    }
    Noted { count: None, lines }
}

pub fn notes(sender: Sender<Message>, notes: Notes, started: SystemTime) {
    spawn("notes", move || {
        let Ok(bus) = Bus::session() else {
            return;
        };
        let dunst = Dunst::new(&bus);
        let mut watch = dunst.watch().ok();
        let mut since = Since {
            started,
            before: None,
            open: (0, Instant::now()),
        };
        loop {
            let noted = noted(&bus, &dunst, notes, &mut since);
            let stay = since.stay();
            let limit = if stay.is_zero() { AGAIN } else { stay };
            if !sender.send(Message::Notes(noted)) || !wait_for(&mut watch, limit) {
                return;
            }
        }
    });
}

pub fn layout(sender: Sender<Message>) {
    spawn("layout", move || {
        let Ok(mut events) =
            ipc::Connection::new().and_then(|sway| sway.subscribe([EventType::Input]))
        else {
            return;
        };
        loop {
            if !sender.send(Message::Layout(keyboard())) {
                return;
            }
            match events.next() {
                Some(Ok(_) | Err(ipc::Error::SerdeJson(_))) => {}
                _ => return,
            }
        }
    });
}

fn keyboard() -> Option<String> {
    let mut sway = UnixStream::from(ipc::Connection::new().ok()?);
    sway.set_read_timeout(Some(PATIENCE)).ok()?;
    sway.set_write_timeout(Some(PATIENCE)).ok()?;
    sway.write_all(&ipc::CommandType::GetInputs.encode()).ok()?;
    let mut head = [0; 14];
    sway.read_exact(&mut head).ok()?;
    let (magic, rest) = head.split_first_chunk::<6>()?;
    if *magic != ipc::MAGIC {
        return None;
    }
    let size = u32::from_ne_bytes(*rest.first_chunk::<4>()?);
    let inputs: Vec<serde_json::Value> =
        serde_json::from_reader(sway.take(u64::from(size))).ok()?;
    let several = |input: &&serde_json::Value| {
        let layouts = input["xkb_layout_names"].as_array();
        input["type"] == "keyboard" && layouts.is_some_and(|layouts| layouts.len() > 1)
    };
    inputs.iter().filter(several).find_map(|input| {
        input["xkb_active_layout_name"]
            .as_str()
            .map(|name| text::line(name, LINE))
            .filter(|name| !name.is_empty())
    })
}

pub fn password(sender: Sender<Message>) {
    spawn("password", move || {
        sender.send(Message::Bare(you::bare()));
    });
}

pub fn scale(sender: Sender<Message>) {
    spawn("scale", move || {
        let args = ["get", "org.gnome.desktop.interface", "text-scaling-factor"];
        let said = Limit::secs(PATIENCE.as_secs()).english();
        let factor = said
            .capture("gsettings", &args)
            .ok()
            .filter(|said| said.ok())
            .and_then(|said| said.text().trim().parse().ok())
            .filter(|factor| (0.5..=4.0).contains(factor));
        if let Some(factor) = factor {
            sender.send(Message::Scale(factor));
        }
    });
}

fn runs(name: &str) -> bool {
    let me = unsafe { libc::getuid() };
    std::fs::read_dir("/proc").is_ok_and(|all| {
        all.flatten().any(|each| {
            each.metadata().is_ok_and(|about| about.uid() == me)
                && std::fs::read_to_string(each.path().join("comm"))
                    .is_ok_and(|said| said.trim_end() == name)
        })
    })
}

pub fn keys(sender: Sender<Message>) {
    spawn("keys", move || {
        if runs("wvkbd-mobintl") {
            sender.send(Message::Keys);
        }
    });
}

pub fn screens_on() {
    let lit = Sway::connect().and_then(|mut sway| sway.run("output * power on"));
    if let Err(error) = lit {
        log::warn(format_args!("the screens may stay off: {error}"));
    }
}

pub fn next_layout() {
    spawn("switch", || {
        let next = "input type:keyboard xkb_switch_layout next";
        if let Err(error) = Sway::connect().and_then(|mut sway| sway.run(next)) {
            log::warn(format_args!("the layout stays as it is: {error}"));
        }
    });
}

pub fn powers(sender: Sender<Message>) {
    spawn("power", move || {
        let Ok(bus) = Bus::system() else {
            return;
        };
        let logind = Logind::new(&bus);
        loop {
            let found = POWERS
                .into_iter()
                .filter(|power| matches!(logind.can(*power), Ok(Allowed::Yes | Allowed::Ask)))
                .collect();
            if !sender.send(Message::Powers(found)) {
                return;
            }
            thread::sleep(AGAIN);
        }
    });
}

fn method(power: Power) -> &'static str {
    match power {
        Power::Suspend => "Suspend",
        Power::Hibernate => "Hibernate",
        Power::Restart => "Reboot",
        Power::PowerOff => "PowerOff",
    }
}

pub fn power(sender: Sender<Message>, power: Power) {
    spawn("power", move || {
        let done = Bus::system().and_then(|bus| {
            bus.call::<_, ()>(
                LOGIND,
                LOGIND_PATH,
                LOGIND_MANAGER,
                method(power),
                &(false,),
            )
        });
        if let Err(error) = done {
            log::warn(format_args!("logind didn't {power:?}: {error}"));
            sender.send(Message::Held);
        }
    });
}
