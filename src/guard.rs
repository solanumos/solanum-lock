use std::ffi::{CStr, OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use solanum_common::{config, log};

use crate::pipe::{self, Forked};
use crate::state::{self, State};
use crate::{finger, pam, screen};

pub const NAME: &CStr = c"solanum-lock";
pub const WORD: &CStr = c"guard";
pub const STATE: &CStr = c"state";
pub const READY: &CStr = c"ready";
pub const STATUS_FD: libc::c_int = 3;
pub const STATE_FD: libc::c_int = 4;
pub const READY_FD: libc::c_int = 5;
const TRIES: u32 = 3;
const PATIENCE: Duration = Duration::from_secs(5);
const SIGNALS: [libc::c_int; 22] = [
    libc::SIGHUP,
    libc::SIGINT,
    libc::SIGQUIT,
    libc::SIGILL,
    libc::SIGTRAP,
    libc::SIGABRT,
    libc::SIGBUS,
    libc::SIGFPE,
    libc::SIGUSR1,
    libc::SIGSEGV,
    libc::SIGUSR2,
    libc::SIGPIPE,
    libc::SIGALRM,
    libc::SIGTERM,
    libc::SIGSTKFLT,
    libc::SIGXCPU,
    libc::SIGXFSZ,
    libc::SIGVTALRM,
    libc::SIGPROF,
    libc::SIGIO,
    libc::SIGPWR,
    libc::SIGSYS,
];

#[repr(C)]
struct Action {
    handler: libc::sighandler_t,
    flags: libc::c_ulong,
    restorer: usize,
    mask: u64,
}

enum Run {
    Unlocked,
    Ended(bool),
    Failed(io::Error),
}

pub fn is(word: &OsStr, wanted: &CStr) -> bool {
    word.as_bytes() == wanted.to_bytes()
}

fn deadly() -> impl Iterator<Item = libc::c_int> {
    SIGNALS
        .into_iter()
        .chain(libc::SIGRTMIN()..=libc::SIGRTMAX())
}

fn hidden() -> std::ops::Range<libc::c_int> {
    32..libc::SIGRTMIN()
}

fn handle(signal: libc::c_int, handler: libc::sighandler_t) {
    let action = Action {
        handler,
        flags: 0,
        restorer: 0,
        mask: 0,
    };
    unsafe {
        libc::syscall(
            libc::SYS_rt_sigaction,
            signal,
            &raw const action,
            std::ptr::null_mut::<Action>(),
            size_of::<u64>(),
        )
    };
}

fn ignore() {
    for signal in deadly() {
        unsafe { libc::signal(signal, libc::SIG_IGN) };
    }
    for signal in hidden() {
        handle(signal, libc::SIG_IGN);
    }
}

fn stop(pid: libc::pid_t) {
    unsafe { libc::kill(pid, libc::SIGKILL) };
    pipe::reap(pid);
}

fn finish(pid: libc::pid_t) {
    let since = Instant::now();
    while since.elapsed() < PATIENCE {
        if unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) } != 0 {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    stop(pid);
}

pub fn start(state: Option<State>, ready: File) -> ! {
    unsafe { libc::setsid() };
    if let Ok(null) = pipe::null() {
        let _ = pipe::onto(&null, 0);
    }
    std::process::exit(guard(state, ready))
}

fn guard(state: Option<State>, ready: File) -> i32 {
    let me = unsafe { libc::getpid() };
    let wired = pipe::pipe().and_then(|request| Ok((request, pipe::pipe()?)));
    let ((request_read, request_write), (answer_read, answer_write)) = match wired {
        Ok(ends) => ends,
        Err(error) => {
            log::error(format_args!("the lock can't start: {error}"));
            return fallback(state.as_ref(), Some(ready));
        }
    };
    let pam = match pipe::fork() {
        Ok(Forked::Child) => pam::run(request_read, answer_write),
        Ok(Forked::Parent(pid)) => pid,
        Err(error) => {
            log::error(format_args!("the lock can't start its PAM child: {error}"));
            return fallback(state.as_ref(), Some(ready));
        }
    };
    drop(request_read);
    drop(answer_write);
    let mut helpers = vec![pam];
    let finger = match finger::start() {
        Ok((pid, ends)) => {
            helpers.push(pid);
            Some(ends)
        }
        Err(error) => {
            log::warn(format_args!("a finger can't unlock this time: {error}"));
            None
        }
    };
    let (status_read, status_write) = match pipe::pipe() {
        Ok(ends) => ends,
        Err(error) => {
            helpers.into_iter().for_each(stop);
            log::error(format_args!("the lock can't start: {error}"));
            return fallback(state.as_ref(), Some(ready));
        }
    };
    let lock = match pipe::fork() {
        Ok(Forked::Child) => {
            drop(status_read);
            screen::run(screen::Wiring {
                request: request_write,
                answer: answer_read,
                finger,
                status: status_write,
                ready,
                state,
                guard: me,
            })
        }
        Ok(Forked::Parent(pid)) => pid,
        Err(error) => {
            helpers.into_iter().for_each(stop);
            log::error(format_args!("the lock can't start its screen: {error}"));
            return fallback(state.as_ref(), Some(ready));
        }
    };
    drop(request_write);
    drop(answer_read);
    drop(finger);
    drop(status_write);
    ignore();
    watch(status_read, state, Some(ready), helpers, Some(lock))
}

fn adopt(fd: libc::c_int) -> Option<File> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 {
        return None;
    }
    unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
    Some(unsafe { File::from_raw_fd(fd) })
}

