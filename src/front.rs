use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

use solanum_common::{config, log};

use crate::guard;
use crate::pipe::{self, Forked};
use crate::state::{self, State};

const PAUSE: Duration = Duration::from_millis(50);
const PICKERS: Duration = Duration::from_secs(1);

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

fn stop(state: &State, pid: libc::pid_t) {
    log::warn(format_args!(
        "a picker didn't close in {} s, so the lock stops it",
        PICKERS.as_secs()
    ));
    let still = || matches!(state.holder(state::PICKERS), Ok(Some(holder)) if holder == pid);
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        if io::Error::last_os_error().raw_os_error() == Some(libc::ENOSYS) && still() {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        return;
    }
    let Ok(fd) = libc::c_int::try_from(fd) else {
        return;
    };
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    if still() {
        unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd.as_raw_fd(),
                libc::SIGKILL,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
    }
}

fn close_pickers(state: &State) {
    let since = Instant::now();
    let mut stopped = Vec::new();
    loop {
        match state.take(state::PICKERS) {
            Ok(true) => {
                let _ = state.free(state::PICKERS);
                return;
            }
            Ok(false) if since.elapsed() < PICKERS => {}
            Ok(false) if since.elapsed() < 2 * PICKERS => {
                if let Ok(Some(pid)) = state.holder(state::PICKERS) {
                    if !stopped.contains(&pid) {
                        stop(state, pid);
                        stopped.push(pid);
                    }
                }
            }
            Ok(false) => {
                log::warn("a picker is still open, so the lock goes ahead without it closing");
                return;
            }
            Err(error) => {
                log::warn(format_args!("the lock's state file: {error}"));
                return;
            }
        }
        thread::sleep(PAUSE / 5);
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
        if let Err(error) = state.bump() {
            log::warn(format_args!(
                "the lock's state file can't count this lock: {error}"
            ));
        }
        close_pickers(state);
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
            drop(state);
            match pipe::byte(&mut ready) {
                Some(_) => ExitCode::SUCCESS,
                None => ExitCode::FAILURE,
            }
        }
    }
}
