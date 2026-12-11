use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use solanum_common::bus::logind::Power;
use solanum_common::pixels::{
    self, Act, Canvas, Face, Input, Key, Keysym, Place, Program, Rect, Sender,
};
use solanum_common::theme::{Colour, Theme};
use solanum_common::{log, words};

use crate::clock::{self, Time};
use crate::feeds;
use crate::guard;
use crate::pipe;
use crate::secret::Secret;
use crate::settings::{Clock, Notes, Settings};
use crate::state::{self, State};
use crate::text;
use crate::you;

const LARGE: u32 = 88;
const SMALL: u32 = 44;
const HEADING: u32 = 22;
const LABEL: u32 = 11;
const BODY: u32 = 16;
const GAP: i32 = 11;
const MARGIN: i32 = 44;
const FIELD: i32 = 352;
const DOT: i32 = 8;
const NAME: usize = 60;

pub struct Wiring {
    pub request: File,
    pub answer: File,
    pub status: File,
    pub ready: File,
    pub state: Option<State>,
    pub guard: libc::pid_t,
}

pub enum Message {
    Answer(bool),
    Gone,
    Battery(Option<String>),
    Track(Option<String>),
    Notes(Vec<String>),
    Layout(Option<String>),
    Powers(Vec<Power>),
}

struct Guard {
    status: Option<File>,
    unlocked: bool,
}

struct Shared {
    guard: Mutex<Guard>,
    ready: Mutex<Option<File>>,
    state: Option<State>,
}

fn hold<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn parent_gone(pid: libc::pid_t) {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if let Ok(fd) = c_int::try_from(fd) {
        if fd >= 0 {
            let fd = unsafe { OwnedFd::from_raw_fd(fd) };
            if unsafe { libc::getppid() } != pid {
                return;
            }
            let mut wanted = libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            loop {
                let done = unsafe { libc::poll(&mut wanted, 1, -1) };
                if done > 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    return;
                }
            }
        }
    }
    while unsafe { libc::getppid() } == pid {
        thread::sleep(Duration::from_secs(1));
    }
}

unsafe fn become_guard(wanted: [c_int; 3], argv: *const *const c_char) -> ! {
    unsafe {
        let moved = wanted.map(|fd| {
            if fd < 0 {
                -1
            } else {
                libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10)
            }
        });
        if moved[0] < 0 {
            libc::_exit(1);
        }
        for (target, fd) in (guard::STATUS_FD..).zip(moved) {
            if fd < 0 {
                libc::close(target);
            } else if libc::dup2(fd, target) < 0 {
                libc::_exit(1);
            }
        }
        pipe::close_from(guard::READY_FD + 1);
        libc::execv(c"/proc/self/exe".as_ptr(), argv);
        libc::_exit(127)
    }
}

fn spawn_guard(shared: &Shared, kept: &mut Guard) -> io::Result<libc::pid_t> {
    let (status_read, status_write) = pipe::pipe()?;
    let ready = hold(&shared.ready);
    let state = shared
        .state
        .as_ref()
        .map_or(-1, |state| state.file().as_raw_fd());
    let told = ready.as_ref().map_or(-1, AsRawFd::as_raw_fd);
    let mut words: Vec<&CStr> = vec![c"solanum-lock", guard::WORD];
    if state >= 0 {
        words.push(guard::STATE);
    }
    if told >= 0 {
        words.push(guard::READY);
    }
    let mut argv: Vec<*const c_char> = words.iter().map(|word| word.as_ptr()).collect();
    argv.push(std::ptr::null());
    let wanted = [status_read.as_raw_fd(), state, told];
    match unsafe { libc::fork() } {
        -1 => Err(io::Error::last_os_error()),
        0 => unsafe { become_guard(wanted, argv.as_ptr()) },
        pid => {
            drop(status_read);
            kept.status = Some(status_write);
            Ok(pid)
        }
    }
}

