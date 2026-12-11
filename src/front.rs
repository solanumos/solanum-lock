use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

use solanum_common::{config, log};

use crate::guard;
use crate::pipe::{self, Forked};
use crate::state::{self, State};

const PAUSE: Duration = Duration::from_millis(50);

enum Turn {
    First,
    Locked,
}

fn turn(state: &State) -> Turn {
    loop {
        match state.take(state::RUNNING) {
            Ok(true) => return Turn::First,
            Ok(false) => {}
            Err(error) => {
                log::warn(format_args!(
                    "the lock's state file can't be locked: {error}; locking without it"
                ));
                return Turn::First;
            }
        }
        if state.held(state::LOCKED).unwrap_or(false) {
            return Turn::Locked;
        }
        thread::sleep(PAUSE);
    }
}

fn swaylock(why: std::io::Error) -> ExitCode {
    log::error(format_args!(
        "the lock can't start: {why}; swaylock locks instead"
    ));
    let mut command = Command::new("swaylock");
    command.arg("-f");
    if let Some(path) = config::find("lock", "swaylock") {
        command.arg("-C").arg(path);
    }
    let error = command.exec();
    log::error(format_args!("swaylock can't start either: {error}"));
    ExitCode::FAILURE
}

pub fn run() -> ExitCode {
    let state = match State::open() {
        Ok(state) => Some(state),
        Err(error) => {
            log::warn(format_args!(
                "the lock's state file can't be opened: {error}; locking without it"
            ));
            None
        }
    };
    if let Some(state) = &state {
        if let Turn::Locked = turn(state) {
            return ExitCode::SUCCESS;
        }
    }
    let (mut ready, told) = match pipe::pipe() {
        Ok(ends) => ends,
        Err(error) => return swaylock(error),
    };
    match pipe::fork() {
        Err(error) => swaylock(error),
        Ok(Forked::Child) => {
            drop(ready);
            guard::start(state, told)
        }
        Ok(Forked::Parent(_)) => {
            drop(told);
            match pipe::byte(&mut ready) {
                Some(_) => ExitCode::SUCCESS,
                None => ExitCode::FAILURE,
            }
        }
    }
}
