//! Envoi de la pose aux jeux.

use crate::pose::{Pose, PITCH, ROLL, X, Y, YAW, Z};
use anyhow::{Context, Result};
use std::net::UdpSocket;

/// Format « UDP over network » d'opentrack : 6 `f64` petit-boutistes,
/// x, y, z en cm puis yaw, pitch, roll en degrés (x et roll positifs vers la gauche).
pub fn udp_packet(p: &Pose) -> [u8; 48] {
    let mut out = [0; 48];
    for (chunk, v) in out.chunks_exact_mut(8).zip([-p[X], p[Y], p[Z], p[YAW], p[PITCH], -p[ROLL]]) {
        chunk.copy_from_slice(&v.to_le_bytes());
    }
    out
}

pub struct Udp(UdpSocket);

impl Udp {
    pub fn new(address: &str) -> Result<Self> {
        let sock = UdpSocket::bind("0.0.0.0:0")?;
        sock.connect(address).with_context(|| format!("adresse UDP invalide : {address}"))?;
        Ok(Self(sock))
    }

    pub fn send(&self, p: &Pose) {
        // Sans jeu à l'écoute, Windows signale une erreur sans conséquence.
        let _ = self.0.send(&udp_packet(p));
    }
}

#[cfg(windows)]
pub use freetrack::{find_game, FreeTrack};

#[cfg(windows)]
mod freetrack {
    use super::*;
    use ftshm::{FtData, SharedMem};
    use std::process::{Child, Command, Stdio};
    use winreg::{enums::*, RegKey};

    const KEYS: [&str; 2] = [
        r"Software\NaturalPoint\NATURALPOINT\NPClient Location",
        r"Software\Freetrack\FreeTrackClient",
    ];

    /// Conversion vers les unités et les sens de FreeTrack, identiques à ceux d'opentrack.
    pub fn to_freetrack(p: &Pose, raw: &Pose, data_id: u32) -> FtData {
        let rad = |d: f64| d.to_radians() as f32;
        let mm = |c: f64| (c * 10.0) as f32;
        // Falcon BMS saute quand le tangage vaut exactement 90° (contournement d'opentrack).
        let pitch = if (p[PITCH] - 90.0).abs() < 0.15 { 89.86 } else { p[PITCH] };
        FtData {
            data_id,
            cam_width: 100,
            cam_height: 250,
            yaw: rad(-p[YAW]),
            pitch: rad(-pitch),
            roll: rad(-p[ROLL]),
            x: mm(-p[X]),
            y: mm(p[Y]),
            z: mm(p[Z]),
            raw_yaw: rad(-raw[YAW]),
            raw_pitch: rad(raw[PITCH]),
            raw_roll: rad(-raw[ROLL]),
            raw_x: mm(-raw[X]),
            raw_y: mm(raw[Y]),
            raw_z: mm(raw[Z]),
            points: [0.0; 8],
        }
    }

    /// Nom et clé d'un jeu d'après son identifiant TrackIR.
    pub fn find_game(id: i32) -> Option<(String, [u8; 8])> {
        let id = id.to_string();
        include_str!("../assets/games.csv").lines().skip(1).find_map(|l| {
            let f: Vec<&str> = l.trim_end().split(';').collect();
            if f.len() != 8 || f[6] != id {
                return None;
            }
            let mut key = [0u8; 8];
            if f[3] != "V160" && f[7].len() == 22 {
                let b: Option<Vec<u8>> =
                    (0..11).map(|i| u8::from_str_radix(f[7].get(i * 2..i * 2 + 2)?, 16).ok()).collect();
                if let Some(b) = b {
                    key = [b[5], b[4], b[3], b[2], b[9], b[8], b[7], b[6]];
                }
            }
            Some((f[1].to_string(), key))
        })
    }

    pub struct FreeTrack {
        shm: SharedMem,
        data_id: u32,
        game_id: i32,
        pub game: Option<String>,
        /// Valeurs du registre à rétablir en quittant.
        previous: Vec<(&'static str, Option<String>)>,
        dummy: Option<Child>,
    }

