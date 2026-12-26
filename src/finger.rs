use std::ffi::{CStr, c_int};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use solanum_common::bus::zbus::message::Sequence;
use solanum_common::bus::zbus::zvariant::OwnedObjectPath;
use solanum_common::bus::{Bus, Signal, Watch, zbus};
use solanum_common::words;

use crate::pipe::{self, Forked};

const NAME: &CStr = c"lock-finger";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
const FPRINT: &str = "net.reactivated.Fprint";
const MANAGER_PATH: &str = "/net/reactivated/Fprint/Manager";
const MANAGER: &str = "net.reactivated.Fprint.Manager";
const DEVICE: &str = "net.reactivated.Fprint.Device";
const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const SESSION: &str = "org.freedesktop.login1.Session";
const ROOT: u32 = 0;
const YOU: &str = "";
const ANY: &str = "any";
const TRIES: u32 = 5;
const SETTLE: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(10);
const STAY: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_secs(5);
const FIRST: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(60);
const QUIET: Duration = Duration::from_secs(60 * 60);
const SLEPT: Duration = Duration::from_secs(1);
const FINGERS: [(&str, &str); 10] = [
    ("right-index-finger", "right index finger"),
    ("left-index-finger", "left index finger"),
    ("right-thumb", "right thumb"),
    ("left-thumb", "left thumb"),
    ("right-middle-finger", "right middle finger"),
    ("left-middle-finger", "left middle finger"),
    ("right-ring-finger", "right ring finger"),
    ("left-ring-finger", "left ring finger"),
    ("right-little-finger", "right little finger"),
    ("left-little-finger", "left little finger"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finger {
    Ready { swipe: bool, which: u8 },
    Gone,
    Wrong,
    Again,
    Spent,
    Match,
}

pub struct Ends {
    pub near: File,
    pub said: File,
}

enum Event {
    Here,
    Logind,
    Reader(Signal),
    Lost,
}

enum Trouble {
    Never,
    Later,
}

enum State {
    Still,
    Reading(Sequence),
    Ended,
    Owed,
}

struct Held {
    owner: String,
    path: String,
    swipe: bool,
    several: bool,
    which: u8,
    state: State,
    slept: Duration,
}

struct Watcher {
    said: File,
    told: Finger,
    fprint: Bus,
    logind: Bus,
    held: Option<Held>,
    asleep: bool,
    active: bool,
    here: Instant,
    again: Instant,
    pause: Duration,
    wrong: u32,
}

impl Finger {
    fn frame(self) -> [u8; 2] {
        match self {
            Finger::Ready {
                swipe: false,
                which,
            } => [b't', which],
            Finger::Ready { swipe: true, which } => [b's', which],
            Finger::Gone => [b'g', 0],
            Finger::Wrong => [b'n', 0],
            Finger::Again => [b'a', 0],
            Finger::Spent => [b'x', 0],
            Finger::Match => [b'y', 0],
        }
    }

    pub fn read(from: &mut File) -> Option<Finger> {
        let mut frame = [0; 2];
        from.read_exact(&mut frame).ok()?;
        match frame {
            [b't', which] => Some(Finger::Ready {
                swipe: false,
                which,
            }),
            [b's', which] => Some(Finger::Ready { swipe: true, which }),
            [b'g', 0] => Some(Finger::Gone),
            [b'n', 0] => Some(Finger::Wrong),
            [b'a', 0] => Some(Finger::Again),
            [b'x', 0] => Some(Finger::Spent),
            [b'y', 0] => Some(Finger::Match),
            _ => None,
        }
    }
}

fn number(name: &str) -> u8 {
    FINGERS
        .iter()
        .position(|(finger, _)| *finger == name)
        .and_then(|at| u8::try_from(at + 1).ok())
        .unwrap_or(0)
}

pub fn label(which: u8) -> Option<String> {
    let (_, label) = FINGERS.get(usize::from(which).checked_sub(1)?)?;
    Some(words::t(label, &[]))
}

pub fn start() -> io::Result<(libc::pid_t, Ends)> {
    let (heard, near) = pipe::pipe()?;
    let (said, saying) = pipe::pipe()?;
    if unsafe { libc::fcntl(near.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    match pipe::fork()? {
        Forked::Child => std::process::exit(serve(heard, saying)),
        Forked::Parent(pid) => Ok((pid, Ends { near, said })),
    }
}

fn failed(why: impl std::fmt::Display) -> c_int {
    let said = format!("solanum-lock: a finger can't unlock here: {why}\n");
    let _ = io::stderr().write_all(said.as_bytes());
    1
}

fn clock(which: libc::clockid_t) -> Duration {
    let mut at = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(which, &mut at) };
    let seconds = u64::try_from(at.tv_sec).unwrap_or(0);
    Duration::new(seconds, u32::try_from(at.tv_nsec).unwrap_or(0))
}

fn slept() -> Duration {
    clock(libc::CLOCK_BOOTTIME).saturating_sub(clock(libc::CLOCK_MONOTONIC))
}

fn leave() -> ! {
    unsafe { libc::_exit(0) }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new()
        .name(name.to_string())
        .spawn(work)
        .map(|_| ())
}

fn serve(heard: File, said: File) -> c_int {
    unsafe { libc::prctl(libc::PR_SET_NAME, NAME.as_ptr()) };
    let (mut heard, said) = match pipe::apart(heard, said) {
        Ok(ends) => ends,
        Err(error) => return failed(error),
    };
    if pipe::byte(&mut heard).is_none() {
        return 0;
    }
    let (sender, events) = mpsc::channel();
    let here = sender.clone();
    let listening = spawn("here", move || {
        while pipe::byte(&mut heard).is_some() {
            let _ = here.send(Event::Here);
        }
        leave();
    });
    if let Err(error) = listening {
        return failed(error);
    }
    match Watcher::new(said, &sender) {
        Ok(watcher) => watcher.run(&events),
        Err(error) => failed(error),
    }
}

fn follow(mut watch: Watch, events: Sender<Event>, event: fn(Signal) -> Event) -> io::Result<()> {
    spawn("bus", move || {
        loop {
            match watch.wait(QUIET) {
                Ok(Some(signal)) => {
                    let _ = events.send(event(signal));
                }
                Ok(None) => {}
                Err(_) => {
                    let _ = events.send(Event::Lost);
                    return;
                }
            }
        }
    })
}

fn watched(bus: &Bus, service: &str) -> io::Result<Watch> {
    let watch = bus.watch(service)?;
    let peer = zbus::block_on(watch.bus().connection().peer_credentials())?;
    if peer.unix_user_id() != Some(ROOT) {
        return Err(io::Error::other("the system bus isn't root's"));
    }
    Ok(watch)
}

fn owner(bus: &Bus) -> Result<String, Trouble> {
    let owner: String = bus
        .call(BUS, BUS_PATH, BUS, "GetNameOwner", &(FPRINT,))
        .map_err(|_| Trouble::Later)?;
    let user: u32 = bus
        .call(BUS, BUS_PATH, BUS, "GetConnectionUnixUser", &(&owner,))
        .map_err(|_| Trouble::Later)?;
    if user != ROOT {
        failed("fprintd isn't root's");
        return Err(Trouble::Never);
    }
    Ok(owner)
}

fn none_saved(error: &impl std::fmt::Display) -> bool {
    error
        .to_string()
        .contains("net.reactivated.Fprint.Error.NoEnrolledPrints")
}

fn saved(bus: &Bus, owner: &str, path: &str) -> Result<usize, Trouble> {
    let fingers: io::Result<Vec<String>> =
        bus.call(owner, path, DEVICE, "ListEnrolledFingers", &(YOU,));
    match fingers {
        Ok(fingers) => Ok(fingers.len()),
        Err(error) if none_saved(&error) => Ok(0),
        Err(_) => Err(Trouble::Later),
    }
}

fn find(bus: &Bus) -> Result<Held, Trouble> {
    let paths: Vec<OwnedObjectPath> = bus
        .call(FPRINT, MANAGER_PATH, MANAGER, "GetDevices", &())
        .map_err(
            |error| match error.to_string().contains(".Error.ServiceUnknown") {
                true => Trouble::Never,
                false => Trouble::Later,
            },
        )?;
    let owner = owner(bus)?;
    let mut best = None;
    for path in paths {
        let path = path.to_string();
        let count = saved(bus, &owner, &path)?;
        if best.as_ref().is_none_or(|(most, _)| count > *most) {
            best = Some((count, path));
        }
    }
    let (count, path) = best.ok_or(Trouble::Later)?;
    if count == 0 {
        return Err(Trouble::Never);
    }
    let kind = bus.property::<String>(&owner, &path, DEVICE, "scan-type");
    Ok(Held {
        owner,
        path,
        swipe: kind.is_ok_and(|kind| kind == "swipe"),
        several: count > 1,
        which: 0,
        state: State::Still,
        slept: slept(),
    })
}

fn claim(bus: &Bus) -> Result<Held, Trouble> {
    let mut held = find(bus)?;
    let claimed: io::Result<()> = bus.call(&held.owner, &held.path, DEVICE, "Claim", &(YOU,));
    match claimed {
        Ok(()) => Ok(held),
        Err(error) if error.kind() == io::ErrorKind::TimedOut => {
            held.state = State::Owed;
            Ok(held)
        }
        Err(_) => Err(Trouble::Later),
    }
}

fn forgettable(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        || error
            .to_string()
            .contains("net.reactivated.Fprint.Error.ClaimDevice")
}

impl Watcher {
    fn new(said: File, events: &Sender<Event>) -> io::Result<Watcher> {
        let bus = Bus::system()?.within(PATIENCE);
        let reader = watched(&bus, FPRINT)?;
        let logind = watched(&bus, LOGIND)?;
        let now = Instant::now();
        let watcher = Watcher {
            said,
            told: Finger::Gone,
            fprint: reader.bus().clone(),
            logind: logind.bus().clone(),
            held: None,
            asleep: true,
            active: false,
            here: now,
            again: now,
            pause: FIRST,
            wrong: 0,
        };
        follow(reader, events.clone(), Event::Reader)?;
        follow(logind, events.clone(), |_| Event::Logind)?;
        Ok(watcher)
    }

    fn run(mut self, events: &Receiver<Event>) -> c_int {
        self.look();
        loop {
            let Ok(mut wait) = self.step() else {
                return 0;
            };
            if !wait.is_zero() {
                self.prompt();
            }
            loop {
                match events.recv_timeout(wait) {
                    Ok(event) => {
                        if !self.heard(event) {
                            return 0;
                        }
                        wait = Duration::ZERO;
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return 0,
                }
            }
        }
    }

    fn say(&mut self, finger: Finger) {
        if self.said.write_all(&finger.frame()).is_err() {
            leave();
        }
    }

    fn prompt(&mut self) {
        let now = match &self.held {
            Some(held) if matches!(held.state, State::Reading(_)) && !self.asleep => {
                Finger::Ready {
                    swipe: held.swipe,
                    which: held.which,
                }
            }
            _ => Finger::Gone,
        };
        if now != self.told {
            self.told = now;
            self.say(now);
        }
    }

    fn look(&mut self) {
        let asleep = self
            .logind
            .property(LOGIND, LOGIND_PATH, LOGIND_MANAGER, "PreparingForSleep");
        let active = self
            .logind
            .property(LOGIND, SESSION_PATH, SESSION, "Active");
        let (slept, asleep) = (self.asleep, asleep.unwrap_or(true));
        let (was, active) = (self.active, active.unwrap_or(false));
        self.asleep = asleep;
        self.active = active;
        if (slept && !asleep) || (active && !was) {
            self.back(SETTLE);
        }
    }

    fn back(&mut self, rest: Duration) {
        let now = Instant::now();
        self.here = now;
        self.again = now + rest;
        self.pause = FIRST;
    }

    fn later(&mut self) {
        self.again = Instant::now() + self.pause;
        self.pause = (self.pause * 2).min(LONGEST);
    }

    fn tell(&self, method: &str) {
        if let Some(held) = &self.held {
            let _: io::Result<()> = self
                .fprint
                .call(&held.owner, &held.path, DEVICE, method, &());
        }
    }

    fn release(&mut self) {
        let Some(held) = &mut self.held else {
            return;
        };
        let done: io::Result<()> =
            self.fprint
                .call(&held.owner, &held.path, DEVICE, "Release", &());
        match done {
            Err(error) if !forgettable(&error) => {
                held.state = State::Owed;
                self.later();
            }
            _ => self.held = None,
        }
    }

    fn give_back(&mut self) {
        self.look();
        let Some(held) = self.held.as_ref().filter(|_| !self.asleep) else {
            return;
        };
        if matches!(held.state, State::Reading(_) | State::Ended) {
            self.tell("VerifyStop");
        }
        self.release();
    }

    fn step(&mut self) -> Result<Duration, Trouble> {
        if self.asleep {
            return Ok(QUIET);
        }
        let now = Instant::now();
        let spent = self.wrong >= TRIES;
        let stay = (self.here + STAY).saturating_duration_since(now);
        if !self.active || (stay.is_zero() && !spent) {
            self.give_back();
            let owed = matches!(
                self.held,
                Some(Held {
                    state: State::Owed,
                    ..
                })
            );
            return Ok(match owed {
                true => self.again.saturating_duration_since(Instant::now()),
                false => QUIET,
            });
        }
        let rest = self.again.saturating_duration_since(now);
        if !rest.is_zero() {
            return Ok(rest);
        }
        let Some(held) = &mut self.held else {
            match claim(&self.fprint) {
                Ok(held) => self.held = Some(held),
                Err(Trouble::Never) => return Err(Trouble::Never),
                Err(Trouble::Later) => self.later(),
            }
            return Ok(Duration::ZERO);
        };
        if matches!(held.state, State::Reading(_)) && slept() > held.slept + SLEPT {
            held.state = State::Ended;
        }
        match held.state {
            State::Owed => {
                self.release();
                return Ok(Duration::ZERO);
            }
            State::Ended => {
                held.state = State::Still;
                self.tell("VerifyStop");
                return Ok(Duration::ZERO);
            }
            State::Still if !spent => {
                self.read()?;
                return Ok(Duration::ZERO);
            }
            _ => {}
        }
        if matches!(self.fprint.has(&held.owner), Ok(false)) {
            self.held = None;
            self.later();
            return Ok(Duration::ZERO);
        }
        Ok(if spent { LOOK } else { LOOK.min(stay) })
    }

    fn read(&mut self) -> Result<(), Trouble> {
        let Some(held) = &mut self.held else {
            return Ok(());
        };
        let started = zbus::block_on(self.fprint.connection().call_method(
            Some(held.owner.as_str()),
            held.path.as_str(),
            Some(DEVICE),
            "VerifyStart",
            &(ANY,),
        ));
        match started {
            Ok(answer) => {
                held.state = State::Reading(answer.recv_position());
                held.slept = slept();
                Ok(())
            }
            Err(error) => {
                self.give_back();
                self.later();
                match none_saved(&error) {
                    true => Err(Trouble::Never),
                    false => Ok(()),
                }
            }
        }
    }

    fn heard(&mut self, event: Event) -> bool {
        match event {
            Event::Here => {
                if self.here.elapsed() >= STAY {
                    self.back(Duration::ZERO);
                }
                self.here = Instant::now();
                true
            }
            Event::Logind => {
                self.look();
                true
            }
            Event::Reader(signal) => self.reader(&signal),
            Event::Lost => false,
        }
    }

    fn reader(&mut self, signal: &Signal) -> bool {
        let Some(held) = &mut self.held else {
            return true;
        };
        let State::Reading(since) = held.state else {
            return true;
        };
        if slept() > held.slept + SLEPT {
            held.state = State::Ended;
            return true;
        }
        if signal.message.recv_position() <= since
            || signal.sender != held.owner
            || signal.path != held.path
            || signal.interface != DEVICE
        {
            return true;
        }
        let body = signal.message.body();
        match signal.member.as_str() {
            "VerifyFingerSelected" if held.several => {
                held.which = body.deserialize::<String>().map_or(0, |name| number(&name));
                true
            }
            "VerifyStatus" => match body.deserialize::<(String, bool)>() {
                Ok((result, done)) => self.result(&result, done),
                Err(_) => true,
            },
            _ => true,
        }
    }

    fn result(&mut self, result: &str, done: bool) -> bool {
        self.look();
        self.prompt();
        if self.asleep || !self.active {
            self.ended(done);
            return true;
        }
        match result {
            "verify-match" => {
                self.say(Finger::Match);
                self.give_back();
                return false;
            }
            "verify-no-match" => {
                self.wrong += 1;
                self.say(if self.wrong >= TRIES {
                    Finger::Spent
                } else {
                    Finger::Wrong
                });
                self.ended(true);
            }
            _ if !done => self.say(Finger::Again),
            _ => {
                self.ended(true);
                self.give_back();
                self.later();
            }
        }
        true
    }

    fn ended(&mut self, done: bool) {
        if let Some(held) = self.held.as_mut().filter(|_| done) {
            held.state = State::Ended;
        }
    }
}
