//! Mémoire partagée FreeTrack (`FT_SharedMem`), commune à l'application et aux DLL
//! chargées par les jeux. La disposition est celle du protocole FreeTrack 2.0,
//! complétée par les champs qu'opentrack utilise pour la clé des jeux TrackIR.
#![cfg(windows)]

use std::ptr;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingA, MapViewOfFile, UnmapViewOfFile, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS,
    PAGE_READWRITE,
};
use windows_sys::Win32::System::Threading::{CreateMutexA, ReleaseMutex, WaitForSingleObject};

/// Angles en radians, positions en millimètres.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FtData {
    pub data_id: u32,
    pub cam_width: i32,
    pub cam_height: i32,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub raw_yaw: f32,
    pub raw_pitch: f32,
    pub raw_roll: f32,
    pub raw_x: f32,
    pub raw_y: f32,
    pub raw_z: f32,
    pub points: [f32; 8],
}

#[repr(C)]
struct FtHeap {
    data: FtData,
    game_id: AtomicI32,
    table: [AtomicU32; 2],
    game_id2: AtomicI32,
}

const _: () = assert!(size_of::<FtData>() == 92);
const _: () = assert!(size_of::<FtHeap>() == 108);

pub struct SharedMem {
    mapping: HANDLE,
    mutex: HANDLE,
    heap: *mut FtHeap,
}

// Les accès aux données passent par le mutex nommé, les autres champs sont atomiques.
unsafe impl Send for SharedMem {}
unsafe impl Sync for SharedMem {}

impl SharedMem {
    pub fn open() -> Option<Self> {
        Self::open_named(b"FT_SharedMem\0", b"FT_Mutext\0")
    }

    /// Noms terminés par un octet nul. Sert aussi aux tests, pour ne pas gêner un jeu en cours.
    pub fn open_named(map_name: &[u8], mutex_name: &[u8]) -> Option<Self> {
        assert!(map_name.ends_with(&[0]) && mutex_name.ends_with(&[0]));
        unsafe {
            let size = size_of::<FtHeap>();
            let mapping = CreateFileMappingA(
                INVALID_HANDLE_VALUE,
                ptr::null(),
                PAGE_READWRITE,
                0,
                size as u32,
                map_name.as_ptr(),
            );
            if mapping.is_null() {
                return None;
            }
            let heap = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, size).Value as *mut FtHeap;
            if heap.is_null() {
                CloseHandle(mapping);
                return None;
            }
            let mutex = CreateMutexA(ptr::null(), 0, mutex_name.as_ptr());
            Some(Self { mapping, mutex, heap })
        }
    }

    fn locked<T>(&self, f: impl FnOnce(*mut FtData) -> T) -> Option<T> {
        unsafe {
            if self.mutex.is_null() {
                return None;
            }
            let wait = WaitForSingleObject(self.mutex, 16);
            if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
                return None;
            }
            let out = f(ptr::addr_of_mut!((*self.heap).data));
            ReleaseMutex(self.mutex);
            Some(out)
        }
    }

    pub fn read(&self) -> Option<FtData> {
        self.locked(|p| unsafe { ptr::read_volatile(p) })
    }

    pub fn write(&self, data: &FtData) -> bool {
        self.locked(|p| unsafe { ptr::write_volatile(p, *data) }).is_some()
    }

    pub fn game_id(&self) -> i32 {
        unsafe { (*self.heap).game_id.load(Ordering::Acquire) }
    }

    /// Appelé par la DLL : le jeu s'annonce.
    pub fn set_game_id(&self, id: i32) {
        unsafe { (*self.heap).game_id.store(id, Ordering::Release) }
    }

    /// Clé du jeu, disponible seulement quand l'application l'a publiée pour ce jeu.
    pub fn key(&self) -> Option<[u8; 8]> {
        unsafe {
            let h = &*self.heap;
            if h.game_id2.load(Ordering::Acquire) != h.game_id.load(Ordering::Acquire) {
                return None;
            }
            let mut k = [0u8; 8];
            k[..4].copy_from_slice(&h.table[0].load(Ordering::Acquire).to_le_bytes());
            k[4..].copy_from_slice(&h.table[1].load(Ordering::Acquire).to_le_bytes());
            Some(k)
        }
    }

    /// Appelé par l'application, en réponse à `set_game_id`.
    pub fn publish_key(&self, id: i32, key: [u8; 8]) {
        unsafe {
            let h = &*self.heap;
            h.table[0].store(u32::from_le_bytes(key[..4].try_into().unwrap()), Ordering::Release);
            h.table[1].store(u32::from_le_bytes(key[4..].try_into().unwrap()), Ordering::Release);
            h.game_id2.store(id, Ordering::Release);
        }
    }
}

impl Drop for SharedMem {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.heap as *mut _ });
            if !self.mutex.is_null() {
                CloseHandle(self.mutex);
            }
            CloseHandle(self.mapping);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_views_share_data_and_key() {
        let open = || SharedMem::open_named(b"HP_TestMem\0", b"HP_TestMutex\0").unwrap();
        let (app, game) = (open(), open());
        let d = FtData { data_id: 7, yaw: 0.5, z: -120.0, ..Default::default() };
        assert!(app.write(&d));
        assert_eq!(game.read(), Some(d));

        game.set_game_id(1001);
        assert_eq!(game.key(), None, "pas de clé tant que l'application n'a pas répondu");
        app.publish_key(app.game_id(), [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(game.key(), Some([1, 2, 3, 4, 5, 6, 7, 8]));
    }
}
