use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

use solanum_common::paths;

pub const RUNNING: i64 = 0;
pub const LOCKED: i64 = 1;

pub struct State {
    file: File,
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
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(folder.join("lock"))?;
        Ok(State { file })
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    fn set(&self, kind: libc::c_int, byte: i64) -> io::Result<bool> {
        let mut wanted = region(kind, byte);
        if unsafe { libc::fcntl(self.file.as_raw_fd(), libc::F_OFD_SETLK, &mut wanted) } == 0 {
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
