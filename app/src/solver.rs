//! Retrouve la pose 3D de la tête à partir des points 2D du visage, en ajustant le
//! modèle canonique de MediaPipe (en centimètres) par Levenberg-Marquardt.

use crate::pose::HeadPose;
use nalgebra::{Matrix2x3, Matrix2x6, Matrix3, Matrix6, Rotation3, Vector2, Vector3, Vector6};

const MODEL_OBJ: &str = include_str!("../assets/canonical_face_model.obj");

/// Points peu sensibles aux expressions et leurs poids
/// (`geometry_pipeline_metadata_landmarks.pbtxt`, MediaPipe).
const STABLE: [(usize, f64); 33] = [
    (4, 0.0709), (6, 0.0321), (10, 0.0084), (33, 0.0587), (54, 0.0077), (67, 0.0091), (117, 0.0098),
    (119, 0.0146), (121, 0.0186), (127, 0.0052), (129, 0.1206), (132, 0.0056), (133, 0.0533),
    (136, 0.0669), (143, 0.0148), (147, 0.0143), (198, 0.0255), (205, 0.0473), (263, 0.0587),
    (284, 0.0077), (297, 0.0091), (346, 0.0098), (348, 0.0146), (350, 0.0186), (356, 0.0052),
    (358, 0.1206), (361, 0.0056), (362, 0.0533), (365, 0.0669), (372, 0.0148), (376, 0.0143),
    (420, 0.0255), (425, 0.0473),
];

pub struct Solver {
    /// Indice du point, position dans le repère de la tête, poids.
    points: Vec<(usize, Vector3<f64>, f64)>,
    last: Option<HeadPose>,
}

/// Focale en pixels déduite du champ de vision diagonal.
pub fn focal_px(width: usize, height: usize, fov_deg: f64) -> f64 {
    (width as f64).hypot(height as f64) / 2.0 / (fov_deg.to_radians() / 2.0).tan()
}

fn skew(v: &Vector3<f64>) -> Matrix3<f64> {
    Matrix3::new(0.0, -v.z, v.y, v.z, 0.0, -v.x, -v.y, v.x, 0.0)
}

impl Default for Solver {
    fn default() -> Self {
        Self::new()
    }
}

impl Solver {
    pub fn new() -> Self {
        let model = model_vertices();
        let points = STABLE.iter().map(|&(i, w)| (i, model[i], w)).collect();
        Self { points, last: None }
    }

    pub fn reset(&mut self) {
        self.last = None;
    }

    /// `landmarks` en pixels. Renvoie la pose et l'erreur moyenne de reprojection en pixels.
    pub fn solve(&mut self, landmarks: &[[f32; 2]], width: usize, height: usize, fov: f64) -> Option<(HeadPose, f64)> {
        let f = focal_px(width, height, fov);
        let (cx, cy) = (width as f64 / 2.0, height as f64 / 2.0);
        // Coordonnées normalisées, axe Y vers le haut.
        let obs: Vec<Vector2<f64>> = self
            .points
            .iter()
            .map(|&(i, _, _)| {
                let p = landmarks.get(i)?;
                Some(Vector2::new((p[0] as f64 - cx) / f, (cy - p[1] as f64) / f))
            })
            .collect::<Option<_>>()?;

        let mut best = self.refine(self.last.unwrap_or_else(|| self.initial(&obs)), &obs);
        // Si le suivi s'est égaré, on repart de zéro et on garde la meilleure solution.
        if self.last.is_some() && !(best.1 * f < 6.0) {
            let fresh = self.refine(self.initial(&obs), &obs);
            if !(best.1 <= fresh.1) {
                best = fresh;
            }
        }
        let (pose, err) = (best.0, best.1 * f);
        let ok = err.is_finite() && pose.pos.z < -5.0 && pose.pos.z > -500.0;
        self.last = ok.then_some(pose);
        self.last.map(|p| (p, err))
    }

    fn initial(&self, obs: &[Vector2<f64>]) -> HeadPose {
        let n = obs.len() as f64;
        let mo = obs.iter().sum::<Vector2<f64>>() / n;
        let mm = self.points.iter().map(|p| p.1).sum::<Vector3<f64>>() / n;
        let so: f64 = obs.iter().map(|o| (o - mo).norm()).sum();
        let sm: f64 = self.points.iter().map(|p| (p.1 - mm).xy().norm()).sum();
        let depth = (sm / so.max(1e-9)).clamp(10.0, 400.0);
        HeadPose {
            rot: Matrix3::identity(),
            pos: Vector3::new(mo.x * depth - mm.x, mo.y * depth - mm.y, -depth),
        }
    }

    fn cost(&self, pose: &HeadPose, obs: &[Vector2<f64>]) -> f64 {
        self.points
            .iter()
            .zip(obs)
            .map(|((_, m, w), o)| {
                let p = pose.rot * m + pose.pos;
                if p.z > -1.0 { f64::INFINITY } else { w * (p.xy() / -p.z - o).norm_squared() }
            })
            .sum()
    }