pub fn resume(words: &[OsString]) -> ExitCode {
    unsafe { libc::prctl(libc::PR_SET_NAME, NAME.as_ptr()) };
    let Some(status) = adopt(STATUS_FD) else {
        log::error("solanum-lock guard runs only from the lock itself");
        return ExitCode::FAILURE;
    };
    let has = |wanted: &CStr| words.iter().any(|word| is(word, wanted));
    let state = if has(STATE) {
        adopt(STATE_FD).map(State::from)
    } else {
        None
    };
    let ready = if has(READY) { adopt(READY_FD) } else { None };
    ignore();
    match watch(status, state, ready, Vec::new(), None) {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

fn watch(
    mut status: File,
    state: Option<State>,
    ready: Option<File>,
    helpers: Vec<libc::pid_t>,
    lock: Option<libc::pid_t>,
) -> i32 {
    let mut unlocked = false;
    while let Some(byte) = pipe::byte(&mut status) {
        unlocked |= byte == b'u';
    }
    let ended = lock.and_then(pipe::reap).map(pipe::ending);
    if unlocked {
        helpers.into_iter().for_each(finish);
        return 0;
    }
    helpers.into_iter().for_each(stop);
    match ended {
        Some(ended) => log::warn(format_args!(
            "the lock ended with {ended} and the session locked; swaylock takes over"
        )),
        None => log::warn("the lock ended with the session locked; swaylock takes over"),
    }
    fallback(state.as_ref(), ready)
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
    let heard = readiness.as_raw_fd();
    let kept = state.map(|state| state.file().as_raw_fd());
    unsafe {
        command.pre_exec(move || {
            let high = |fd: libc::c_int| {
                let high = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10);
                if high < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(high)
                }
            };
            let told = high(fd)?;
            let heard = high(heard)?;
            let kept = kept.map(high).transpose()?;
            if libc::dup2(told, 3) < 0 || libc::dup2(heard, READY_FD) < 0 {
                return Err(io::Error::last_os_error());
            }
            if let Some(kept) = kept {
                if libc::dup2(kept, STATE_FD) < 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            for signal in deadly() {
                libc::signal(signal, libc::SIG_DFL);
            }
            for signal in hidden() {
                handle(signal, libc::SIG_DFL);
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
            Run::Unlocked => {
                if let Some(state) = state {
                    let _ = state.free(state::LOCKED);
                    let _ = state.free(state::RUNNING);
                }
                return 0;
            }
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
