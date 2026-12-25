mod clock;
mod feeds;
mod finger;
mod front;
mod guard;
mod keys;
mod login;
mod pam;
mod picker;
mod pipe;
mod screen;
mod secret;
mod settings;
mod state;
mod text;
mod you;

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
    let words: Vec<_> = std::env::args_os().skip(1).collect();
    if words
        .first()
        .is_some_and(|word| guard::is(word, login::WORD))
    {
        return login::run(&words[1..]);
    }
    harden();
    if words
        .first()
        .is_some_and(|word| guard::is(word, guard::WORD))
    {
        return guard::resume(&words[1..]);
    }
    if words
        .first()
        .is_some_and(|word| guard::is(word, picker::WORD))
    {
        return picker::run(&words[1..]);
    }
    front::run()
}
