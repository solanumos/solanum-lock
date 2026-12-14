use std::ffi::{CStr, OsString};
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

use solanum_common::log;

use crate::state::{self, State};

pub const WORD: &CStr = c"until-locked";
const BEAT: Duration = Duration::from_millis(20);
const GRACE: Duration = Duration::from_millis(200);

fn locked(state: &State) -> bool {
    [state::RUNNING, state::LOCKED]
        .into_iter()
        .any(|byte| state.held(byte).unwrap_or(false))
}

fn through(state: &State, seen: u64) -> bool {
    locked(state) || state.count() != seen
}

fn close(child: &mut Child) {
    if let Ok(pid) = libc::pid_t::try_from(child.id()) {
        unsafe { libc::kill(pid, libc::SIGTERM) };
        let since = Instant::now();
        while since.elapsed() < GRACE {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(BEAT / 4);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn run(words: &[OsString]) -> ExitCode {
    let Some((program, arguments)) = words.split_first() else {
        log::error("solanum-lock until-locked needs a command to run");
        return ExitCode::from(2);
    };
    let mut command = Command::new(program);
    command.args(arguments);
    let state = match State::open() {
        Ok(state) => state,
        Err(error) => {
            log::warn(format_args!(
                "the lock's state file can't be opened: {error}; the command runs unwatched"
            ));
            let error = command.exec();
            log::error(format_args!("the command can't start: {error}"));
            return ExitCode::from(127);
        }
    };
    let seen = loop {
        let shared = state.share(state::PICKERS).unwrap_or(true);
        let seen = state.count();
        if locked(&state) {
            return ExitCode::FAILURE;
        }
        if shared {
            break seen;
        }
        thread::sleep(BEAT);
    };
    let parent = unsafe { libc::getpid() };
    unsafe {
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            log::error(format_args!("the command can't start: {error}"));
            return ExitCode::from(127);
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(_)) if through(&state, seen) => return ExitCode::FAILURE,
            Ok(Some(status)) => {
                return status
                    .code()
                    .and_then(|code| u8::try_from(code).ok())
                    .map_or(ExitCode::FAILURE, ExitCode::from);
            }
            Ok(None) => {}
            Err(error) => {
                log::error(format_args!("the command can't be watched: {error}"));
                close(&mut child);
                return ExitCode::FAILURE;
            }
        }
        if through(&state, seen) {
            close(&mut child);
            return ExitCode::FAILURE;
        }
        thread::sleep(BEAT);
    }
}
