//! Détection du visage puis suivi de ses 478 points, avec les modèles de MediaPipe.

use anyhow::{anyhow, Result};
use ort::{environment::Environment, session::Session, value::Tensor};
use std::sync::Mutex;

pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

const DET: usize = 128;
const LMK: usize = 256;

/// Carré tourné, en pixels de l'image.
#[derive(Clone, Copy, Debug)]
struct Roi {
    cx: f32,
    cy: f32,
    size: f32,
    rot: f32,
}

impl Roi {
    /// Point de l'image pour des coordonnées de découpe comprises entre 0 et 1.
    fn at(&self, u: f32, v: f32) -> [f32; 2] {
        let (s, c) = self.rot.sin_cos();
        let (x, y) = ((u - 0.5) * self.size, (v - 0.5) * self.size);
        [self.cx + c * x - s * y, self.cy + s * x + c * y]
    }
}

pub struct FaceTracker {
    detector: Session,
    landmarker: Session,
    roi: Option<Roi>,
}

/// Peu de fils et pas d'attente active : le processeur doit rester disponible pour le jeu.
fn load(bytes: &[u8]) -> Result<Session> {
    let err = |e: &dyn std::fmt::Display| anyhow!("ONNX Runtime : {e}");
    static ENV: Mutex<Option<Environment>> = Mutex::new(None);
    let mut env = ENV.lock().unwrap();
    if env.is_none() {
        *env = Some(ort::init().with_name("camtracker6d").with_telemetry(false).build().map_err(|e| err(&e))?);
    }
    Session::builder(env.as_ref().unwrap())
        .map_err(|e| err(&e))?
        .with_intra_threads(3)
        .map_err(|e| err(&e))?
        .with_intra_op_spinning(false)
        .map_err(|e| err(&e))?
        .commit_from_memory(bytes)
        .map_err(|e| err(&e))
}

/// Exécute un modèle sur une image `size`×`size` et renvoie ses deux premières sorties.
fn infer(model: &mut Session, input: Vec<f32>, size: usize) -> Result<(Vec<f32>, Vec<f32>)> {
    let out = model.run(ort::inputs![Tensor::from_array(([1, size, size, 3], input))?])?;
    Ok((out[0].try_extract_tensor::<f32>()?.1.to_vec(), out[1].try_extract_tensor::<f32>()?.1.to_vec()))
}

/// Découpe `roi` en `size`×`size`, moyenne de `ss`×`ss` échantillons par pixel. Noir hors image.
fn crop(img: &Frame, roi: &Roi, size: usize, ss: usize, scale: f32, offset: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(size * size * 3);
    let n = (size * ss) as f32;
    let k = scale / 255.0 / (ss * ss) as f32;
    let (w, h) = (img.width as i32, img.height as i32);
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0f32; 3];
            for sy in 0..ss {
                for sx in 0..ss {
                    let p = roi.at(((x * ss + sx) as f32 + 0.5) / n, ((y * ss + sy) as f32 + 0.5) / n);
                    let (px, py) = (p[0] - 0.5, p[1] - 0.5);
                    let (x0, y0) = (px.floor() as i32, py.floor() as i32);
                    let (fx, fy) = (px - x0 as f32, py - y0 as f32);
                    for (dx, dy, a) in [
                        (0, 0, (1.0 - fx) * (1.0 - fy)),
                        (1, 0, fx * (1.0 - fy)),
                        (0, 1, (1.0 - fx) * fy),
                        (1, 1, fx * fy),
                    ] {
                        let (ix, iy) = (x0 + dx, y0 + dy);
                        if ix >= 0 && iy >= 0 && ix < w && iy < h {
                            let i = (iy as usize * img.width + ix as usize) * 3;
                            for c in 0..3 {
                                acc[c] += a * img.rgb[i + c] as f32;
                            }
                        }
                    }
                }
            }
            out.extend(acc.map(|v| v * k + offset));
        }
    }
    out
}

/// Centres des 896 ancres du détecteur : grilles 16×16 (2 par case) et 8×8 (6 par case).
fn anchor(i: usize) -> (f32, f32) {
    let (cell, grid) = if i < 512 { (i / 2, 16) } else { ((i - 512) / 6, 8) };
    (((cell % grid) as f32 + 0.5) / grid as f32, ((cell / grid) as f32 + 0.5) / grid as f32)
}

impl FaceTracker {
    pub fn new() -> Result<Self> {
        Ok(Self {
            detector: load(include_bytes!("../assets/face_detector.onnx"))?,
            landmarker: load(include_bytes!("../assets/face_landmarks_detector.onnx"))?,
            roi: None,
        })
    }

    fn detect(&mut self, img: &Frame) -> Result<Option<Roi>> {
        let (w, h) = (img.width as f32, img.height as f32);
        let full = Roi { cx: w / 2.0, cy: h / 2.0, size: w.max(h), rot: 0.0 };
        let (boxes, scores) = infer(&mut self.detector, crop(img, &full, DET, 3, 2.0, -1.0), DET)?;
        let Some((i, &score)) = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) else {
            return Ok(None);
        };
        // Score brut positif : probabilité supérieure à 50 %.
        if score < 0.0 {
            return Ok(None);
        }
        let b = &boxes[i * 16..][..16];
        let (ax, ay) = anchor(i);
        let point = |j: usize| full.at(b[j] / DET as f32 + ax, b[j + 1] / DET as f32 + ay);
        let (center, eye_r, eye_l) = (point(0), point(4), point(6));
        Ok(Some(Roi {
            cx: center[0],
            cy: center[1],
            size: b[2].max(b[3]) / DET as f32 * full.size * 1.5,
            rot: (eye_l[1] - eye_r[1]).atan2(eye_l[0] - eye_r[0]),
        }))
    }

    /// Points en pixels et score de présence du visage.
    fn landmarks(&mut self, img: &Frame, roi: &Roi) -> Result<(Vec<[f32; 2]>, f32)> {
        let (coords, presence) = infer(&mut self.landmarker, crop(img, roi, LMK, 1, 1.0, 0.0), LMK)?;
        let pts = coords
            .chunks_exact(3)
            .map(|p| roi.at(p[0] / LMK as f32, p[1] / LMK as f32))
            .collect();
        Ok((pts, presence[0]))
    }

    /// Cadre de l'image suivante : le visage actuel, redressé, avec 50 % de marge.
    fn next_roi(pts: &[[f32; 2]]) -> Roi {
        let (a, b) = (pts[33], pts[263]);
        let rot = (b[1] - a[1]).atan2(b[0] - a[0]);
        let (s, c) = rot.sin_cos();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in pts {
            let q = [c * p[0] + s * p[1], -s * p[0] + c * p[1]];
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let m = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        Roi {
            cx: c * m[0] - s * m[1],
            cy: s * m[0] + c * m[1],
            size: (hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.5,
            rot,
        }
    }

    pub fn process(&mut self, img: &Frame) -> Result<Option<Vec<[f32; 2]>>> {
        for attempt in 0..2 {
            let roi = match self.roi.take() {
                Some(r) if attempt == 0 => r,
                _ => match self.detect(img)? {
                    Some(r) => r,
                    None => return Ok(None),
                },
            };
            let (pts, presence) = self.landmarks(img, &roi)?;
            if presence > 0.5 {
                self.roi = Some(Self::next_roi(&pts));
                return Ok(Some(pts));
            }
        }
        Ok(None)
    }
}
