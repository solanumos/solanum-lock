use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use solanum_common::{config, log};

use crate::pipe;
use crate::state::{self, State};

const TRIES: u32 = 3;
const SIGNALS: [libc::c_int; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGTERM, libc::SIGQUIT];

enum Run {
    Unlocked,
    Ended(bool),
    Failed(io::Error),
}

fn ignore() {
    for signal in SIGNALS {
        unsafe { libc::signal(signal, libc::SIG_IGN) };
    }
}

pub fn start(state: Option<State>, ready: File) -> ! {
    unsafe { libc::setsid() };
    if let Ok(null) = pipe::null() {
        let _ = pipe::onto(&null, 0);
    }
    ignore();
    std::process::exit(fallback(state.as_ref(), Some(ready)))
}

fn swaylock(config: Option<&Path>, state: Option<&State>, ready: &mut Option<File>) -> Run {
    let (mut readiness, told) = match pipe::pipe() {
        Ok(ends) => ends,
        Err(error) => return Run::Failed(error),
    };
    let mut command = Command::new("swaylock");
    if let Some(path) = config {
        command.arg("-C").arg(path);
    }
    command.args(["--ready-fd", "3"]).stdin(Stdio::null());
    let fd = told.as_raw_fd();
    unsafe {
        command.pre_exec(move || {
            if fd == 3 {
                if libc::fcntl(3, libc::F_SETFD, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
            } else if libc::dup2(fd, 3) < 0 {
                return Err(io::Error::last_os_error());
            }
            for signal in SIGNALS {
                libc::signal(signal, libc::SIG_DFL);
            }
            Ok(())
        });
    }
    let child = command.spawn();
    drop(told);
    let mut child = match child {
        Ok(child) => child,
        Err(error) => return Run::Failed(error),
    };
    let locked = pipe::byte(&mut readiness).is_some();
    if locked {
        if let Some(state) = state {
            let _ = state.take(state::LOCKED);
        }
        if let Some(mut told) = ready.take() {
            let _ = told.write_all(b"l");
        }
    }
    match child.wait() {
        Ok(status) if locked && status.success() => Run::Unlocked,
        Ok(status) => {
            log::warn(format_args!("swaylock ended with {status}"));
            Run::Ended(locked)
        }
        Err(error) => Run::Failed(error),
    }
}

fn fallback(state: Option<&State>, mut ready: Option<File>) -> i32 {
    let config = config::find("lock", "swaylock");
    let mut misses = 0;
    while misses < TRIES {
        match swaylock(config.as_deref(), state, &mut ready) {
            Run::Unlocked => return 0,
            Run::Ended(true) => misses = 0,
            Run::Ended(false) => misses += 1,
            Run::Failed(error) => {
                log::error(format_args!("swaylock can't start: {error}"));
                misses += 1;
            }
        }
        thread::sleep(Duration::from_secs(1));
    }
    log::error("swaylock didn't lock the session");
    1
}
