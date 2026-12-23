use std::ffi::{CStr, CString, c_char};

use solanum_common::run::Limit;

const PATIENCE: u64 = 5;
const PASSWD: &str = "/usr/bin/passwd";
const NOTHING: &str = "NP";

struct Account {
    name: CString,
    gecos: CString,
}

fn owned(text: *const c_char) -> CString {
    if text.is_null() {
        return CString::default();
    }
    unsafe { CStr::from_ptr(text) }.to_owned()
}

fn account() -> Option<Account> {
    let mut found: libc::passwd = unsafe { std::mem::zeroed() };
    let mut room: Vec<c_char> = vec![0; 1 << 16];
    let mut result = std::ptr::null_mut();
    let code = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut found,
            room.as_mut_ptr(),
            room.len(),
            &mut result,
        )
    };
    if code != 0 || result.is_null() || found.pw_name.is_null() {
        return None;
    }
    Some(Account {
        name: owned(found.pw_name),
        gecos: owned(found.pw_gecos),
    })
}

pub fn name() -> Option<CString> {
    account().map(|account| account.name)
}

pub fn called() -> String {
    let Some(account) = account() else {
        return String::new();
    };
    let gecos = account.gecos.to_string_lossy();
    let full = gecos.split(',').next().unwrap_or("").trim();
    if full.is_empty() {
        account.name.to_string_lossy().into_owned()
    } else {
        full.to_string()
    }
}

pub fn bare() -> bool {
    let asked = Limit::secs(PATIENCE).english().capture(PASSWD, &["-S"]);
    asked.is_ok_and(|said| said.ok() && said.text().split(' ').nth(1) == Some(NOTHING))
}
