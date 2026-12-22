use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AxisConfig {
    pub enabled: bool,
    pub invert: bool,
    pub gain: f64,
    pub deadzone: f64,
    /// 1 = linéaire ; au-delà, douce au centre et plus rapide loin du centre.
    pub curve: f64,
    pub max: f64,
}

impl Default for AxisConfig {
    fn default() -> Self {
        Self { enabled: true, invert: false, gain: 1.0, deadzone: 0.0, curve: 1.0, max: 180.0 }
    }
}

/// Version du format des réglages, pour faire évoluer les valeurs par défaut.
const VERSION: u32 = 3;

fn first_version() -> u32 {
    1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Absent des fichiers de la version 0.1.0.
    #[serde(default = "first_version")]
    pub version: u32,
    pub camera: u32,
    /// Champ de vision diagonal de la caméra, en degrés.
    pub fov: f64,
    /// 0 = brut, 1 = très lissé.
    pub smoothing: f64,
    pub reactivity: f64,
    /// Temps de glissement vers chaque nouvelle mesure, en secondes.
    pub fluidity: f64,
    /// Pivot du cou, en cm sous et derrière le centre du visage.
    pub pivot_down: f64,
    pub pivot_back: f64,
    pub hotkey: String,
    pub freetrack: bool,
    pub udp: bool,
    pub udp_address: String,
    pub axes: [AxisConfig; 6],
}

impl Default for Config {
    fn default() -> Self {
        let rot = |gain, max| AxisConfig { gain, max, deadzone: 0.2, curve: 1.0, ..Default::default() };
        let pos = AxisConfig { gain: 1.5, max: 50.0, deadzone: 0.2, ..Default::default() };
        Self {
            version: VERSION,
            camera: 0,
            fov: 70.0,
            smoothing: 0.45,
            reactivity: 0.03,
            fluidity: 0.06,
            pivot_down: 8.0,
            pivot_back: 4.0,
            hotkey: "F9".into(),
            freetrack: cfg!(windows),
            udp: true,
            udp_address: "127.0.0.1:4242".into(),
            axes: [rot(3.0, 170.0), rot(2.5, 90.0), rot(1.0, 45.0), pos, pos, pos],
        }
    }
}

impl Config {
    /// `CAMTRACKER6D_CONFIG` permet d'utiliser un autre fichier (version portable, essais).
    fn path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("CAMTRACKER6D_CONFIG") {
            return Some(p.into());
        }
        Some(directories::ProjectDirs::from("", "", "CamTracker6D")?.config_dir().join("config.toml"))
    }

    /// Un fichier illisible est mis de côté plutôt qu'écrasé.
    pub fn load() -> Self {
        let Some(path) = Self::path() else { return Self::default() };
        let Ok(text) = std::fs::read_to_string(&path) else { return Self::default() };
        toml::from_str::<Self>(&text).map(Self::upgrade).unwrap_or_else(|_| {
            let _ = std::fs::rename(&path, path.with_extension("toml.invalide"));
            Self::default()
        })
    }

    /// Adopte les nouvelles valeurs par défaut, sauf pour ce que l'utilisateur a modifié.
    fn upgrade(mut self) -> Self {
        let new = Self::default();
        if self.version < 2 {
            if self.smoothing == 0.4 {
                self.smoothing = new.smoothing;
            }
            if self.reactivity == 0.05 {
                self.reactivity = new.reactivity;
            }
        }
        if self.version < 3 {
            // Une courbe > 1 rend la vue presque immobile au centre puis l'accélère :
            // ressenti comme une accroche en commençant à tourner.
            for (a, n) in self.axes[..3].iter_mut().zip(&new.axes) {
                if a.curve == 1.3 {
                    a.curve = n.curve;
                }
                if a.deadzone == 0.5 {
                    a.deadzone = n.deadzone;
                }
            }
            // Le renfort aux grands angles permet un lissage plus léger au centre.
            if self.smoothing == 0.6 {
                self.smoothing = new.smoothing;
            }
        }
        self.version = VERSION;
        self
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::path().ok_or_else(|| anyhow::anyhow!("dossier de configuration introuvable"))?;
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_round_trip() {
        let c = Config { camera: 2, ..Default::default() };
        assert_eq!(toml::from_str::<Config>(&toml::to_string_pretty(&c).unwrap()).unwrap(), c);
        let mut partial = toml::from_str::<Config>("version = 3\ncamera = 2").unwrap();
        assert_eq!(partial, c, "champs absents = défaut");
        partial = partial.upgrade();
        assert_eq!(partial, c);
    }

    #[test]
    fn upgrades_untouched_settings_only() {
        let old = toml::from_str::<Config>("smoothing = 0.4\nreactivity = 0.2").unwrap().upgrade();
        assert_eq!(old.version, VERSION);
        assert_eq!(old.smoothing, Config::default().smoothing, "valeur d'origine : mise à jour");
        assert_eq!(old.reactivity, 0.2, "valeur modifiée : conservée");
    }
}
