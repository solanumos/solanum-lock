use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::ptr;

use zeroize::Zeroize;

use crate::pipe;
use crate::secret::Secret;
use crate::you;

const SERVICE: &CStr = c"solanum-lock";
const NO_READER: &CStr = c"lock.invalid";
const SUCCESS: c_int = 0;
const BUFFER_ERROR: c_int = 5;
const CONVERSATION_ERROR: c_int = 19;
const HIDDEN: c_int = 1;
const SHOWN: c_int = 2;
const ERROR: c_int = 3;
const INFO: c_int = 4;
const REFRESH: c_int = 0x0010;
const REMOTE: c_int = 4;
const MOST: c_int = 32;
const LONGEST: usize = 255;
pub const TOLD: u8 = b'm';
pub const MESSAGES: usize = 4;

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

struct Talking {
    secret: RefCell<Secret>,
    answer: RefCell<File>,
    told: Cell<usize>,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conversation: *const Conversation,
        handle: *mut *mut Handle,
    ) -> c_int;
    fn pam_set_item(handle: *mut Handle, kind: c_int, item: *const c_void) -> c_int;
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

fn tell(talking: &Talking, text: &[u8]) {
    let told = talking.told.get();
    if told >= MESSAGES {
        return;
    }
    talking.told.set(told + 1);
    let text = &text[..text.len().min(LONGEST)];
    let mut frame = Vec::with_capacity(text.len() + 2);
    frame.push(TOLD);
    frame.push(u8::try_from(text.len()).unwrap_or(u8::MAX));
    frame.extend_from_slice(text);
    if let Ok(mut answer) = talking.answer.try_borrow_mut() {
        let _ = answer.write_all(&frame);
    }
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
    let talking = unsafe { &*data.cast::<Talking>() };
    let Ok(secret) = talking.secret.try_borrow() else {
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
            ERROR | INFO => {
                let text = unsafe { (*message).text };
                if !text.is_null() {
                    tell(talking, unsafe { CStr::from_ptr(text) }.to_bytes());
                }
            }
            _ => {
                unsafe { forget(replies, index) };
                return CONVERSATION_ERROR;
            }
        }
    }
    unsafe { *responses = replies };
    SUCCESS
}

pub fn run(request: File, answer: File) -> ! {
    std::process::exit(serve(request, answer))
}

fn failed(why: impl std::fmt::Display) -> c_int {
    let said = format!("solanum-lock: the PAM child can't start: {why}\n");
    let _ = io::stderr().write_all(said.as_bytes());
    1
}

fn serve(request: File, answer: File) -> c_int {
    let (mut request, answer) = match pipe::apart(request, answer) {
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
    let talking = Talking {
        secret,
        answer: RefCell::new(answer),
        told: Cell::new(0),
    };
    let conversation = Conversation {
        talk: Some(talk),
        data: (&raw const talking).cast_mut().cast(),
    };
    let mut handle = ptr::null_mut();
    let mut status =
        unsafe { pam_start(SERVICE.as_ptr(), user.as_ptr(), &conversation, &mut handle) };
    if status != SUCCESS {
        return failed(format_args!("pam_start says {status}"));
    }
    unsafe { pam_set_item(handle, REMOTE, NO_READER.as_ptr().cast()) };
    loop {
        let mut header = [0; 4];
        if request.read_exact(&mut header).is_err() {
            break;
        }
        let length = u32::from_le_bytes(header) as usize;
        let read = talking.secret.borrow_mut().read(&mut request, length);
        if read.is_err() {
            break;
        }
        let plain = !talking.secret.borrow().bytes().contains(&0);
        talking.told.set(0);
        status = if plain {
            unsafe { pam_authenticate(handle, 0) }
        } else {
            CONVERSATION_ERROR
        };
        talking.secret.borrow_mut().wipe();
        let yes = status == SUCCESS;
        let answered = talking
            .answer
            .borrow_mut()
            .write_all(if yes { b"y" } else { b"n" });
        if answered.is_err() {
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
    talking.secret.borrow_mut().wipe();
    unsafe { pam_end(handle, status) };
    1
}
