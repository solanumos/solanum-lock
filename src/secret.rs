use std::io::{self, Read};
use std::ptr::NonNull;

use zeroize::Zeroize;

pub const MOST: usize = 1024;
const PAGE: usize = 4096;

pub struct Secret {
    page: NonNull<u8>,
    length: usize,
}

impl Secret {
    pub fn new() -> io::Result<Secret> {
        let page = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                PAGE,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if page == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let Some(start) = NonNull::new(page.cast::<u8>()) else {
            return Err(io::Error::other("mmap gave no page"));
        };
        let secret = Secret {
            page: start,
            length: 0,
        };
        unsafe {
            libc::madvise(page, PAGE, libc::MADV_DONTDUMP);
            libc::madvise(page, PAGE, libc::MADV_WIPEONFORK);
        }
        if unsafe { libc::mlock(page, PAGE) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(secret)
    }

    fn all(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.page.as_ptr(), PAGE) }
    }

    pub fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.page.as_ptr(), self.length) }
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    pub fn is_full(&self) -> bool {
        self.length >= MOST
    }

    pub fn chars(&self) -> usize {
        self.bytes()
            .iter()
            .filter(|byte| **byte & 0xC0 != 0x80)
            .count()
    }

    pub fn push(&mut self, text: &str) -> bool {
        let start = self.length;
        let end = start + text.len();
        if end > MOST {
            return false;
        }
        self.all()[start..end].copy_from_slice(text.as_bytes());
        self.length = end;
        true
    }

    pub fn pop(&mut self) {
        while self.length > 0 {
            self.length -= 1;
            let at = self.length;
            let byte = self.all()[at];
            self.all()[at].zeroize();
            if byte & 0xC0 != 0x80 {
                break;
            }
        }
    }

    pub fn read(&mut self, from: &mut impl Read, length: usize) -> io::Result<()> {
        self.wipe();
        if length > MOST {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "longer than a password goes",
            ));
        }
        let read = from.read_exact(&mut self.all()[..length]);
        if read.is_err() {
            self.wipe();
            return read;
        }
        self.length = length;
        Ok(())
    }

    pub fn wipe(&mut self) {
        self.all().zeroize();
        self.length = 0;
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe();
        unsafe {
            libc::munlock(self.page.as_ptr().cast(), PAGE);
            libc::munmap(self.page.as_ptr().cast(), PAGE);
        }
    }
}
