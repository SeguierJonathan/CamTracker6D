//! `freetrackclient64.dll` : la DLL que les jeux compatibles FreeTrack chargent.
#![cfg(windows)]
#![allow(non_snake_case)]

use ftshm::{FtData, SharedMem};
use std::ffi::c_char;
use std::sync::OnceLock;

fn shm() -> Option<&'static SharedMem> {
    static SHM: OnceLock<Option<SharedMem>> = OnceLock::new();
    SHM.get_or_init(SharedMem::open).as_ref()
}

/// # Safety
/// `out` doit pointer vers une structure FreeTrack de 92 octets.
#[no_mangle]
pub unsafe extern "system" fn FTGetData(out: *mut FtData) -> i32 {
    let Some(shm) = shm() else { return 0 };
    if out.is_null() {
        return 0;
    }
    if let Some(d) = shm.read() {
        std::ptr::write_unaligned(out, d);
    }
    1
}

#[no_mangle]
pub extern "system" fn FTReportName(_name: i32) {}

#[no_mangle]
pub extern "system" fn FTReportID(_id: i32) {}

#[no_mangle]
pub extern "system" fn FTGetDllVersion() -> *const c_char {
    c"1.0.0.0".as_ptr()
}

#[no_mangle]
pub extern "system" fn FTProvider() -> *const c_char {
    c"FreeTrack".as_ptr()
}
