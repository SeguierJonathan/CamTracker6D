//! Pose de la tête : types, conventions, centrage, filtre et courbes de réponse.
//!
//! Convention interne, du point de vue de l'utilisateur :
//! `yaw` + à droite, `pitch` + vers le haut, `roll` + penché à droite (degrés),
//! `x` + à droite, `y` + vers le haut, `z` + en reculant (centimètres).

use crate::config::{AxisConfig, Config};
use nalgebra::{Matrix3, UnitQuaternion, Vector3};

pub const YAW: usize = 0;
pub const PITCH: usize = 1;
pub const ROLL: usize = 2;
pub const X: usize = 3;
pub const Y: usize = 4;
pub const Z: usize = 5;
pub const AXIS_NAMES: [&str; 6] =
    ["Lacet (gauche/droite)", "Tangage (haut/bas)", "Roulis (pencher)", "X (gauche/droite)", "Y (haut/bas)", "Z (avant/arrière)"];

/// Les 6 axes, dans l'ordre yaw, pitch, roll, x, y, z.
pub type Pose = [f64; 6];

/// Position de la tête dans le repère caméra : X vers la droite de l'image, Y vers le haut,
/// Z de la scène vers la caméra. La tête au repos regarde vers +Z.
#[derive(Clone, Copy, Debug)]
pub struct HeadPose {
    pub rot: Matrix3<f64>,
    pub pos: Vector3<f64>,
}

impl HeadPose {
    /// Position du point de pivot (base du cou), donnée dans le repère de la tête.
    /// Sans cela, tourner la tête produirait une fausse translation.
    pub fn at_pivot(&self, pivot: Vector3<f64>) -> HeadPose {
        HeadPose { rot: self.rot, pos: self.pos + self.rot * pivot }
    }

    /// Pose relative à `center`, exprimée dans le repère de la tête au repos :
    /// une caméra posée en hauteur ou de côté est ainsi compensée.
    pub fn relative_to(&self, center: &HeadPose) -> Pose {
        let inv = center.rot.transpose();
        let r = inv * self.rot;
        let t = inv * (self.pos - center.pos);
        let f = r.column(2);
        [
            (-f.x).atan2(f.z).to_degrees(),
            f.y.clamp(-1.0, 1.0).asin().to_degrees(),
            r[(1, 0)].atan2(r[(1, 1)]).to_degrees(),
            -t.x,
            t.y,
            -t.z,
        ]
    }

    /// Construit une pose à partir des axes utilisateur (tests et simulation).
    pub fn from_user(p: &Pose, distance: f64) -> HeadPose {
        let rot = UnitQuaternion::from_axis_angle(&Vector3::y_axis(), -p[YAW].to_radians())
            * UnitQuaternion::from_axis_angle(&Vector3::x_axis(), -p[PITCH].to_radians())
            * UnitQuaternion::from_axis_angle(&Vector3::z_axis(), p[ROLL].to_radians());
        HeadPose {
            rot: rot.to_rotation_matrix().into_inner(),
            pos: Vector3::new(-p[X], p[Y], -distance - p[Z]),
        }
    }

    pub fn average(poses: &[HeadPose]) -> Option<HeadPose> {
        let first = UnitQuaternion::from_matrix(&poses.first()?.rot);
        let (mut q, mut pos) = (nalgebra::Quaternion::new(0.0, 0.0, 0.0, 0.0), Vector3::zeros());
        for p in poses {
            let u = UnitQuaternion::from_matrix(&p.rot);
            let s = if u.coords.dot(&first.coords) < 0.0 { -1.0 } else { 1.0 };
            q += u.into_inner() * s;
            pos += p.pos;
        }
        Some(HeadPose {
            rot: UnitQuaternion::from_quaternion(q).to_rotation_matrix().into_inner(),
            pos: pos / poses.len() as f64,
        })
    }
}

/// Filtre One Euro : lisse fortement au repos, peu pendant les mouvements rapides.
#[derive(Clone, Default)]
pub struct OneEuro {
    state: Option<(f64, f64)>,
}

