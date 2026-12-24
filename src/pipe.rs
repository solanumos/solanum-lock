use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::fs::OpenOptionsExt;

const HEARD_FD: libc::c_int = 3;
const SAID_FD: libc::c_int = 4;

pub enum Forked {
    Child,
    Parent(libc::pid_t),
}

pub fn pipe() -> io::Result<(File, File)> {
    let mut ends = [0; 2];
    if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1])) })
}

pub fn fork() -> io::Result<Forked> {
    match unsafe { libc::fork() } {
        -1 => Err(io::Error::last_os_error()),
        0 => Ok(Forked::Child),
        pid => Ok(Forked::Parent(pid)),
    }
}

pub fn null() -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open("/dev/null")
}

pub fn onto(file: &File, fd: libc::c_int) -> io::Result<()> {
    if unsafe { libc::dup2(file.as_raw_fd(), fd) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn byte(from: &mut File) -> Option<u8> {
    let mut byte = [0];
    loop {
        match from.read(&mut byte) {
            Ok(1) => return Some(byte[0]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            _ => return None,
        }
    }
}

pub fn close_from(first: libc::c_int) -> io::Result<()> {
    let Ok(start) = libc::c_uint::try_from(first) else {
        return Err(io::Error::from_raw_os_error(libc::EBADF));
    };
    if unsafe { libc::close_range(start, libc::c_uint::MAX, 0) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(libc::ENOSYS) {
        return Err(error);
    }
    let mut most = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    let top = if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut most) } == 0 {
        libc::c_int::try_from(most.rlim_cur.min(1 << 20)).unwrap_or(1 << 20)
    } else {
        1 << 20
    };
    for fd in first..top {
        unsafe { libc::close(fd) };
    }
    Ok(())
}

pub fn apart(heard: File, said: File) -> io::Result<(File, File)> {
    let check = |done: libc::c_int| {
        if done < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(done)
        }
    };
    let heard = heard.into_raw_fd();
    let said = said.into_raw_fd();
    unsafe {
        let heard = check(libc::fcntl(heard, libc::F_DUPFD_CLOEXEC, 10))?;
        let said = check(libc::fcntl(said, libc::F_DUPFD_CLOEXEC, 10))?;
        check(libc::dup3(heard, HEARD_FD, libc::O_CLOEXEC))?;
        check(libc::dup3(said, SAID_FD, libc::O_CLOEXEC))?;
        close_from(SAID_FD + 1)?;
        let null = check(libc::open(
            c"/dev/null".as_ptr(),
            libc::O_RDWR | libc::O_CLOEXEC,
        ))?;
        check(libc::dup2(null, 0))?;
        check(libc::dup2(null, 1))?;
        if null > 2 {
            libc::close(null);
        }
        Ok((File::from_raw_fd(HEARD_FD), File::from_raw_fd(SAID_FD)))
    }
}

pub fn reap(pid: libc::pid_t) -> Option<libc::c_int> {
    let mut status = 0;
    loop {
        let done = unsafe { libc::waitpid(pid, &mut status, 0) };
        if done == pid {
            return Some(status);
        }
        if done < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return None;
        }
    }
}

pub fn ending(status: libc::c_int) -> String {
    if libc::WIFSIGNALED(status) {
        format!("signal {}", libc::WTERMSIG(status))
    } else {
        format!("status {}", libc::WEXITSTATUS(status))
    }
}
