use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use solanum_common::bus::logind::Power;
use solanum_common::pixels::{
    self, Act, Canvas, Face, Input, Key, Keysym, Place, Program, Rect, Sender,
};
use solanum_common::theme::{Colour, Theme};
use solanum_common::{log, words};
use zeroize::Zeroize;

use crate::clock::{self, Time};
use crate::feeds::{self, Left, Noted};
use crate::finger::{self, Finger};
use crate::guard;
use crate::keys::{Keys, Stroke};
use crate::pam;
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
const PAUSE: i32 = 66;
const MARGIN: i32 = 44;
const CORNER: i32 = 28;
const APART: i32 = 24;
const REACH: i32 = 28;
const PAD: i32 = 8;
const LEADING: i32 = 4;
const FIELD: i32 = 352;
const MEASURE: i32 = 528;
const DOT: i32 = 8;
const KEY: i32 = 48;
const BETWEEN: i32 = 6;
const ACROSS: i32 = 12;
const DOWN: i32 = 5;
const JOINT: &str = "\u{2069}  ·  \u{2068}";
const NAME: usize = 60;
const LINE: usize = 60;
const SMALLEST: f64 = 0.5;
const PATIENCE: Duration = Duration::from_secs(30);
const SETTLE: Duration = Duration::from_millis(100);
const NEAR: Duration = Duration::from_secs(5);
const THINK: Duration = Duration::from_millis(500);

pub struct Wiring {
    pub request: File,
    pub answer: File,
    pub finger: Option<finger::Ends>,
    pub status: File,
    pub ready: File,
    pub state: Option<State>,
    pub guard: libc::pid_t,
}

pub enum Message {
    Answer(bool),
    Told(String),
    Late(u64),
    Gone,
    Finger(Finger),
    Battery(Option<Left>),
    Track(Option<String>),
    Weather(Option<String>),
    Notes(Noted),
    Layout(Option<String>),
    Powers(Vec<Power>),
    Held,
    Woke,
    Keys,
    Bare(bool),
    Scale(f64),
}

#[derive(Clone, Copy, PartialEq)]
enum Word {
    Layout,
    Power(Power),
    Key(Stroke),
}

struct Guard {
    status: Option<File>,
    unlocked: bool,
}

struct Shared {
    guard: Mutex<Guard>,
    ready: Mutex<Option<File>>,
    state: Option<State>,
    touched: AtomicBool,
}