fn keep(first: libc::pid_t, shared: Arc<Shared>) {
    let mut guard = first;
    let mut ours = false;
    loop {
        if ours {
            pipe::reap(guard);
        } else {
            parent_gone(guard);
        }
        let mut kept = hold(&shared.guard);
        if kept.unlocked {
            return;
        }
        match spawn_guard(&shared, &mut kept) {
            Ok(pid) => {
                drop(kept);
                log::warn("the lock's guard ended, so another takes its place");
                guard = pid;
                ours = true;
            }
            Err(error) => {
                drop(kept);
                log::error(format_args!("the lock can't start another guard: {error}"));
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

fn listen(mut answer: File, sender: Sender<Message>) -> bool {
    let work = move || {
        while let Some(byte) = pipe::byte(&mut answer) {
            if !sender.send(Message::Answer(byte == b'y')) {
                return;
            }
        }
        sender.send(Message::Gone);
    };
    thread::Builder::new()
        .name(String::from("pam"))
        .spawn(work)
        .is_ok()
}

struct Colours {
    bg: Colour,
    fg: Colour,
    muted: Colour,
}

struct Row {
    face: Face,
    size: u32,
    text: String,
    colour: Colour,
}

pub struct Screen {
    shared: Arc<Shared>,
    settings: Settings,
    colours: Colours,
    secret: Secret,
    request: File,
    answer: Option<File>,
    started: SystemTime,
    name: String,
    time: Time,
    pending: bool,
    wrong: bool,
    full: bool,
    caps: bool,
    unlocking: bool,
    battery: Option<String>,
    track: Option<String>,
    notes: Vec<String>,
    layout: Option<String>,
    powers: Vec<Power>,
    buttons: HashMap<Place, Vec<(Rect, Power)>>,
    pressed: Option<(Place, Power)>,
}

fn label(power: Power) -> String {
    match power {
        Power::Suspend => words::t("SLEEP", &[]),
        Power::Restart => words::t("RESTART", &[]),
        _ => words::t("POWER OFF", &[]),
    }
}

impl Screen {
    fn new(shared: Arc<Shared>, request: File, answer: File) -> io::Result<Screen> {
        let theme = Theme::current();
        Ok(Screen {
            shared,
            settings: Settings::load(),
            colours: Colours {
                bg: theme.colour("bg"),
                fg: theme.colour("fg"),
                muted: theme.colour("fg-2"),
            },
            secret: Secret::new()?,
            request,
            answer: Some(answer),
            started: SystemTime::now(),
            name: text::line(&you::called(), NAME),
            time: clock::now(),
            pending: false,
            wrong: false,
            full: false,
            caps: false,
            unlocking: false,
            battery: None,
            track: None,
            notes: Vec::new(),
            layout: None,
            powers: Vec::new(),
            buttons: HashMap::new(),
            pressed: None,
        })
    }

    fn answered(&mut self, yes: bool) -> Act {
        if !self.pending {
            log::warn("PAM answered without a question, so the answer is left out");
            return Act::NONE;
        }
        self.pending = false;
        if !yes {
            self.wrong = true;
            return Act::REDRAW;
        }
        self.unlocking = true;
        if let Some(state) = &self.shared.state {
            if let Err(error) = state.free(state::LOCKED) {
                log::warn(format_args!("the lock's state file: {error}"));
            }
        }
        log::info("PAM says yes, so the lock unlocks the session");
        Act::UNLOCK
    }

    fn submit(&mut self) -> Act {
        if self.pending || self.unlocking || self.secret.is_empty() {
            return Act::NONE;
        }
        let length = u32::try_from(self.secret.bytes().len()).unwrap_or(u32::MAX);
        let mut sent = self.request.write_all(&length.to_le_bytes());
        if sent.is_ok() {
            sent = self.request.write_all(self.secret.bytes());
        }
        self.secret.wipe();
        self.full = false;
        if let Err(error) = sent {
            log::error(format_args!(
                "the PAM child can't be asked: {error}; the lock quits with the session locked"
            ));
            return Act::QUIT;
        }
        self.pending = true;
        self.wrong = false;
        Act::REDRAW
    }

    fn key(&mut self, key: &Key) -> Act {
        self.caps = key.modifiers.caps_lock;
        let sym = key.sym;
        if sym == Keysym::Return || sym == Keysym::KP_Enter || sym == Keysym::ISO_Enter {
            return self.submit();
        }
        if self.unlocking {
            return Act::NONE;
        }
        self.wrong = false;
        let held = key.modifiers;
        if sym == Keysym::Escape || (held.ctrl && (sym == Keysym::u || sym == Keysym::U)) {
            self.secret.wipe();
            self.full = false;
            return Act::REDRAW;
        }
        if sym == Keysym::BackSpace {
            if held.ctrl {
                self.secret.wipe();
            } else {
                self.secret.pop();
            }
            self.full = false;
            return Act::REDRAW;
        }
        if held.ctrl || held.alt || held.logo {
            return Act::REDRAW;
        }
        let Some(text) = &key.text else {
            return Act::REDRAW;
        };
        if text.is_empty() || text.chars().any(char::is_control) {
            return Act::REDRAW;
        }
        if !self.secret.push(text) || self.secret.is_full() {
            self.full = true;
        }
        Act::REDRAW
    }

    fn button(&self, place: &Place, x: f64, y: f64) -> Option<Power> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        self.buttons
            .get(place)?
            .iter()
            .find(|(area, _)| area.contains(x, y))
            .map(|(_, power)| *power)
    }

    fn press(&mut self, place: &Place, x: f64, y: f64) -> Act {
        self.pressed = self.button(place, x, y).map(|power| (place.clone(), power));
        if self.pressed.is_some() {
            Act::REDRAW
        } else {
            Act::NONE
        }
    }

    fn release(&mut self, place: &Place, x: f64, y: f64) -> Act {
        let Some((at, power)) = self.pressed.take() else {
            return Act::NONE;
        };
        if at == *place && self.button(place, x, y) == Some(power) {
            log::info(format_args!("asking logind to {power:?}"));
            feeds::power(power);
        }
        Act::REDRAW
    }

    fn status(&self) -> Option<(String, bool)> {
        if self.pending {
            return Some((words::t("Checking…", &[]), false));
        }
        if self.wrong {
            return Some((words::t("That password isn't right", &[]), true));
        }
        if self.full {
            return Some((
                words::t("That's as long as a password goes here", &[]),
                false,
            ));
        }
        if self.secret.is_empty() {
            return Some((words::t("Type your password, then press Enter", &[]), false));
        }
        None
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let size = match self.settings.clock {
            Clock::Large => Some(LARGE),
            Clock::Small => Some(SMALL),
            Clock::Hidden => None,
        };
        if let Some(size) = size {
            rows.push(Row {
                face: Face::Display,
                size,
                text: self.time.clock.clone(),
                colour: self.colours.fg,
            });
        }
        if self.settings.date {
            rows.push(Row {
                face: Face::Display,
                size: HEADING,
                text: self.time.date.clone(),
                colour: self.colours.fg,
            });
        }
        if self.settings.name && !self.name.is_empty() {
            rows.push(Row {
                face: Face::Display,
                size: HEADING,
                text: self.name.clone(),
                colour: self.colours.fg,
            });
        }
        if !self.settings.message.is_empty() {
            rows.push(Row {
                face: Face::Body,
                size: BODY,
                text: self.settings.message.clone(),
                colour: self.colours.muted,
            });
        }
        rows.retain(|row| !row.text.is_empty());
        rows
    }

    fn below(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = self
            .notes
            .iter()
            .map(|note| Row {
                face: Face::Body,
                size: BODY,
                text: note.clone(),
                colour: self.colours.muted,
            })
            .collect();
        if let Some(track) = &self.track {
            rows.push(Row {
                face: Face::Body,
                size: BODY,
                text: track.clone(),
                colour: self.colours.muted,
            });
        }
        if let Some(battery) = &self.battery {
            rows.push(Row {
                face: Face::Display,
                size: LABEL,
                text: battery.clone(),
                colour: self.colours.muted,
            });
        }
        rows.retain(|row| !row.text.is_empty());
        rows
    }

    fn inverted(
        &self,
        canvas: &mut Canvas<'_>,
        face: Face,
        size: u32,
        x: i32,
        y: i32,
        text: &str,
    ) -> Rect {
        let (width, height) = canvas.measure(face, size, text);
        let area = Rect {
            x: x - GAP / 2,
            y,
            width: width + GAP,
            height,
        };
        canvas.rect(area, self.colours.fg);
        canvas.text(face, size, x, y, text, self.colours.bg);
        area
    }

    fn field(&self, canvas: &mut Canvas<'_>, top: i32) -> i32 {
        let (_, line) = canvas.measure(Face::Display, HEADING, "M");
        let height = line + 2 * GAP;
        let area = Rect {
            x: (canvas.width() - FIELD) / 2,
            y: top,
            width: FIELD,
            height,
        };
        canvas.frame(area, 2, self.colours.fg);
        let room = usize::try_from((FIELD - 2 * GAP) / (2 * DOT)).unwrap_or(0);
        let shown = self.secret.chars().min(room);
        let start = area.x + GAP;
        let middle = top + (height - DOT) / 2;
        for index in 0..shown {
            let x = start + 2 * DOT * i32::try_from(index).unwrap_or(0);
            canvas.rect(
                Rect {
                    x,
                    y: middle,
                    width: DOT,
                    height: DOT,
                },
                self.colours.fg,
            );
        }
        height
    }

    fn labels(&self, canvas: &mut Canvas<'_>, top: i32) -> i32 {
        let mut parts: Vec<(String, bool)> = Vec::new();
        if self.settings.layout {
            if let Some(layout) = &self.layout {
                parts.push((layout.to_uppercase(), false));
            }
        }
        if self.settings.caps_lock && self.caps {
            parts.push((words::t("CAPS LOCK", &[]), true));
        }
        if parts.is_empty() {
            return 0;
        }
        let sizes: Vec<(i32, i32)> = parts
            .iter()
            .map(|(text, _)| canvas.measure(Face::Display, LABEL, text))
            .collect();
        let width: i32 = sizes.iter().map(|(width, _)| width + 2 * GAP).sum::<i32>() - 2 * GAP;
        let height = sizes.iter().map(|(_, height)| *height).max().unwrap_or(0);
        let mut x = (canvas.width() - width) / 2;
        for ((text, inverted), (width, _)) in parts.iter().zip(sizes) {
            if *inverted {
                self.inverted(canvas, Face::Display, LABEL, x, top, text);
            } else {
                canvas.text(Face::Display, LABEL, x, top, text, self.colours.muted);
            }
            x += width + 2 * GAP;
        }
        height
    }

    fn power_buttons(&mut self, place: &Place, canvas: &mut Canvas<'_>) {
        let mut found = Vec::new();
        let mut right = canvas.width() - MARGIN / 2;
        for power in self.powers.iter().rev() {
            let text = label(*power);
            let (width, height) = canvas.measure(Face::Display, LABEL, &text);
            let area = Rect {
                x: right - width - 2 * GAP,
                y: MARGIN / 2,
                width: width + 2 * GAP,
                height: height + 2 * GAP,
            };
            let pressed = self
                .pressed
                .as_ref()
                .is_some_and(|(at, held)| at == place && held == power);
            let (fill, ink) = if pressed {
                (self.colours.fg, self.colours.bg)
            } else {
                (self.colours.bg, self.colours.fg)
            };
            canvas.rect(area, fill);
            canvas.frame(area, 2, self.colours.fg);
            canvas.text(Face::Display, LABEL, area.x + GAP, area.y + GAP, &text, ink);
            found.push((area, *power));
            right = area.x - GAP;
        }
        self.buttons.insert(place.clone(), found);
    }

    fn paint(&mut self, place: &Place, canvas: &mut Canvas<'_>) {
        canvas.fill(self.colours.bg);
        let rows = self.rows();
        let sizes: Vec<(i32, i32)> = rows
            .iter()
            .map(|row| canvas.measure(row.face, row.size, &row.text))
            .collect();
        let status = self.status();
        let (_, line) = canvas.measure(Face::Display, HEADING, "M");
        let (_, small) = canvas.measure(Face::Body, BODY, "M");
        let (_, tiny) = canvas.measure(Face::Display, LABEL, "M");
        let total = sizes.iter().map(|(_, height)| height + GAP).sum::<i32>()
            + 2 * GAP
            + line
            + 2 * GAP
            + GAP
            + small
            + GAP
            + tiny;
        let mut y = ((canvas.height() - total) / 2).max(GAP);
        for (row, (width, height)) in rows.iter().zip(&sizes) {
            canvas.text(
                row.face,
                row.size,
                (canvas.width() - width) / 2,
                y,
                &row.text,
                row.colour,
            );
            y += height + GAP;
        }
        y += 2 * GAP;
        y += self.field(canvas, y) + GAP;
        if let Some((said, inverted)) = status {
            let (width, height) = canvas.measure(Face::Body, BODY, &said);
            let x = (canvas.width() - width) / 2;
            if inverted {
                self.inverted(canvas, Face::Body, BODY, x, y, &said);
            } else {
                canvas.text(Face::Body, BODY, x, y, &said, self.colours.muted);
            }
            y += height;
        } else {
            y += small;
        }
        y += GAP;
        self.labels(canvas, y);
        let below = self.below();
        let mut bottom = canvas.height() - MARGIN;
        for row in below.iter().rev() {
            let (width, height) = canvas.measure(row.face, row.size, &row.text);
            bottom -= height;
            canvas.text(
                row.face,
                row.size,
                (canvas.width() - width) / 2,
                bottom,
                &row.text,
                row.colour,
            );
            bottom -= GAP / 2;
        }
        self.power_buttons(place, canvas);
    }
}

impl Program for Screen {
    type Message = Message;

    fn draw(&mut self, place: &Place, canvas: &mut Canvas<'_>) {
        self.paint(place, canvas);
    }

    fn start(&mut self, sender: Sender<Message>) -> Act {
        let Some(answer) = self.answer.take() else {
            return Act::QUIT;
        };
        if !listen(answer, sender.clone()) {
            log::error("the lock can't hear its PAM child, so it quits with the session locked");
            return Act::QUIT;
        }
        if self.settings.battery {
            feeds::battery(sender.clone());
        }
        if self.settings.track {
            feeds::track(sender.clone());
        }
        if self.settings.notes != Notes::Hidden {
            feeds::notes(sender.clone(), self.settings.notes, self.started);
        }
        if self.settings.layout {
            feeds::layout(sender.clone());
        }
        if self.settings.power {
            feeds::powers(sender);
        }
        Act::NONE.after(self.time.wait)
    }

    fn input(&mut self, input: &Input) -> Act {
        match input {
            Input::Key(key) => self.key(key),
            Input::Modifiers(held) => {
                let changed = self.caps != held.caps_lock;
                self.caps = held.caps_lock;
                if changed { Act::REDRAW } else { Act::NONE }
            }
            Input::Press { place, x, y, .. } => self.press(place, *x, *y),
            Input::Release { place, x, y, .. } => self.release(place, *x, *y),
            Input::Leave { .. } if self.pressed.take().is_some() => Act::REDRAW,
            _ => Act::NONE,
        }
    }

    fn tick(&mut self) -> Act {
        let time = clock::now();
        let changed = time.clock != self.time.clock || time.date != self.time.date;
        let wait = time.wait;
        self.time = time;
        let act = if changed { Act::REDRAW } else { Act::NONE };
        act.after(wait)
    }

    fn message(&mut self, message: Message) -> Act {
        match message {
            Message::Answer(yes) => return self.answered(yes),
            Message::Gone if self.unlocking => return Act::NONE,
            Message::Gone => {
                log::error("the PAM child ended, so the lock quits with the session locked");
                return Act::QUIT;
            }
            Message::Battery(line) => self.battery = line,
            Message::Track(line) => self.track = line,
            Message::Notes(lines) => self.notes = lines,
            Message::Layout(line) => self.layout = line,
            Message::Powers(found) => self.powers = found,
        }
        Act::REDRAW
    }

    fn locked(&mut self) -> Act {
        if !self.unlocking {
            if let Some(state) = &self.shared.state {
                if let Err(error) = state.take(state::LOCKED) {
                    log::warn(format_args!("the lock's state file: {error}"));
                }
            }
        }
        if let Some(mut ready) = hold(&self.shared.ready).take() {
            if let Err(error) = ready.write_all(b"l") {
                log::warn(format_args!(
                    "the lock can't tell solanum-lock it's locked: {error}"
                ));
            }
        }
        log::info("Sway says the session is locked");
        Act::REDRAW
    }
}

fn serve(wiring: Wiring) -> i32 {
    let Wiring {
        request,
        answer,
        status,
        ready,
        state,
        guard,
    } = wiring;
    clock::start();
    words::start("lock");
    let shared = Arc::new(Shared {
        guard: Mutex::new(Guard {
            status: Some(status),
            unlocked: false,
        }),
        ready: Mutex::new(Some(ready)),
        state,
    });
    let keeper = Arc::clone(&shared);
    if let Err(error) = thread::Builder::new()
        .name(String::from("guard"))
        .spawn(move || keep(guard, keeper))
    {
        log::warn(format_args!("the lock can't watch its guard: {error}"));
    }
    let screen = match Screen::new(Arc::clone(&shared), request, answer) {
        Ok(screen) => screen,
        Err(error) => {
            log::error(format_args!("the lock can't start: {error}"));
            return 1;
        }
    };
    log::info("locking the session");
    match pixels::lock(screen) {
        Ok(()) => {
            let mut kept = hold(&shared.guard);
            kept.unlocked = true;
            if let Some(mut status) = kept.status.take() {
                let _ = status.write_all(b"u");
            }
            log::info("the session is unlocked");
            0
        }
        Err(error) => {
            log::error(format_args!("{error}; the session stays locked"));
            1
        }
    }
}

pub fn run(wiring: Wiring) -> ! {
    std::process::exit(serve(wiring))
}
