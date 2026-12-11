use std::thread;
use std::time::Duration;

use solanum_common::bus::mpris::{Mpris, Playback, Player};
use solanum_common::bus::upower::{Battery, Charge, Upower};
use solanum_common::bus::{Bus, Watch};
use solanum_common::pixels::Sender;
use solanum_common::sway::{EventType, Sway};
use solanum_common::{log, words};

use crate::screen::Message;
use crate::text;

const AGAIN: Duration = Duration::from_secs(60);
const LINE: usize = 60;

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = thread::Builder::new().name(name.to_string()).spawn(work) {
        log::warn(format_args!("the lock's {name} line can't start: {error}"));
    }
}

fn wait(watch: &mut Option<Watch>) -> bool {
    match watch {
        Some(watch) => watch.wait(AGAIN).is_ok(),
        None => {
            thread::sleep(AGAIN);
            true
        }
    }
}

fn battery_line(battery: &Battery) -> String {
    let percent = battery.percent.round().clamp(0.0, 100.0) as u32;
    match battery.charge {
        Charge::Charging => words::t("CHG %d", &[&percent]),
        _ => words::t("BAT %d", &[&percent]),
    }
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
                .map(|battery| battery_line(&battery));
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
        format!("{title} · {artists}")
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

pub fn layout(sender: Sender<Message>) {
    spawn("layout", move || {
        let Ok(mut sway) = Sway::connect() else {
            return;
        };
        let events = sway.events(&[EventType::Input]).ok();
        loop {
            let name = sway.inputs().ok().and_then(|inputs| {
                inputs
                    .into_iter()
                    .filter(|input| input.input_type == "keyboard")
                    .find_map(|input| {
                        input
                            .xkb_active_layout_name
                            .map(|name| text::line(&name, LINE))
                            .filter(|name| !name.is_empty())
                    })
            });
            if !sender.send(Message::Layout(name)) {
                return;
            }
            match &events {
                Some(events) if events.recv().is_ok() => {}
                _ => return,
            }
        }
    });
}
