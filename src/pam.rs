use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{FromRawFd, IntoRawFd};
use std::ptr;

use zeroize::Zeroize;

use crate::pipe;
use crate::secret::Secret;
use crate::you;

const SERVICE: &CStr = c"solanum-lock";
const SUCCESS: c_int = 0;
const BUFFER_ERROR: c_int = 5;
const CONVERSATION_ERROR: c_int = 19;
const HIDDEN: c_int = 1;
const SHOWN: c_int = 2;
const ERROR: c_int = 3;
const INFO: c_int = 4;
const REFRESH: c_int = 0x0010;
const MOST: c_int = 32;
const REQUEST_FD: c_int = 3;
const ANSWER_FD: c_int = 4;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

type Talk =
    unsafe extern "C" fn(c_int, *const *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conversation {
    talk: Option<Talk>,
    data: *mut c_void,
}

#[repr(C)]
struct Handle {
    _opaque: [u8; 0],
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conversation: *const Conversation,
        handle: *mut *mut Handle,
    ) -> c_int;
    fn pam_authenticate(handle: *mut Handle, flags: c_int) -> c_int;
    fn pam_setcred(handle: *mut Handle, flags: c_int) -> c_int;
    fn pam_end(handle: *mut Handle, status: c_int) -> c_int;
}

fn copy(bytes: &[u8]) -> *mut c_char {
    let copy = unsafe { libc::malloc(bytes.len() + 1) }.cast::<u8>();
    if !copy.is_null() {
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), copy, bytes.len());
            *copy.add(bytes.len()) = 0;
        }
    }
    copy.cast()
}

unsafe fn forget(replies: *mut Response, filled: usize) {
    for index in 0..filled {
        let text = unsafe { (*replies.add(index)).text };
        if !text.is_null() {
            let length = unsafe { libc::strlen(text) };
            unsafe { std::slice::from_raw_parts_mut(text.cast::<u8>(), length) }.zeroize();
            unsafe { libc::free(text.cast()) };
        }
    }
    unsafe { libc::free(replies.cast()) };
}

unsafe extern "C" fn talk(
    count: c_int,
    messages: *const *const Message,
    responses: *mut *mut Response,
    data: *mut c_void,
) -> c_int {
    if count <= 0 || count > MOST || messages.is_null() || responses.is_null() || data.is_null() {
        return CONVERSATION_ERROR;
    }
    let secret = unsafe { &*data.cast::<RefCell<Secret>>() };
    let Ok(secret) = secret.try_borrow() else {
        return CONVERSATION_ERROR;
    };
    let count = count as usize;
    let replies = unsafe { libc::calloc(count, size_of::<Response>()) }.cast::<Response>();
    if replies.is_null() {
        return BUFFER_ERROR;
    }
    for index in 0..count {
        let message = unsafe { *messages.add(index) };
        let style = if message.is_null() {
            0
        } else {
            unsafe { (*message).style }
        };
        match style {
            HIDDEN | SHOWN => {
                let answer = copy(secret.bytes());
                if answer.is_null() {
                    unsafe { forget(replies, index) };
                    return BUFFER_ERROR;
                }
                unsafe { (*replies.add(index)).text = answer };
            }
            ERROR | INFO => {}
            _ => {
                unsafe { forget(replies, index) };
                return CONVERSATION_ERROR;
            }
        }
    }
    unsafe { *responses = replies };
    SUCCESS
}

fn apart(request: File, answer: File) -> io::Result<(File, File)> {
    let check = |done: c_int| {
        if done < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(done)
        }
    };
    let request = request.into_raw_fd();
    let answer = answer.into_raw_fd();
    unsafe {
        let request = check(libc::fcntl(request, libc::F_DUPFD_CLOEXEC, 10))?;
        let answer = check(libc::fcntl(answer, libc::F_DUPFD_CLOEXEC, 10))?;
        check(libc::dup3(request, REQUEST_FD, libc::O_CLOEXEC))?;
        check(libc::dup3(answer, ANSWER_FD, libc::O_CLOEXEC))?;
        pipe::close_from(ANSWER_FD + 1)?;
        let null = check(libc::open(
            c"/dev/null".as_ptr(),
            libc::O_RDWR | libc::O_CLOEXEC,
        ))?;
        check(libc::dup2(null, 0))?;
        check(libc::dup2(null, 1))?;
        if null > 2 {
            libc::close(null);
        }
        Ok((File::from_raw_fd(REQUEST_FD), File::from_raw_fd(ANSWER_FD)))
    }
}

pub fn run(request: File, answer: File) -> ! {
    std::process::exit(serve(request, answer))
}

fn failed(why: impl std::fmt::Display) -> c_int {
    let _ = writeln!(
        io::stderr(),
        "solanum-lock: the PAM child can't start: {why}"
    );
    1
}

fn serve(request: File, answer: File) -> c_int {
    let (mut request, mut answer) = match apart(request, answer) {
        Ok(ends) => ends,
        Err(error) => return failed(error),
    };
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let Some(user) = you::name() else {
        return failed("there's no account for this user");
    };
    let secret = match Secret::new() {
        Ok(secret) => RefCell::new(secret),
        Err(error) => return failed(error),
    };
    let conversation = Conversation {
        talk: Some(talk),
        data: (&raw const secret).cast_mut().cast(),
    };
    let mut handle = ptr::null_mut();
    let mut status =
        unsafe { pam_start(SERVICE.as_ptr(), user.as_ptr(), &conversation, &mut handle) };
    if status != SUCCESS {
        return failed(format_args!("pam_start says {status}"));
    }
    loop {
        let mut header = [0; 4];
        if request.read_exact(&mut header).is_err() {
            break;
        }
        let length = u32::from_le_bytes(header) as usize;
        if secret.borrow_mut().read(&mut request, length).is_err() {
            break;
        }
        let plain = !secret.borrow().bytes().contains(&0);
        status = if plain {
            unsafe { pam_authenticate(handle, 0) }
        } else {
            CONVERSATION_ERROR
        };
        secret.borrow_mut().wipe();
        let yes = status == SUCCESS;
        if answer.write_all(if yes { b"y" } else { b"n" }).is_err() {
            break;
        }
        if yes {
            unsafe {
                pam_setcred(handle, REFRESH);
                pam_end(handle, status);
            }
            return 0;
        }
    }
    secret.borrow_mut().wipe();
    unsafe { pam_end(handle, status) };
    1
}
