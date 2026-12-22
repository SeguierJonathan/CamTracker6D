//! `NPClient64.dll` : la DLL que les jeux compatibles TrackIR chargent.
//! Elle lit la pose publiée par CamTracker6D dans la mémoire partagée FreeTrack.
//! Comportement repris de `contrib/npclient` (opentrack / linuxtrack).
#![cfg(windows)]
#![allow(non_snake_case)]

use ftshm::{FtData, SharedMem};
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

const AXIS_MAX: f32 = 16383.0;
const STATUS_OK: i32 = 0;
const STATUS_DISABLED: i32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TirData {
    status: i16,
    frame: i16,
    cksum: u32,
    roll: f32,
    pitch: f32,
    yaw: f32,
    tx: f32,
    ty: f32,
    tz: f32,
    padding: [f32; 9],
}
const TIR_SIZE: usize = size_of::<TirData>();
const _: () = assert!(TIR_SIZE == 68);

#[derive(Default)]
struct State {
    frame: i16,
    last: FtData,
    key: Option<[u8; 8]>,
}

static STATE: Mutex<State> =
    Mutex::new(State { frame: 0, last: unsafe { std::mem::zeroed() }, key: None });

fn shm() -> Option<&'static SharedMem> {
    static SHM: OnceLock<Option<SharedMem>> = OnceLock::new();
    SHM.get_or_init(SharedMem::open).as_ref()
}

/// Somme de contrôle exigée par les jeux TrackIR 5 (taille multiple de 4 ici).
fn checksum(buf: &[u8; TIR_SIZE]) -> u32 {
    let mut c = TIR_SIZE as i32;
    for w in buf.chunks_exact(4) {
        let a0 = i16::from_le_bytes([w[0], w[1]]) as i32;
        let mut a2 = i16::from_le_bytes([w[2], w[3]]) as i32;
        c = c.wrapping_add(a0);
        a2 ^= c.wrapping_shl(5);
        a2 = a2.wrapping_shl(11);
        c ^= a2;
        c = c.wrapping_add(c >> 11);
    }
    c ^= c.wrapping_shl(3);
    c = c.wrapping_add(c >> 5);
    c ^= c.wrapping_shl(4);
    c = c.wrapping_add(c >> 17);
    c ^= c.wrapping_shl(25);
    c = c.wrapping_add(c >> 6);
    c as u32
}

/// Brouillage attendu par les jeux auxquels une clé est associée.
fn scramble(buf: &mut [u8; TIR_SIZE], key: &[u8; 8]) {
    let mut var = 0x88u8;
    for (n, i) in (0..TIR_SIZE).rev().enumerate() {
        let tmp = buf[i];
        buf[i] = tmp ^ key[n % 8] ^ var;
        var = var.wrapping_add(i as u8).wrapping_add(tmp);
    }
}

fn encode(ft: &FtData, frame: i16, key: Option<[u8; 8]>) -> ([u8; TIR_SIZE], i32) {
    let ang = |v: f32| (v * AXIS_MAX / std::f32::consts::PI).clamp(-AXIS_MAX, AXIS_MAX);
    let pos = |v: f32| (v * AXIS_MAX / 500.0).clamp(-AXIS_MAX, AXIS_MAX);
    // Actif dès que l'application publie (compteur non nul), même tête au centre :
    // ETS2 abandonne définitivement le suivi s'il reçoit « désactivé ».
    let running = ft.data_id != 0;
    let status = if running { STATUS_OK } else { STATUS_DISABLED };
    let mut d = TirData {
        status: status as i16,
        frame,
        cksum: 0,
        roll: ang(ft.roll),
        pitch: ang(ft.pitch),
        yaw: ang(ft.yaw),
        tx: pos(ft.x),
        ty: pos(ft.y),
        tz: pos(ft.z),
        padding: [0.0; 9],
    };
    d.cksum = checksum(&unsafe { std::mem::transmute::<TirData, [u8; TIR_SIZE]>(d) });
    let mut bytes = unsafe { std::mem::transmute::<TirData, [u8; TIR_SIZE]>(d) };
    if let Some(k) = key.filter(|k| *k != [0; 8]) {
        scramble(&mut bytes, &k);
    }
    (bytes, status)
}

/// # Safety
/// `out` doit pointer vers une structure TrackIR de 68 octets.
#[no_mangle]
pub unsafe extern "system" fn NP_GetData(out: *mut c_void) -> i32 {
    let Some(shm) = shm() else { return STATUS_DISABLED };
    if out.is_null() {
        return STATUS_DISABLED;
    }
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(d) = shm.read() {
        st.last = d;
    }
    if let Some(k) = shm.key() {
        st.key = Some(k);
    }
    st.frame = st.frame.wrapping_add(1);
    let (bytes, status) = encode(&st.last, st.frame, st.key);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, TIR_SIZE);
    status
}

/// Chaînes d'interopérabilité que les jeux comparent avant d'accepter la DLL.
const DLL_SIGNATURE: &str = "precise head tracking\n put your head into the game\n now go look around\n\n Copyright EyeControl Technologies";
const APP_SIGNATURE: &str = "hardware camera\n software processing data\n track user movement\n\n Copyright EyeControl Technologies";

/// # Safety
/// `sig` doit pointer vers deux tampons consécutifs de 200 octets.
#[no_mangle]
pub unsafe extern "system" fn NP_GetSignature(sig: *mut u8) -> i32 {
    if sig.is_null() {
        return 1;
    }
    let mut buf = [0u8; 400];
    buf[..DLL_SIGNATURE.len()].copy_from_slice(DLL_SIGNATURE.as_bytes());
    buf[200..200 + APP_SIGNATURE.len()].copy_from_slice(APP_SIGNATURE.as_bytes());
    std::ptr::copy_nonoverlapping(buf.as_ptr(), sig, 400);
    0
}

/// # Safety
/// `version` doit être un pointeur valide.
#[no_mangle]
pub unsafe extern "system" fn NP_QueryVersion(version: *mut u16) -> i32 {
    if !version.is_null() {
        *version = 0x0500;
    }
    0
}

#[no_mangle]
pub extern "system" fn NP_RegisterProgramProfileID(id: u16) -> i32 {
    if let Some(s) = shm() {
        s.set_game_id(id as i32);
    }
    0
}

macro_rules! stubs {
    ($($name:ident($($arg:ident: $t:ty),*);)*) => {$(
        #[no_mangle]
        pub extern "system" fn $name($($arg: $t),*) -> i32 { $(let _ = $arg;)* 0 }
    )*};
}

stubs! {
    NP_GetParameter(a: i32, b: i32);
    NP_SetParameter(a: i32, b: i32);
    NP_ReCenter();
    NP_RegisterWindowHandle(hwnd: *mut c_void);
    NP_UnregisterWindowHandle();
    NP_RequestData(req: u16);
    NP_StartCursor();
    NP_StopCursor();
    NP_StartDataTransmission();
    NP_StopDataTransmission();
    NPPriv_ClientNotify();
    NPPriv_GetLastError();
    NPPriv_SetData();
    NPPriv_SetLastError();
    NPPriv_SetParameter();
    NPPriv_SetSignature();
    NPPriv_SetVersion();
}
