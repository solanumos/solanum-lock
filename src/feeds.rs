use std::thread;

use solanum_common::log;
use solanum_common::pixels::Sender;
use solanum_common::sway::{EventType, Sway};

use crate::screen::Message;
use crate::text;

const LINE: usize = 60;

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = thread::Builder::new().name(name.to_string()).spawn(work) {
        log::warn(format_args!("the lock's {name} line can't start: {error}"));
    }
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