impl OneEuro {
    /// `jitter` : vitesse typique du bruit de mesure. Le lissage se relâche progressivement
    /// autour de ce seuil, sans cran : un seuil franc donne une sensation d'accroche au démarrage.
    pub fn update(&mut self, v: f64, dt: f64, min_cutoff: f64, beta: f64, jitter: f64) -> f64 {
        let alpha = |cutoff: f64| {
            let tau = 1.0 / (std::f64::consts::TAU * cutoff);
            1.0 / (1.0 + tau / dt)
        };
        let (value, speed) = match self.state {
            None => (v, 0.0),
            Some((prev, prev_speed)) => {
                let speed = prev_speed + alpha(1.0) * ((v - prev) / dt - prev_speed);
                let s = speed.abs();
                let a = alpha(min_cutoff + beta * s * s / (s + jitter));
                (prev + a * (v - prev), speed)
            }
        };
        self.state = Some((value, speed));
        value
    }
}

#[derive(Clone, Default)]
pub struct PoseFilter([OneEuro; 6]);

impl PoseFilter {
    pub fn update(&mut self, p: &Pose, dt: f64, cfg: &Config) -> Pose {
        // La profondeur est déduite de la taille du visage : c'est l'axe le plus bruité.
        const NOISE: [f64; 6] = [1.0, 1.0, 1.0, 1.0, 1.0, 0.5];
        // 1 cm de déplacement « pèse » autant qu'environ 2° de rotation.
        const SPEED: [f64; 6] = [1.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        let min_cutoff = 3.0 * (0.05f64 / 3.0).powf(cfg.smoothing.clamp(0.0, 1.0));
        // Tête très tournée : le visage est vu de profil et la mesure devient bruitée,
        // alors que le gain l'amplifie. On lisse d'autant plus à l'arrêt, sans ralentir les mouvements.
        let k = 1.0 + (p[YAW].abs() - 25.0).max(0.0) / 6.0 + (p[PITCH].abs() - 20.0).max(0.0) / 6.0;
        std::array::from_fn(|i| {
            // Le tremblement de la mesure a lui aussi une vitesse : sous ce seuil, il ne
            // doit pas désactiver le lissage. Un vrai mouvement de tête est bien plus rapide.
            self.0[i].update(p[i], dt, min_cutoff * NOISE[i] / k, cfg.reactivity * SPEED[i], 4.0 * k / SPEED[i])
        })
    }
}

/// Courbe de réponse d'un axe : zone morte, gain, courbe, puis approche douce du maximum
/// (la pente diminue près de la limite, ce qui stabilise la vue en regardant derrière).
pub fn map_axis(v: f64, axis: usize, c: &AxisConfig) -> f64 {
    if !c.enabled {
        return 0.0;
    }
    let reference = if axis < X { 30.0 } else { 15.0 };
    let m = (v.abs() - c.deadzone).max(0.0);
    let out = c.gain * m * (m / reference).powf(c.curve - 1.0);
    let out = if m == 0.0 || c.max <= 0.0 { 0.0 } else { c.max * (out / c.max).tanh() };
    out.copysign(if c.invert { -v } else { v })
}

pub fn map_pose(p: &Pose, cfg: &Config) -> Pose {
    std::array::from_fn(|i| map_axis(p[i], i, &cfg.axes[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_axes_round_trip() {
        let center = HeadPose::from_user(&[0.0; 6], 60.0);
        let want = [35.0, -20.0, 12.0, 5.0, -3.0, 8.0];
        let got = HeadPose::from_user(&want, 60.0).relative_to(&center);
        for i in 0..6 {
            assert!((got[i] - want[i]).abs() < 1e-9, "{got:?}");
        }
    }

    #[test]
    fn tilted_camera_is_compensated() {
        // Caméra inclinée : toute la scène est vue avec une rotation constante.
        let tilt = HeadPose::from_user(&[10.0, 20.0, 0.0, 0.0, 0.0, 0.0], 0.0).rot;
        let see = |p: HeadPose| HeadPose { rot: tilt * p.rot, pos: tilt * p.pos };
        let center = see(HeadPose::from_user(&[0.0; 6], 60.0));
        let want = [15.0, 5.0, -4.0, 2.0, 3.0, -6.0];
        let got = see(HeadPose::from_user(&want, 60.0)).relative_to(&center);
        for i in 0..6 {
            assert!((got[i] - want[i]).abs() < 1e-9, "{got:?}");
        }
    }

    #[test]
    fn curves() {
        let c = AxisConfig { enabled: true, invert: false, gain: 2.0, deadzone: 1.0, curve: 1.0, max: 50.0 };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert_eq!(map_axis(0.5, YAW, &c), 0.0);
        assert!(near(map_axis(-11.0, YAW, &c), -50.0 * 0.4f64.tanh()));
        assert!(map_axis(90.0, YAW, &c) <= 50.0 && map_axis(90.0, YAW, &c) > 49.9);
        assert!(near(map_axis(11.0, YAW, &AxisConfig { invert: true, ..c }), -50.0 * 0.4f64.tanh()));
        // Petits mouvements quasi inchangés, pente presque nulle près du maximum.
        let big = AxisConfig { max: 1000.0, ..c };
        assert!((map_axis(11.0, YAW, &big) - 20.0).abs() < 0.01);
        let slope = |v: f64| map_axis(v + 0.1, YAW, &c) - map_axis(v, YAW, &c);
        assert!(slope(40.0) < slope(2.0) / 5.0);
        assert_eq!(map_axis(11.0, YAW, &AxisConfig { enabled: false, ..c }), 0.0);
    }

    #[test]
    fn filter_reduces_noise_and_follows_motion() {
        let cfg = Config::default();
        let mut f = PoseFilter::default();
        let (mut sum, mut n) = (0.0, 0.0);
        for i in 0..300 {
            let noise = if i % 2 == 0 { 0.3 } else { -0.3 };
            let out = f.update(&[noise; 6], 1.0 / 30.0, &cfg);
            if i > 100 {
                sum += out[YAW].abs();
                n += 1.0;
            }
        }
        assert!(sum / n < 0.1, "bruit résiduel {}", sum / n);
        let mut out = [0.0; 6];
        for _ in 0..6 {
            out = f.update(&[40.0; 6], 1.0 / 30.0, &cfg);
        }
        assert!(out[YAW] > 36.0, "suivi trop lent : {}", out[YAW]);
    }

    /// Tête tournée à 50° (regard vers l'arrière) avec une mesure bruitée :
    /// la vue envoyée au jeu doit rester stable malgré le gain.
    #[test]
    fn steady_when_looking_back() {
        let cfg = Config::default();
        let mut f = PoseFilter::default();
        let mut seed = 7u64;
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for i in 0..400 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let noise = ((seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 3.0;
            let p = f.update(&[50.0 + noise, 0.0, 0.0, 0.0, 0.0, 0.0], 1.0 / 30.0, &cfg);
            if i > 200 {
                let v = map_axis(p[YAW], YAW, &cfg.axes[YAW]);
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        println!("variation de la vue à 50° avec ±1,5° de bruit : {:.2}°", hi - lo);
        assert!(hi - lo < 1.0, "{}", hi - lo);
    }

    /// Un départ lent depuis le centre ne doit pas « coller » : le retard reste modéré
    /// et la vue suit le mouvement dès le début, sans à-coup quand il accélère.
    #[test]
    fn no_catch_when_starting_to_turn() {
        let cfg = Config::default();
        let mut f = PoseFilter::default();
        let dt = 1.0 / 30.0;
        for _ in 0..60 {
            f.update(&[0.0; 6], dt, &cfg);
        }
        let mut prev = 0.0;
        let mut max_step: f64 = 0.0;
        let view = |h: f64| map_axis(h, YAW, &cfg.axes[YAW]);
        let mut head = 0.0;
        for i in 1..=45 {
            // 0 → 20°/s en 1,5 s : début de rotation progressif.
            let speed = 20.0 * i as f64 / 45.0;
            head += speed * dt;
            let filtered = f.update(&[head, 0.0, 0.0, 0.0, 0.0, 0.0], dt, &cfg)[YAW];
            let v = view(filtered);
            // Pas de la vue au-delà de celui de la tête : un rattrapage brusque = à-coup.
            max_step = max_step.max((v - prev) - (view(head) - view(head - speed * dt)));
            prev = v;
            if i == 15 || i == 45 {
                let lag = (head - filtered) / speed * 1000.0;
                println!("à {speed:.1}°/s : retard {lag:.0} ms");
                assert!(lag < 150.0, "{lag}");
            }
        }
        println!("plus grand rattrapage d'une image à l'autre : {max_step:.2}°");
        assert!(max_step < 1.0, "{max_step}");
    }
}
