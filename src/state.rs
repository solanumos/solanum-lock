use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::Path;

use solanum_common::paths;

pub const RUNNING: i64 = 0;
pub const LOCKED: i64 = 1;
pub const PICKERS: i64 = 2;

pub struct State {
    file: File,
}

fn session(runtime: &Path) -> io::Result<String> {
    let display = env::var_os("WAYLAND_DISPLAY")
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| OsString::from("wayland-0"));
    let socket = runtime.join(display);
    let unreachable = |error: io::Error| {
        io::Error::other(format!("the Wayland socket {}: {error}", socket.display()))
    };
    let stream = UnixStream::connect(&socket).map_err(unreachable)?;
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = libc::socklen_t::try_from(size_of::<libc::ucred>()).unwrap_or(0);
    let done = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &mut size,
        )
    };
    if done != 0 {
        return Err(unreachable(io::Error::last_os_error()));
    }
    let stat = fs::read_to_string(format!("/proc/{}/stat", peer.pid))?;
    let started = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().nth(19))
        .ok_or_else(|| io::Error::other(format!("/proc/{}/stat has no start time", peer.pid)))?;
    Ok(format!("lock-{}-{started}", peer.pid))
}

fn region(kind: libc::c_int, byte: i64) -> libc::flock {
    let mut region: libc::flock = unsafe { std::mem::zeroed() };
    region.l_type = kind as libc::c_short;
    region.l_whence = libc::SEEK_SET as libc::c_short;
    region.l_start = byte;
    region.l_len = 1;
    region
}

impl State {
    pub fn open() -> io::Result<State> {
        let folder = paths::runtime();
        match fs::DirBuilder::new().mode(0o700).create(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let found = fs::symlink_metadata(&folder)?;
        if !found.is_dir() || found.uid() != unsafe { libc::getuid() } {
            return Err(io::Error::other(format!(
                "{} isn't a folder of yours",
                folder.display()
            )));
        }
        let name = session(folder.parent().unwrap_or(&folder))?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(folder.join(name))?;
        Ok(State { file })
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    pub fn count(&self) -> u64 {
        let mut bytes = [0; 8];
        match self.file.read_exact_at(&mut bytes, 0) {
            Ok(()) => u64::from_le_bytes(bytes),
            Err(_) => 0,
        }
    }

    pub fn bump(&self) -> io::Result<()> {
        let next = self.count().wrapping_add(1);
        self.file.write_all_at(&next.to_le_bytes(), 0)
    }

    fn set(&self, kind: libc::c_int, byte: i64) -> io::Result<bool> {
        self.place(libc::F_OFD_SETLK, kind, byte)
    }

    fn place(&self, how: libc::c_int, kind: libc::c_int, byte: i64) -> io::Result<bool> {
        let mut wanted = region(kind, byte);
        if unsafe { libc::fcntl(self.file.as_raw_fd(), how, &mut wanted) } == 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EAGAIN | libc::EACCES) => Ok(false),
            _ => Err(error),
        }
    }

    pub fn take(&self, byte: i64) -> io::Result<bool> {
        self.set(libc::F_WRLCK, byte)
    }

    pub fn share(&self, byte: i64) -> io::Result<bool> {
        self.place(libc::F_SETLK, libc::F_RDLCK, byte)
    }

    pub fn holder(&self, byte: i64) -> io::Result<Option<libc::pid_t>> {
        let mut asked = region(libc::F_WRLCK, byte);
        if unsafe { libc::fcntl(self.file.as_raw_fd(), libc::F_GETLK, &mut asked) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let held = asked.l_type != libc::F_UNLCK as libc::c_short;
        Ok((held && asked.l_pid > 0).then_some(asked.l_pid))
    }

    pub fn free(&self, byte: i64) -> io::Result<()> {
        self.set(libc::F_UNLCK, byte).map(|_| ())
    }

    pub fn held(&self, byte: i64) -> io::Result<bool> {
        let mut asked = region(libc::F_WRLCK, byte);
        if unsafe { libc::fcntl(self.file.as_raw_fd(), libc::F_OFD_GETLK, &mut asked) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(asked.l_type != libc::F_UNLCK as libc::c_short)
    }
}

impl From<File> for State {
    fn from(file: File) -> State {
        State { file }
    }
}