    impl FreeTrack {
        /// `register` : déclare les DLL aux jeux et lance le faux `TrackIR.exe`.
        pub fn new(register: bool) -> Result<Self> {
            let shm = SharedMem::open().context("mémoire partagée FreeTrack inaccessible")?;
            let mut ft =
                Self { shm, data_id: 1, game_id: 0, game: None, previous: vec![], dummy: None };
            ft.shm.publish_key(0, [0; 8]);
            if register {
                let exe = std::env::current_exe()?;
                let dir = exe.parent().context("dossier de l'application introuvable")?;
                for f in ["NPClient64.dll", "freetrackclient64.dll", "TrackIR.exe"] {
                    anyhow::ensure!(dir.join(f).exists(), "{f} manque à côté de l'application");
                }
                let path = format!("{}/", dir.display().to_string().replace('\\', "/"));
                let hkcu = RegKey::predef(HKEY_CURRENT_USER);
                for key in KEYS {
                    let (k, _) = hkcu.create_subkey(key)?;
                    let old = k.get_value::<String, _>("Path").ok().filter(|o| *o != path);
                    ft.previous.push((key, old));
                    k.set_value("Path", &path)?;
                }
                ft.dummy = Some(
                    Command::new(dir.join("TrackIR.exe"))
                        .stdin(Stdio::piped())
                        .spawn()
                        .context("lancement de TrackIR.exe")?,
                );
            }
            Ok(ft)
        }

        pub fn send(&mut self, p: &Pose, raw: &Pose) {
            let id = self.shm.game_id();
            if id != self.game_id {
                self.game_id = id;
                let found = find_game(id);
                self.shm.publish_key(id, found.as_ref().map_or([0; 8], |g| g.1));
                self.game = Some(found.map_or_else(|| format!("jeu inconnu (n° {id})"), |g| g.0));
            }
            // Reste loin du seuil où les DLL FreeTrack remettent le compteur à zéro.
            // Jamais 0 : pour la DLL TrackIR, 0 signifie que l'application est arrêtée.
            self.data_id = self.data_id % ((1 << 28) - 1) + 1;
            self.shm.write(&to_freetrack(p, raw, self.data_id));
        }
    }

    impl Drop for FreeTrack {
        fn drop(&mut self) {
            // Le jeu voit une pose neutre plutôt qu'une vue figée de travers.
            self.shm.write(&FtData::default());
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            for (key, old) in &self.previous {
                if let Ok(k) = hkcu.open_subkey_with_flags(key, KEY_SET_VALUE) {
                    let _ = match old {
                        Some(v) => k.set_value("Path", v),
                        None => k.delete_value("Path"),
                    };
                }
            }
            if let Some(mut c) = self.dummy.take() {
                drop(c.stdin.take());
                let _ = c.wait();
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn games_table() {
            assert_eq!(find_game(13601).unwrap().0, "18 Wheels of Steel: Haulin'");
            assert_eq!(find_game(13601).unwrap().1, [0; 8], "V160 : pas de clé");
            assert!(find_game(-5).is_none());
            let keyed = include_str!("../assets/games.csv")
                .lines()
                .skip(1)
                .filter_map(|l| l.split(';').nth(6)?.parse().ok())
                .filter_map(find_game)
                .filter(|g| g.1 != [0; 8])
                .count();
            assert!(keyed > 50, "{keyed} jeux avec clé");
        }

        #[test]
        fn freetrack_signs() {
            let d = to_freetrack(&[90.0, 45.0, 10.0, 1.0, 2.0, 3.0], &[0.0; 6], 1);
            assert!(d.yaw < 0.0 && d.pitch < 0.0 && d.roll < 0.0);
            assert_eq!((d.x, d.y, d.z), (-10.0, 20.0, 30.0));
        }
    }
}
