mod front;
mod guard;
mod pipe;
mod state;

use std::process::ExitCode;

use solanum_common::log;

#[cfg(all(not(panic = "abort"), not(test)))]
compile_error!(
    "solanum-lock is built with panic = \"abort\", so that a panic leaves the session locked"
);

fn harden() {
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        log::warn(format_args!(
            "the lock stays dumpable: {}",
            std::io::Error::last_os_error()
        ));
    }
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) } != 0 {
        log::warn(format_args!(
            "the lock may leave core dumps: {}",
            std::io::Error::last_os_error()
        ));
    }
}

fn main() -> ExitCode {
    log::start("lock");
    harden();
    front::run()
}
