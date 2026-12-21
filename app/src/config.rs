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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub camera: u32,
    /// Champ de vision diagonal de la caméra, en degrés.
    pub fov: f64,
    /// 0 = brut, 1 = très lissé.
    pub smoothing: f64,
    pub reactivity: f64,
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
        let rot = |gain, max| AxisConfig { gain, max, deadzone: 0.5, curve: 1.3, ..Default::default() };
        let pos = AxisConfig { gain: 1.5, max: 50.0, deadzone: 0.2, ..Default::default() };
        Self {
            camera: 0,
            fov: 70.0,
            smoothing: 0.4,
            reactivity: 0.05,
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
        toml::from_str(&text).unwrap_or_else(|_| {
            let _ = std::fs::rename(&path, path.with_extension("toml.invalide"));
            Self::default()
        })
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
        assert_eq!(toml::from_str::<Config>("camera = 2").unwrap(), c, "champs absents = défaut");
    }
}
