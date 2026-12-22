//! Joue le rôle d'un jeu : charge les DLL compilées et lit la pose publiée par l'application.
//! À lancer après `cargo build --release --workspace`, sans CamTracker6D ouvert.
#![cfg(windows)]

use camtracker6d::output::FreeTrack;
use std::ffi::c_void;
use std::path::PathBuf;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type GetData = unsafe extern "system" fn(*mut u8) -> i32;
type SetId = unsafe extern "system" fn(u16) -> i32;

struct Dll(*mut c_void);

impl Dll {
    fn load(name: &str) -> Dll {
        let exe = std::env::current_exe().unwrap();
        // L'emplacement des tests dans target/ dépend de la version de Cargo.
        let path: PathBuf = exe.ancestors().map(|d| d.join(name)).find(|p| p.exists()).expect(name);
        let wide: Vec<u16> = path.to_str().unwrap().encode_utf16().chain([0]).collect();
        let h = unsafe { LoadLibraryW(wide.as_ptr()) };
        assert!(!h.is_null(), "{} introuvable", path.display());
        Dll(h)
    }
    fn get(&self, name: &str) -> unsafe extern "system" fn() -> isize {
        let name = format!("{name}\0");
        unsafe { GetProcAddress(self.0, name.as_ptr()) }.expect("fonction absente")
    }
}

fn float(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

#[test]
fn games_read_the_pose() {
    let mut app = FreeTrack::new(false).unwrap();
    let np = Dll::load("NPClient64.dll");
    let get: GetData = unsafe { std::mem::transmute(np.get("NP_GetData")) };
    let mut buf = [0u8; 68];

    // Tête au centre : tous les axes à 0, le jeu doit quand même voir un suivi actif.
    app.send(&[0.0; 6], &[0.0; 6]);
    assert_eq!(unsafe { get(buf.as_mut_ptr()) }, 0, "tête au centre vue comme désactivée");

    let pose = [45.0, -30.0, 10.0, 5.0, 6.0, -7.0];

    // FreeTrack : radians et millimètres, sans transformation.
    let ft = Dll::load("freetrackclient64.dll");
    app.send(&pose, &pose);
    let mut raw = [0u8; 92];
    unsafe { std::mem::transmute::<_, GetData>(ft.get("FTGetData"))(raw.as_mut_ptr()) };
    assert!((float(&raw, 12) + 45f32.to_radians()).abs() < 1e-5);
    assert_eq!([float(&raw, 24), float(&raw, 28), float(&raw, 32)], [-50.0, 60.0, -70.0]);

    // TrackIR sans clé.
    let set_id: SetId = unsafe { std::mem::transmute(np.get("NP_RegisterProgramProfileID")) };
    let mut plain = [0u8; 68];
    assert_eq!(unsafe { get(plain.as_mut_ptr()) }, 0);
    let check = |b: &[u8]| {
        assert!((float(b, 16) + 16383.0 / 4.0).abs() < 0.1, "lacet {}", float(b, 16));
        assert!((float(b, 12) - 16383.0 / 6.0).abs() < 0.1, "tangage {}", float(b, 12));
        assert!((float(b, 28) + 0.14 * 16383.0).abs() < 0.1, "z {}", float(b, 28));
    };
    check(&plain);

    // TrackIR avec clé : le jeu s'annonce, l'application publie la clé, la DLL brouille.
    let (id, key) = include_str!("../assets/games.csv")
        .lines()
        .skip(1)
        .filter_map(|l| l.split(';').nth(6)?.parse::<u16>().ok())
        .find_map(|id| app_key(id).map(|k| (id, k)))
        .unwrap();
    unsafe { set_id(id) };
    app.send(&pose, &pose);
    assert!(app.game.is_some());
    unsafe { get(buf.as_mut_ptr()) };
    assert_ne!(buf[8..], plain[8..], "données non brouillées");
    let mut var = 0x88u8;
    for (n, i) in (0..68usize).rev().enumerate() {
        buf[i] ^= key[n % 8] ^ var;
        var = var.wrapping_add(i as u8).wrapping_add(buf[i]);
    }
    check(&buf);

    // Application fermée : le jeu doit voir le suivi arrêté.
    drop(app);
    assert_eq!(unsafe { get(buf.as_mut_ptr()) }, 1);
}

fn app_key(id: u16) -> Option<[u8; 8]> {
    camtracker6d::output::find_game(id as i32).map(|g| g.1).filter(|k| *k != [0; 8])
}