fn hold<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn parent_gone(pid: libc::pid_t) {
    loop {
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd >= 0 {
            let Ok(fd) = c_int::try_from(fd) else {
                return;
            };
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
        match io::Error::last_os_error().raw_os_error() {
            Some(libc::ENOSYS) => break,
            Some(libc::ESRCH) => return,
            _ => thread::sleep(Duration::from_secs(1)),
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
        if pipe::close_from(guard::READY_FD + 1).is_err() {
            libc::_exit(1);
        }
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
    let mut words: Vec<&CStr> = vec![guard::NAME, guard::WORD];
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
    let mut started = Instant::now();
    loop {
        if ours {
            pipe::reap(guard);
            if let Some(rest) = Duration::from_secs(1).checked_sub(started.elapsed()) {
                thread::sleep(rest);
            }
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
                started = Instant::now();
            }
            Err(error) => {
                drop(kept);
                log::error(format_args!("the lock can't start another guard: {error}"));
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

fn told(answer: &mut File) -> Option<String> {
    let length = pipe::byte(answer)?;
    let mut bytes = vec![0; usize::from(length)];
    answer.read_exact(&mut bytes).ok()?;
    Some(text::line(&String::from_utf8_lossy(&bytes), LINE))
}

fn listen(mut answer: File, sender: Sender<Message>) -> bool {
    let work = move || {
        while let Some(byte) = pipe::byte(&mut answer) {
            let message = if byte == pam::TOLD {
                match told(&mut answer) {
                    Some(line) => Message::Told(line),
                    None => break,
                }
            } else {
                Message::Answer(byte == b'y')
            };
            if !sender.send(message) {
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

fn feel(mut said: File, sender: Sender<Message>) {
    let work = move || {
        while let Some(finger) = Finger::read(&mut said) {
            if !sender.send(Message::Finger(finger)) {
                return;
            }
        }
        sender.send(Message::Finger(Finger::Gone));
    };
    let spawned = thread::Builder::new()
        .name(String::from("finger"))
        .spawn(work);
    if let Err(error) = spawned {
        log::warn(format_args!("a finger can't unlock this time: {error}"));
    }
}

struct Colours {
    bg: Colour,
    fg: Colour,
    muted: Colour,
    shade: Colour,
    panel: Colour,
    line: Colour,
}

struct Row {
    face: Face,
    size: u32,
    text: String,
    part: String,
    colour: Colour,
    above: i32,
}

struct Page {
    rows: Vec<Row>,
    lead: i32,
    said: Vec<String>,
    loud: bool,
    kept: i32,
    under: i32,
    told: Vec<String>,
    asks: bool,
    below: Vec<Row>,
    top: i32,
    over: i32,
}

#[derive(Clone, Copy)]
struct Sizes {
    large: u32,
    small: u32,
    heading: u32,
    label: u32,
    body: u32,
    gap: i32,
    pause: i32,
    margin: i32,
    corner: i32,
    field: i32,
    dot: i32,
    key: i32,
    between: i32,
    apart: i32,
    reach: i32,
    pad: i32,
    leading: i32,
    measure: i32,
}

impl Sizes {
    fn at(fit: f64) -> Sizes {
        let size = |base: u32| ((f64::from(base) * fit).round() as u32).max(1);
        let pixel = |base: u32| {
            let steps = (f64::from(base) * fit / f64::from(LABEL)).round() as u32;
            steps.max(1) * LABEL
        };
        let length = |base: i32| ((f64::from(base) * fit).round() as i32).max(1);
        let grown = |base: i32| length(base).max(base);
        Sizes {
            large: pixel(LARGE),
            small: pixel(SMALL),
            heading: pixel(HEADING),
            label: pixel(LABEL),
            body: size(BODY),
            gap: length(GAP),
            pause: length(PAUSE),
            margin: length(MARGIN),
            corner: length(CORNER),
            field: length(FIELD),
            dot: length(DOT),
            key: length(KEY),
            between: length(BETWEEN),
            apart: grown(APART),
            reach: grown(REACH),
            pad: grown(PAD),
            leading: grown(LEADING),
            measure: grown(MEASURE),
        }
    }
}

fn grid(size: u32) -> i32 {
    (size / LABEL) as i32
}

fn air(size: u32) -> i32 {
    3 * grid(size)
}

fn cut(canvas: &Canvas<'_>, face: Face, size: u32, text: &str, room: i32) -> (String, i32) {
    let mut left = text.chars().count();
    let mut out = text.to_string();
    loop {
        let (width, _) = canvas.measure(face, size, &out);
        if width <= room || left <= 1 {
            return (out, width);
        }
        let less = i64::from(room) * left as i64 / i64::from(width);
        left = usize::try_from(less).unwrap_or(1).clamp(1, left - 1);
        out = text::cut(text, left);
    }
}

fn flow(
    canvas: &Canvas<'_>,
    (face, size): (Face, u32),
    parts: &[&str],
    joint: &str,
    room: i32,
) -> Vec<String> {
    let room = room.max(0);
    let whole = parts.join(joint);
    if canvas.measure(face, size, &whole).0 <= room {
        return vec![whole];
    }
    let parts: Vec<(String, i32)> = parts
        .iter()
        .map(|part| cut(canvas, face, size, part, room))
        .collect();
    let (between, _) = canvas.measure(face, size, joint);
    let fill = |room: i32| {
        let mut lines: Vec<(String, i32)> = Vec::new();
        for (part, width) in &parts {
            match lines.last_mut() {
                Some((line, used)) if *used + between + width <= room => {
                    line.push_str(joint);
                    line.push_str(part);
                    *used += between + width;
                }
                _ => lines.push((part.clone(), *width)),
            }
        }
        lines
    };
    let widest = parts.iter().map(|(_, width)| *width).max().unwrap_or(room);
    let fewest = fill(room).len();
    let (mut less, mut most) = (widest, room);
    while less < most {
        let middle = less + (most - less) / 2;
        if fill(middle).len() > fewest {
            less = middle + 1;
        } else {
            most = middle;
        }
    }
    fill(most).into_iter().map(|(line, _)| line).collect()
}

fn lines(canvas: &Canvas<'_>, (face, size): (Face, u32), text: &str, room: i32) -> Vec<String> {
    let across = |part: &str| canvas.measure(face, size, part).0;
    if across(text) <= room {
        return vec![text.to_string()];
    }
    let room = room + across(" ");
    let spaced = format!("{text} ");
    let parts: Vec<&str> = spaced
        .split_inclusive(' ')
        .flat_map(|word| text::pieces(word, |part| across(part) > room))
        .collect();
    let side = text::side(text);
    flow(canvas, (face, size), &parts, "", room)
        .into_iter()
        .map(|line| format!("{side}{}", line.trim_end()))
        .collect()
}

fn wrapped(canvas: &Canvas<'_>, row: Row, room: i32) -> Vec<Row> {
    let mut part = row.part;
    lines(canvas, (row.face, row.size), &row.text, room)
        .into_iter()
        .enumerate()
        .map(|(at, text)| Row {
            text,
            part: std::mem::take(&mut part),
            above: if at == 0 { row.above } else { 0 },
            ..row
        })
        .collect()
}

pub struct Screen {
    shared: Arc<Shared>,
    settings: Settings,
    colours: Colours,
    scale: f64,
    sizes: Sizes,
    secret: Secret,
    bare: bool,
    request: File,
    answer: Option<File>,
    said: Option<File>,
    near: Option<File>,
    seen: Option<Instant>,
    sender: Option<Sender<Message>>,
    asked: u64,
    started: SystemTime,
    name: String,
    time: Time,
    pending: bool,
    sent: usize,
    next: bool,
    wrong: bool,
    full: bool,
    away: bool,
    leaving: bool,
    told: Vec<String>,
    caps: bool,
    covered: bool,
    unlocking: bool,
    reader: Option<Finger>,
    felt: Option<Finger>,
    battery: Option<Left>,
    track: Option<String>,
    weather: Option<String>,
    notes: Noted,
    layout: Option<String>,
    powers: Vec<Power>,
    buttons: HashMap<Place, Vec<(Rect, Word)>>,
    pointed: Option<(Place, Word)>,
    pressed: Option<(Place, Word)>,
    chosen: Option<usize>,
    sure: Option<(Power, Instant)>,
    held: bool,
    keys: Keys,
}

fn put<T: PartialEq>(held: &mut T, new: T) -> Act {
    if *held == new {
        return Act::NONE;
    }
    *held = new;
    Act::REDRAW
}

fn label(power: Power) -> String {
    match power {
        Power::Suspend => words::t("SLEEP", &[]),
        Power::Restart => words::t("RESTART", &[]),
        _ => words::t("SHUT DOWN", &[]),
    }
}

impl Screen {
    fn new(
        shared: Arc<Shared>,
        request: File,
        answer: File,
        finger: Option<finger::Ends>,
    ) -> io::Result<Screen> {
        let theme = Theme::current();
        let settings = Settings::load();
        let finger = finger.filter(|_| settings.finger);
        let (near, said) = finger.map(|ends| (ends.near, ends.said)).unzip();
        let time = clock::now(settings.half);
        Ok(Screen {
            shared,
            settings,
            colours: Colours {
                bg: theme.colour("bg"),
                fg: theme.colour("fg"),
                muted: theme.colour("fg-2"),
                shade: theme.colour("dim"),
                panel: theme.colour("raise"),
                line: theme.colour("line"),
            },
            scale: 1.0,
            sizes: Sizes::at(1.0),
            secret: Secret::new()?,
            bare: false,
            request,
            answer: Some(answer),
            said,
            near,
            seen: None,
            sender: None,
            asked: 0,
            started: SystemTime::now(),
            name: text::line(&you::called(), NAME),
            time,
            pending: false,
            sent: 0,
            next: false,
            wrong: false,
            full: false,
            away: false,
            leaving: false,
            told: Vec::new(),
            caps: false,
            covered: false,
            unlocking: false,
            reader: None,
            felt: None,
            battery: None,
            track: None,
            weather: None,
            notes: Noted::default(),
            layout: None,
            powers: Vec::new(),
            buttons: HashMap::new(),
            pointed: None,
            pressed: None,
            chosen: None,
            sure: None,
            held: false,
            keys: Keys::default(),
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
            if std::mem::take(&mut self.next) && !self.secret.is_empty() {
                return self.submit();
            }
            return Act::REDRAW;
        }
        self.open("PAM says yes")
    }

    fn finger(&mut self, finger: Finger) -> Act {
        if self.unlocking {
            return Act::NONE;
        }
        match finger {
            Finger::Match if !self.covered || self.reader.is_none() => {
                log::warn("a finger matched with no reader asked, so the match is left out");
                return Act::NONE;
            }
            Finger::Match => {
                self.shared.touched.store(true, Ordering::Relaxed);
                return self.open("fprintd says the finger matches");
            }
            Finger::Ready { .. } => self.reader = Some(finger),
            Finger::Gone => self.reader = None,
            Finger::Wrong | Finger::Again | Finger::Spent => {
                if finger == Finger::Spent {
                    self.reader = None;
                }
                self.wrong = false;
                self.felt = Some(finger);
            }
        }
        Act::REDRAW
    }

    fn look(&mut self) -> Act {
        let time = clock::now(self.settings.half);
        let changed = time.clock != self.time.clock || time.date != self.time.date;
        self.time = time;
        if changed { Act::REDRAW } else { Act::NONE }
    }

    fn near(&mut self) {
        if !self.covered || self.seen.is_some_and(|seen| seen.elapsed() < NEAR) {
            return;
        }
        self.seen = Some(Instant::now());
        if let Some(near) = &mut self.near {
            let told = near.write_all(b"h");
            if told.is_err_and(|error| error.kind() != io::ErrorKind::WouldBlock) {
                self.near = None;
            }
        }
    }

    fn open(&mut self, why: &str) -> Act {
        self.unlocking = true;
        self.secret.wipe();
        if let Some(state) = &self.shared.state {
            if let Err(error) = state.free(state::LOCKED) {
                log::warn(format_args!("the lock's state file: {error}"));
            }
        }
        log::info(format_args!("{why}, so the lock unlocks the session"));
        Act::UNLOCK
    }

    fn submit(&mut self) -> Act {
        let nothing = self.secret.is_empty() && !self.bare;
        if self.pending || self.unlocking || nothing {
            self.next = self.pending;
            return Act::NONE;
        }
        let length = u32::try_from(self.secret.bytes().len()).unwrap_or(u32::MAX);
        let mut sent = self.request.write_all(&length.to_le_bytes());
        if sent.is_ok() {
            sent = self.request.write_all(self.secret.bytes());
        }
        self.sent = self.secret.chars();
        self.secret.wipe();
        self.full = false;
        self.felt = None;
        self.told.clear();
        if let Err(error) = sent {
            log::error(format_args!(
                "the PAM child can't be asked: {error}; the lock quits with the session locked"
            ));
            return Act::QUIT;
        }
        self.pending = true;
        self.wrong = false;
        self.asked += 1;
        self.wait(self.asked);
        Act::REDRAW
    }

    fn wait(&self, asked: u64) {
        let Some(sender) = self.sender.clone() else {
            return;
        };
        let spawned = thread::Builder::new()
            .name(String::from("patience"))
            .spawn(move || {
                thread::sleep(PATIENCE);
                sender.send(Message::Late(asked));
            });
        if let Err(error) = spawned {
            log::warn(format_args!("the lock can't time PAM's answer: {error}"));
        }
    }

    fn key(&mut self, key: &Key) -> Act {
        self.caps = key.modifiers.caps_lock;
        let sym = key.sym;
        if sym.is_modifier_key() || (key.repeat && self.chosen.is_some()) {
            return Act::REDRAW;
        }
        let asked = std::mem::take(&mut self.held) || self.sure.is_some();
        if let Some(act) = self.choose(sym) {
            return act;
        }
        if sym == Keysym::Return || sym == Keysym::KP_Enter || sym == Keysym::ISO_Enter {
            let act = self.submit();
            return Act {
                redraw: act.redraw || asked,
                ..act
            };
        }
        if self.unlocking {
            return Act::NONE;
        }
        self.edited();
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
        self.push(text);
        Act::REDRAW
    }

    fn edited(&mut self) {
        self.next = false;
        self.wrong = false;
        self.felt = None;
    }

    fn push(&mut self, text: &str) {
        if !self.secret.push(text) || self.secret.is_full() {
            self.full = true;
        }
    }

    fn strike(&mut self, stroke: Stroke) -> Act {
        if self.unlocking {
            return Act::NONE;
        }
        self.sure = None;
        self.chosen = None;
        match stroke {
            Stroke::Shift => self.keys.shift(),
            Stroke::Signs => self.keys.turn(),
            Stroke::Enter => {
                let act = self.submit();
                return Act {
                    redraw: true,
                    ..act
                };
            }
            Stroke::Delete => {
                self.edited();
                self.secret.pop();
                self.full = false;
            }
            Stroke::Letter(letter) => {
                self.edited();
                let mut room = [0; 4];
                let typed = self.keys.typed(letter);
                self.push(typed.encode_utf8(&mut room));
                room.zeroize();
            }
        }
        Act::REDRAW
    }

    fn choose(&mut self, sym: Keysym) -> Option<Act> {
        let asked = self.sure.take();
        if self.chosen.is_none() && !self.secret.is_empty() {
            return None;
        }
        let last = self.powers.len().checked_sub(1)?;
        let chosen = self.chosen.map(|at| at.min(last));
        let next = match (sym, chosen) {
            (Keysym::Tab, None) => Some(0),
            (Keysym::Tab, Some(at)) => (at < last).then_some(at + 1),
            (Keysym::ISO_Left_Tab, None) => Some(last),
            (Keysym::ISO_Left_Tab, Some(at)) => at.checked_sub(1),
            (Keysym::Left, Some(at)) => Some(at.saturating_sub(1)),
            (Keysym::Right, Some(at)) => Some((at + 1).min(last)),
            (Keysym::Escape, Some(_)) => None,
            (Keysym::Return | Keysym::KP_Enter | Keysym::ISO_Enter | Keysym::space, Some(at)) => {
                self.sure = asked;
                (!self.ask(self.powers[at])).then_some(at)
            }
            _ => {
                self.chosen = None;
                return None;
            }
        };
        self.chosen = next;
        Some(Act::REDRAW)
    }

    fn hasty(&self, power: Power) -> bool {
        self.sure
            .is_some_and(|(asked, since)| asked == power && since.elapsed() < THINK)
    }

    fn ask(&mut self, power: Power) -> bool {
        if self.hasty(power) {
            return false;
        }
        let asked = self.sure.take().map(|(asked, _)| asked);
        if power != Power::Suspend && asked != Some(power) {
            self.sure = Some((power, Instant::now()));
            return false;
        }
        log::info(format_args!("asking logind to {power:?}"));
        if let Some(sender) = self.sender.clone() {
            feeds::power(sender, power);
        }
        true
    }

    fn button(&self, place: &Place, x: f64, y: f64) -> Option<Word> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        self.buttons
            .get(place)?
            .iter()
            .find(|(area, _)| area.contains(x, y))
            .map(|(_, word)| *word)
    }

    fn point(&mut self, place: &Place, x: f64, y: f64) -> Act {
        let pointed = self.button(place, x, y).map(|word| (place.clone(), word));
        if pointed == self.pointed {
            return Act::NONE;
        }
        self.pointed = pointed;
        Act::REDRAW
    }

    fn leave(&mut self) -> Act {
        let pointed = self.pointed.take().is_some();
        let pressed = self.pressed.take().is_some();
        if pointed || pressed {
            Act::REDRAW
        } else {
            Act::NONE
        }
    }

    fn press(&mut self, place: &Place, x: f64, y: f64) -> Act {
        let word = self.button(place, x, y);
        if word.is_some_and(|word| matches!(word, Word::Power(power) if self.hasty(power))) {
            return Act::NONE;
        }
        self.pressed = word.map(|word| (place.clone(), word));
        let held = std::mem::take(&mut self.held);
        let aside = self.pressed.is_none() && self.sure.take().is_some() || held;
        if self.pressed.is_some() || aside {
            Act::REDRAW
        } else {
            Act::NONE
        }
    }

    fn release(&mut self, place: &Place, x: f64, y: f64) -> Act {
        let Some((at, word)) = self.pressed.take() else {
            return Act::NONE;
        };
        if at == *place && self.button(place, x, y) == Some(word) {
            match word {
                Word::Layout => feeds::next_layout(),
                Word::Power(power) => {
                    self.ask(power);
                }
                Word::Key(stroke) => return self.strike(stroke),
            }
        }
        Act::REDRAW
    }

    fn prompt(&self) -> String {
        let Some(Finger::Ready { swipe, which }) = self.reader else {
            return words::t("Type your password, then press Enter", &[]);
        };
        let prompt = if swipe {
            words::t("Type your password, or swipe your finger", &[])
        } else {
            words::t("Type your password, or touch the fingerprint reader", &[])
        };
        match finger::label(which) {
            Some(label) => format!("{prompt} ({label})"),
            None => prompt,
        }
    }

    fn blamed(&self) -> bool {
        let caps = self.settings.caps_lock && self.caps;
        caps && self.wrong && !self.pending && !self.away && !self.held
    }

    fn status(&self) -> Option<(String, bool)> {
        if self.away {
            return Some((words::t("Another window has the keyboard", &[]), true));
        }
        if let Some((power, _)) = self.sure {
            let words = match power {
                Power::Restart => "Press it again to restart",
                _ => "Press it again to shut down",
            };
            return Some((words::t(words, &[]), true));
        }
        if self.held {
            let said = "An update or a backup may still be running, or somebody else is logged in";
            return Some((words::t(said, &[]), true));
        }
        if self.pending {
            return Some((words::t("Checking…", &[]), false));
        }
        if self.blamed() {
            let said = "That password isn't right. Caps Lock is on";
            return Some((words::t(said, &[]), true));
        }
        if self.wrong {
            return Some((words::t("That password isn't right", &[]), true));
        }
        match self.felt {
            Some(Finger::Wrong) => {
                return Some((words::t("That finger didn't match", &[]), true));
            }
            Some(Finger::Again) => {
                return Some((words::t("That didn't read. Try again", &[]), false));
            }
            Some(Finger::Spent) => {
                let said = words::t("Too many wrong fingers. Type your password", &[]);
                return Some((said, true));
            }
            _ => {}
        }
        if self.chosen.is_some() {
            let said = "Enter to press  ·  Left and Right to move  ·  Esc for the password";
            return Some((words::t(said, &[]), false));
        }
        if !self.settings.dots {
            return Some((self.prompt(), false));
        }
        if self.full {
            return Some((
                words::t("No more characters fit. Press Esc to start again", &[]),
                false,
            ));
        }
        if self.secret.is_empty() {
            return Some((self.prompt(), false));
        }
        None
    }

    fn rows(&self, canvas: &Canvas<'_>) -> (Vec<Row>, i32) {
        let sizes = self.sizes;
        let row = |face, size, text: &String, colour, above| Row {
            face,
            size,
            text: text.clone(),
            part: String::new(),
            colour,
            above,
        };
        let (fg, muted) = (self.colours.fg, self.colours.muted);
        let mut rows = Vec::new();
        let clock = match self.settings.clock {
            Clock::Large => Some(sizes.large),
            Clock::Small => Some(sizes.small),
            Clock::Hidden => None,
        };
        if let Some(size) = clock.filter(|_| !self.time.clock.is_empty()) {
            rows.push(Row {
                part: self.time.part.clone(),
                ..row(Face::Display, size, &self.time.clock, fg, 0)
            });
        }
        if self.settings.date && !self.time.date.is_empty() {
            rows.push(row(Face::Display, sizes.heading, &self.time.date, muted, 0));
        }
        let mut lead = if rows.is_empty() { 0 } else { sizes.pause };
        if self.settings.name && !self.name.is_empty() {
            rows.push(row(Face::Display, sizes.heading, &self.name, fg, lead));
            lead = sizes.gap;
        }
        let message = &self.settings.message;
        if !message.is_empty() {
            rows.push(row(Face::Body, sizes.body, message, muted, lead));
            lead = sizes.gap;
        }
        let wide = sizes.measure.min(canvas.width() - 2 * sizes.corner);
        let rows = rows.into_iter().flat_map(|row| wrapped(canvas, row, wide));
        (rows.collect(), lead)
    }

    fn below(&self, canvas: &Canvas<'_>) -> Vec<Row> {
        let sizes = self.sizes;
        let wide = canvas.width() - 2 * sizes.corner;
        let row = |text: String, above| Row {
            face: Face::Body,
            size: sizes.body,
            text,
            part: String::new(),
            colour: self.colours.muted,
            above,
        };
        let mut rows: Vec<Row> = self
            .notes
            .lines
            .iter()
            .flat_map(|note| wrapped(canvas, row(note.clone(), sizes.leading), wide))
            .collect();
        let line = |low: bool| {
            let left = self.battery.as_ref().filter(|left| left.low == low);
            left.map(|left| &left.line)
        };
        let warned = line(true).is_some();
        if let Some(low) = line(true) {
            let low = Row {
                colour: self.colours.fg,
                ..row(low.clone(), sizes.gap)
            };
            rows.extend(wrapped(canvas, low, wide));
        }
        let parts: Vec<&str> = [&self.notes.count, &self.track, &self.weather]
            .into_iter()
            .flatten()
            .chain(line(false))
            .map(String::as_str)
            .filter(|part| !part.is_empty())
            .collect();
        if !parts.is_empty() {
            let side = text::side(&self.prompt());
            let lines = flow(canvas, (Face::Body, sizes.body), &parts, JOINT, wide);
            for (at, line) in lines.into_iter().enumerate() {
                let line = format!("{side}{}", text::apart(&line));
                let first = at == 0 && !warned;
                rows.push(row(line, if first { sizes.gap } else { sizes.leading }));
            }
        }
        if let Some(first) = rows.first_mut() {
            first.above = sizes.gap;
        }
        rows
    }

    fn reach(&self, canvas: &Canvas<'_>) -> (i32, i32) {
        let (_, line) = canvas.measure(Face::Display, self.sizes.label, "M");
        let high = self.sizes.reach.max(line);
        let top = self.sizes.corner - air(self.sizes.label) - (high - line) / 2;
        (top, high)
    }

    fn ceiling(&self, canvas: &Canvas<'_>) -> i32 {
        if self.powers.is_empty() {
            return self.sizes.corner;
        }
        let (top, high) = self.reach(canvas);
        top + high + self.sizes.gap
    }

    fn board(&self, canvas: &Canvas<'_>) -> (i32, i32, i32, i32) {
        if !self.keys.shown {
            return (0, 0, 0, 0);
        }
        let sizes = self.sizes;
        let whole = ACROSS * KEY + (ACROSS + 1) * BETWEEN;
        let fits = (canvas.width() - 2 * sizes.pad) * KEY / whole;
        let key = sizes.key.min(fits).max(1);
        let between = sizes.between.min(key);
        let width = ACROSS * key + (ACROSS + 1) * between;
        let height = DOWN * key + (DOWN + 1) * between;
        (key, between, width, height + sizes.gap)
    }

    fn tall(&self, canvas: &Canvas<'_>) -> i32 {
        canvas.measure(Face::Display, self.sizes.heading, "M").1 + 2 * self.sizes.gap
    }

    fn page(&self, canvas: &Canvas<'_>) -> Page {
        let sizes = self.sizes;
        let wide = canvas.width() - 2 * sizes.corner;
        let (_, line) = canvas.measure(Face::Body, sizes.body, "M");
        let (_, label) = canvas.measure(Face::Display, sizes.label, "M");
        let lines = |text: &str| lines(canvas, (Face::Body, sizes.body), text, wide);
        let high = |rows: &[Row]| -> i32 {
            rows.iter()
                .map(|row| row.above + canvas.measure(row.face, row.size, &row.text).1)
                .sum()
        };
        let count = |lines: &[String]| i32::try_from(lines.len()).unwrap_or(0) * line;
        let (rows, lead) = self.rows(canvas);
        let below = self.below(canvas);
        let (said, loud) = self.status().unwrap_or_default();
        let said = lines(&said);
        let lost = lines(&words::t("What isn't saved is lost", &[]));
        let mut told: Vec<String> = self.told.iter().flat_map(|told| lines(told)).collect();
        let kept = count(&lines(&self.prompt()));
        let block = high(&rows) + lead + self.tall(canvas) + sizes.gap + kept;
        let mut under = if loud && !told.is_empty() {
            sizes.leading
        } else {
            0
        };
        let last = (sizes.gap + label).max(sizes.leading + count(&lost));
        let more = (count(&said) - kept).max(0) + under + count(&told) + last;
        let asks = self.sure.is_some() && !self.away;
        if asks {
            under = sizes.leading;
            told.splice(..0, lost);
        }
        let ceiling = self.ceiling(canvas);
        let (_, _, _, board) = self.board(canvas);
        let floor = canvas.height() - sizes.margin - high(&below) - board - more;
        let above = rows
            .first()
            .filter(|row| row.face == Face::Display)
            .map_or(0, |row| air(row.size));
        let edges = if self.keys.shown {
            ceiling + floor
        } else {
            canvas.height()
        };
        let middle = (edges - block - above) / 2;
        Page {
            rows,
            lead,
            said,
            loud,
            kept,
            under,
            told,
            asks,
            below,
            top: middle.min(floor - block).max(ceiling),
            over: ceiling + block - floor,
        }
    }

    fn fit(&mut self, canvas: &Canvas<'_>) -> Page {
        let room = f64::from(canvas.height());
        let mut fit = self.scale;
        loop {
            self.sizes = Sizes::at(fit);
            let mut page = self.page(canvas);
            if page.over > 0 {
                self.sizes.pause = (self.sizes.pause - page.over).max(self.sizes.pause / 2);
                page = self.page(canvas);
            }
            if page.over <= 0 || fit <= SMALLEST {
                return page;
            }
            fit = (fit * room / (room + f64::from(page.over)) * 0.97).max(SMALLEST);
        }
    }

    fn inverted(&self, canvas: &mut Canvas<'_>, face: Face, size: u32, x: i32, y: i32, text: &str) {
        let (width, height) = canvas.measure(face, size, text);
        let area = Rect {
            x: x - self.sizes.pad,
            y,
            width: width + 2 * self.sizes.pad,
            height,
        };
        canvas.rect(area, self.colours.fg);
        canvas.text(face, size, x, y, text, self.colours.bg);
    }

    fn field(&self, canvas: &mut Canvas<'_>, top: i32) -> i32 {
        let sizes = self.sizes;
        let height = self.tall(canvas);
        let width = sizes.field.min(canvas.width() - 2 * sizes.gap);
        let area = Rect {
            x: (canvas.width() - width) / 2,
            y: top,
            width,
            height,
        };
        if self.chosen.is_some() {
            canvas.frame(area, 1, self.colours.muted);
        } else {
            canvas.frame(area, 2, self.colours.fg);
        }
        let room = usize::try_from((width - 2 * sizes.gap) / (2 * sizes.dot)).unwrap_or(0);
        let (count, colour) = if self.pending && self.secret.is_empty() {
            (self.sent, self.colours.muted)
        } else {
            (self.secret.chars(), self.colours.fg)
        };
        let count = if self.settings.dots { count } else { 0 };
        let over = count > room;
        let start = area.x + sizes.gap;
        let middle = top + (height - sizes.dot) / 2;
        let mut square = |x: i32, side: i32, colour: Colour| {
            let area = Rect {
                x,
                y: middle + (sizes.dot - side) / 2,
                width: side,
                height: side,
            };
            canvas.rect(area, colour);
        };
        let aside = if over && count % 2 == 1 { sizes.dot } else { 0 };
        for index in usize::from(over)..count.min(room) {
            let at = 2 * sizes.dot * i32::try_from(index).unwrap_or(0);
            square(start + aside + at, sizes.dot, colour);
        }
        if over {
            let small = (sizes.dot / 4).max(1);
            for at in 0..3 {
                square(start + at * 3 * small / 2, small, self.colours.muted);
            }
        }
        height
    }

    fn say(&self, canvas: &mut Canvas<'_>, top: i32, text: &str, loud: bool) -> i32 {
        let size = self.sizes.body;
        let (width, height) = canvas.measure(Face::Body, size, text);
        let x = (canvas.width() - width) / 2;
        if loud {
            self.inverted(canvas, Face::Body, size, x, top, text);
        } else {
            canvas.text(Face::Body, size, x, top, text, self.colours.muted);
        }
        height
    }

    fn inks(&self, place: &Place, word: Word, chosen: bool) -> (Colour, Colour) {
        let here = |held: &Option<(Place, Word)>| {
            held.as_ref()
                .is_some_and(|(at, held)| at == place && *held == word)
        };
        if chosen || here(&self.pressed) {
            (self.colours.fg, self.colours.bg)
        } else if here(&self.pointed) {
            (self.colours.shade, self.colours.fg)
        } else {
            (self.colours.bg, self.colours.muted)
        }
    }

    fn labels(&mut self, place: &Place, canvas: &mut Canvas<'_>, top: i32) {
        let sizes = self.sizes;
        let mut parts: Vec<(String, bool)> = Vec::new();
        if self.settings.layout {
            if let Some(layout) = &self.layout {
                parts.push((layout.to_uppercase(), false));
            }
        }
        if self.settings.caps_lock && self.caps && !self.blamed() {
            parts.push((words::t("CAPS LOCK", &[]), true));
        }
        let measured: Vec<i32> = parts
            .iter()
            .map(|(text, _)| canvas.measure(Face::Display, sizes.label, text).0)
            .collect();
        let width = measured
            .iter()
            .map(|width| width + 2 * sizes.gap)
            .sum::<i32>()
            - 2 * sizes.gap;
        let mut x = (canvas.width() - width) / 2;
        for ((text, inverted), width) in parts.iter().zip(measured) {
            if *inverted {
                self.inverted(canvas, Face::Display, sizes.label, x, top, text);
            } else {
                let area = Rect {
                    x: x - self.sizes.pad,
                    y: top,
                    width: width + 2 * self.sizes.pad,
                    height: canvas.measure(Face::Display, sizes.label, text).1,
                };
                let (ground, ink) = self.inks(place, Word::Layout, false);
                canvas.rect(area, ground);
                canvas.text(Face::Display, sizes.label, x, top, text, ink);
                let words = self.buttons.entry(place.clone()).or_default();
                words.push((area, Word::Layout));
            }
            x += width + 2 * sizes.gap;
        }
    }

    fn draw_keys(&mut self, place: &Place, canvas: &mut Canvas<'_>, bottom: i32) {
        let (key, between, width, tall) = self.board(canvas);
        if tall == 0 {
            return;
        }
        let high = tall - self.sizes.gap;
        let area = Rect {
            x: (canvas.width() - width) / 2,
            y: bottom - high,
            width,
            height: high,
        };
        canvas.rect(area, self.colours.bg);
        canvas.frame(area, 1, self.colours.line);
        let mut top = area.y + between;
        for row in self.keys.rows() {
            let wide = |span: i32| span * key + (span - 1) * between;
            let whole: i32 = row.iter().map(|cap| wide(cap.span) + between).sum();
            let mut left = (canvas.width() - whole + between) / 2;
            for cap in row {
                let area = Rect {
                    x: left,
                    y: top,
                    width: wide(cap.span),
                    height: key,
                };
                let word = Word::Key(cap.stroke);
                let (ground, ink) = match self.inks(place, word, cap.lit) {
                    (ground, _) if ground == self.colours.bg => {
                        (self.colours.panel, self.colours.fg)
                    }
                    inks => inks,
                };
                canvas.rect(area, ground);
                canvas.frame(area, 1, self.colours.line);
                let size = if cap.span == 1 {
                    self.sizes.heading
                } else {
                    self.sizes.label
                };
                let (wide, line) = canvas.measure(Face::Display, size, &cap.label);
                let x = area.x + (area.width - wide) / 2;
                let y = area.y + (area.height - line) / 2;
                canvas.text(Face::Display, size, x, y, &cap.label, ink);
                let words = self.buttons.entry(place.clone()).or_default();
                words.push((area, word));
                left += area.width + between;
            }
            top += key + between;
        }
    }

    fn power_buttons(&mut self, place: &Place, canvas: &mut Canvas<'_>) {
        let size = self.sizes.label;
        let (top, high) = self.reach(canvas);
        let mut right = canvas.width() - self.sizes.corner + grid(size);
        for (at, power) in self.powers.iter().enumerate().rev() {
            let text = label(*power);
            let (width, line) = canvas.measure(Face::Display, size, &text);
            let area = Rect {
                x: right - width - self.sizes.pad,
                y: top,
                width: width + 2 * self.sizes.pad,
                height: high,
            };
            let word = Word::Power(*power);
            let (ground, ink) = self.inks(place, word, self.chosen == Some(at));
            canvas.rect(area, ground);
            let y = top + (high - line) / 2;
            canvas.text(Face::Display, size, area.x + self.sizes.pad, y, &text, ink);
            let words = self.buttons.entry(place.clone()).or_default();
            words.push((area, word));
            right -= width + self.sizes.apart;
        }
        let typed = self.settings.dots && self.chosen.is_none() && !self.secret.is_empty();
        if !self.powers.is_empty() && !typed {
            self.tab_cap(canvas, right + self.sizes.apart, top + high / 2);
        }
    }

    fn tab_cap(&self, canvas: &mut Canvas<'_>, first: i32, middle: i32) {
        let (size, pad) = (self.sizes.label, self.sizes.leading);
        let text = words::t("TAB", &[]);
        let (width, line) = canvas.measure(Face::Display, size, &text);
        let high = (5 * pad).max(line);
        let apart = self.sizes.apart;
        let area = Rect {
            x: first - apart - width - 2 * pad,
            y: middle - high / 2,
            width: width + 2 * pad,
            height: high,
        };
        if area.x < pad {
            return;
        }
        canvas.frame(area, 1, self.colours.muted);
        let between = Rect {
            x: first - apart / 2,
            width: 1,
            ..area
        };
        canvas.rect(between, self.colours.muted);
        let y = middle - line / 2;
        canvas.text(Face::Display, size, area.x + pad, y, &text, self.colours.fg);
    }

    fn paint(&mut self, place: &Place, canvas: &mut Canvas<'_>) {
        canvas.fill(self.colours.bg);
        self.buttons.remove(place);
        let page = self.fit(canvas);
        let gap = self.sizes.gap;
        let (small, muted) = (self.sizes.heading, self.colours.muted);
        let middle = |canvas: &mut Canvas<'_>, row: &Row, y: i32| {
            let (width, height) = canvas.measure(row.face, row.size, &row.text);
            let more = match row.part.as_str() {
                "" => 0,
                part => gap + canvas.measure(row.face, small, part).0,
            };
            let x = (canvas.width() - width - more) / 2;
            canvas.text(row.face, row.size, x, y, &row.text, row.colour);
            if more > 0 {
                let base = y + (row.size - small) as i32;
                canvas.text(row.face, small, x + width + gap, base, &row.part, muted);
            }
            height
        };
        let mut y = page.top;
        for row in &page.rows {
            y += row.above;
            y += middle(canvas, row, y);
        }
        y += page.lead;
        y += self.field(canvas, y) + gap;
        let kept = y + page.kept;
        for said in &page.said {
            y += self.say(canvas, y, said, page.loud);
        }
        y = y.max(kept) + page.under;
        for told in &page.told {
            y += self.say(canvas, y, told, false);
        }
        if !page.asks {
            self.labels(place, canvas, y + gap);
        }
        let mut bottom = canvas.height() - self.sizes.margin;
        for row in page.below.iter().rev() {
            bottom -= canvas.measure(row.face, row.size, &row.text).1;
            middle(canvas, row, bottom);
            bottom -= row.above;
        }
        self.draw_keys(place, canvas, bottom);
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
        self.sender = Some(sender.clone());
        if !listen(answer, sender.clone()) {
            log::error("the lock can't hear its PAM child, so it quits with the session locked");
            return Act::QUIT;
        }
        if let Some(said) = self.said.take() {
            feel(said, sender.clone());
        }
        feeds::password(sender.clone());
        feeds::scale(sender.clone());
        feeds::keys(sender.clone());
        feeds::waking(sender.clone(), self.settings.weather);
        if self.settings.battery {
            feeds::battery(sender.clone());
        }
        if self.settings.track {
            feeds::track(sender.clone());
        }
        if self.settings.weather {
            feeds::weather(sender.clone());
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
        self.near();
        match input {
            Input::Key(key) => {
                self.leaving = false;
                let back = std::mem::take(&mut self.away);
                let act = self.key(key);
                Act {
                    redraw: act.redraw || back,
                    ..act
                }
            }
            Input::Modifiers(held) => {
                let changed = self.caps != held.caps_lock;
                self.caps = held.caps_lock;
                if changed { Act::REDRAW } else { Act::NONE }
            }
            Input::Enter { place, x, y } | Input::Motion { place, x, y } => {
                self.point(place, *x, *y)
            }
            Input::Press { place, x, y, .. } => self.press(place, *x, *y),
            Input::Release { place, x, y, .. } => self.release(place, *x, *y),
            Input::Leave { .. } => self.leave(),
            Input::Scroll { .. } => Act::NONE,
        }
    }

    fn focus(&mut self, _place: &Place, focused: bool) -> Act {
        if !focused {
            self.leaving = true;
            return Act::NONE.after(SETTLE);
        }
        self.leaving = false;
        if std::mem::take(&mut self.away) {
            Act::REDRAW
        } else {
            Act::NONE
        }
    }

    fn tick(&mut self) -> Act {
        let left = std::mem::take(&mut self.leaving);
        if left {
            if !self.away {
                log::warn("another window has the keyboard, so the lock wipes what was typed");
            }
            self.away = true;
            self.secret.wipe();
            self.full = false;
        }
        let act = self.look();
        let act = if left { Act::REDRAW } else { act };
        act.after(self.time.wait)
    }

    fn message(&mut self, message: Message) -> Act {
        match message {
            Message::Answer(yes) => self.answered(yes),
            Message::Finger(finger) => self.finger(finger),
            Message::Told(line) => {
                if !self.pending || line.is_empty() || self.told.len() >= pam::MESSAGES {
                    return Act::NONE;
                }
                self.told.push(line);
                Act::REDRAW
            }
            Message::Late(asked) if self.pending && asked == self.asked => {
                log::error(format_args!(
                    "PAM didn't answer in {} s, so the lock quits with the session locked",
                    PATIENCE.as_secs()
                ));
                Act::QUIT
            }
            Message::Late(_) => Act::NONE,
            Message::Gone if self.unlocking => Act::NONE,
            Message::Gone => {
                log::error("the PAM child ended, so the lock quits with the session locked");
                Act::QUIT
            }
            Message::Battery(line) => put(&mut self.battery, line),
            Message::Track(line) => put(&mut self.track, line),
            Message::Weather(line) => put(&mut self.weather, line),
            Message::Notes(notes) => put(&mut self.notes, notes),
            Message::Layout(line) => put(&mut self.layout, line),
            Message::Powers(found) => {
                if self.powers != found {
                    self.chosen = None;
                    self.sure = None;
                }
                put(&mut self.powers, found)
            }
            Message::Scale(scale) => put(&mut self.scale, scale),
            Message::Held => put(&mut self.held, true),
            Message::Woke => self.look(),
            Message::Keys => put(&mut self.keys.shown, true),
            Message::Bare(bare) => {
                self.bare = bare;
                Act::NONE
            }
        }
    }

    fn locked(&mut self) -> Act {
        self.covered = true;
        self.near();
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
        finger,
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
        touched: AtomicBool::new(false),
    });
    let keeper = Arc::clone(&shared);
    if let Err(error) = thread::Builder::new()
        .name(String::from("guard"))
        .spawn(move || keep(guard, keeper))
    {
        log::warn(format_args!("the lock can't watch its guard: {error}"));
    }
    let screen = match Screen::new(Arc::clone(&shared), request, answer, finger) {
        Ok(screen) => screen,
        Err(error) => {
            log::error(format_args!("the lock can't start: {error}"));
            return 1;
        }
    };
    log::info("locking the session");
    match pixels::lock(screen) {
        Ok(()) => {
            if let Some(state) = &shared.state {
                if let Err(error) = state.free(state::RUNNING) {
                    log::warn(format_args!("the lock's state file: {error}"));
                }
            }
            let mut kept = hold(&shared.guard);
            kept.unlocked = true;
            if let Some(mut status) = kept.status.take() {
                let _ = status.write_all(b"u");
            }
            drop(kept);
            if shared.touched.load(Ordering::Relaxed) {
                feeds::screens_on();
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