    /// Renvoie la pose et l'erreur quadratique moyenne (coordonnées normalisées).
    fn refine(&self, mut pose: HeadPose, obs: &[Vector2<f64>]) -> (HeadPose, f64) {
        let total: f64 = self.points.iter().map(|p| p.2).sum();
        let mut cost = self.cost(&pose, obs);
        let mut lambda = 1e-3;
        for _ in 0..40 {
            let mut h = Matrix6::zeros();
            let mut g = Vector6::zeros();
            for ((_, m, w), o) in self.points.iter().zip(obs) {
                let rm = pose.rot * m;
                let p = rm + pose.pos;
                let d = -p.z;
                let r = p.xy() / d - o;
                let proj = Matrix2x3::new(1.0 / d, 0.0, p.x / (d * d), 0.0, 1.0 / d, p.y / (d * d));
                let mut j = Matrix2x6::zeros();
                j.fixed_view_mut::<2, 3>(0, 0).copy_from(&(proj * -skew(&rm)));
                j.fixed_view_mut::<2, 3>(0, 3).copy_from(&proj);
                h += j.transpose() * j * *w;
                g += j.transpose() * r * *w;
            }
            let mut improved = false;
            while lambda < 1e8 {
                let mut a = h;
                for i in 0..6 {
                    a[(i, i)] *= 1.0 + lambda;
                }
                let Some(step) = a.cholesky().map(|c| c.solve(&-g)) else {
                    lambda *= 10.0;
                    continue;
                };
                let rot = Rotation3::new(Vector3::new(step[0], step[1], step[2])).into_inner() * pose.rot;
                let next = HeadPose { rot, pos: pose.pos + Vector3::new(step[3], step[4], step[5]) };
                let c = self.cost(&next, obs);
                if c < cost {
                    let done = cost - c < 1e-9 * cost;
                    pose = next;
                    cost = c;
                    lambda = (lambda * 0.1).max(1e-9);
                    improved = !done;
                    break;
                }
                lambda *= 10.0;
            }
            if !improved {
                break;
            }
        }
        // Évite la dérive numérique de la matrice d'une image à l'autre.
        pose.rot = Rotation3::from_matrix_eps(&pose.rot, 1e-12, 10, Rotation3::identity()).into_inner();
        (pose, (cost / total).sqrt())
    }
}

/// Sommets du modèle canonique (X à droite de l'image, Y en haut, Z vers la caméra).
pub fn model_vertices() -> Vec<Vector3<f64>> {
    MODEL_OBJ
        .lines()
        .filter_map(|l| l.strip_prefix("v "))
        .map(|l| {
            let mut n = l.split_whitespace().map(|s| s.parse::<f64>().expect("modèle canonique"));
            Vector3::new(n.next().unwrap(), n.next().unwrap(), n.next().unwrap())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(p: &HeadPose, noise: f64, seed: &mut u64) -> Vec<[f32; 2]> {
        let f = focal_px(640, 480, 70.0);
        let mut rnd = || {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((*seed >> 33) as f64 / (1u64 << 31) as f64 * 2.0 - 1.0) * noise
        };
        model_vertices()
            .iter()
            .map(|m| {
                let c = p.rot * m + p.pos;
                [(320.0 + f * c.x / -c.z + rnd()) as f32, (240.0 - f * c.y / -c.z + rnd()) as f32]
            })
            .collect()
    }

    #[test]
    fn recovers_pose_from_scratch() {
        let center = HeadPose::from_user(&[0.0; 6], 60.0);
        for want in [
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            [50.0, 0.0, 0.0, 10.0, 0.0, 0.0],
            [-45.0, 25.0, 15.0, -8.0, 5.0, 25.0],
            [20.0, -30.0, -25.0, 4.0, -6.0, -20.0],
        ] {
            let lm = project(&HeadPose::from_user(&want, 60.0), 0.0, &mut 1);
            let (got, err) = Solver::new().solve(&lm, 640, 480, 70.0).unwrap();
            let got = got.relative_to(&center);
            assert!(err < 1e-2, "erreur {err}");
            for i in 0..6 {
                assert!((got[i] - want[i]).abs() < 0.01, "attendu {want:?}, obtenu {got:?}");
            }
        }
    }

    #[test]
    fn stable_with_noisy_points() {
        let center = HeadPose::from_user(&[0.0; 6], 60.0);
        let want = [15.0, -10.0, 5.0, 3.0, 2.0, 5.0];
        let (mut s, mut seed) = (Solver::new(), 42);
        let mut worst = [0f64; 6];
        for _ in 0..200 {
            let lm = project(&HeadPose::from_user(&want, 60.0), 0.5, &mut seed);
            let got = s.solve(&lm, 640, 480, 70.0).unwrap().0.relative_to(&center);
            for i in 0..6 {
                worst[i] = worst[i].max((got[i] - want[i]).abs());
            }
        }
        println!("écart max avec ±0,5 px de bruit : {worst:.2?}");
        assert!(worst.iter().all(|w| *w < 3.0), "{worst:?}");
    }
}
