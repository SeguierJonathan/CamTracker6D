//! Outil de diagnostic, sans interface.

use anyhow::{bail, Context, Result};
use camtracker6d::config::Config;
use camtracker6d::output::Udp;
use camtracker6d::pose::{HeadPose, Pose};
use camtracker6d::solver::Solver;
use camtracker6d::tracker::{list_cameras, Tracker};
use camtracker6d::vision::{FaceTracker, Frame};
use std::time::{Duration, Instant};

fn show(p: &Pose) -> String {
    format!(
        "lacet {:6.1}  tangage {:6.1}  roulis {:6.1}  x {:6.1}  y {:6.1}  z {:6.1}",
        p[0], p[1], p[2], p[3], p[4], p[5]
    )
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seconds = || args.get(1).map_or(Ok(10.0), |s| s.parse::<f64>()).context("durée en secondes");
    match args.first().map(String::as_str) {
        Some("cameras") => {
            for (i, name) in list_cameras() {
                println!("{i} : {name}");
            }
        }
        Some("image") => {
            let img = image::open(args.get(1).context("chemin de l'image")?)?.to_rgb8();
            let mut frame = Frame { width: img.width() as usize, height: img.height() as usize, rgb: img.into_raw() };
            let (mut vision, mut solver) = (FaceTracker::new()?, Solver::new());
            let n = 50;
            let start = Instant::now();
            let mut points = None;
            for _ in 0..n {
                points = vision.process(&frame)?;
            }
            println!("{:.1} ms par image", start.elapsed().as_secs_f64() * 1e3 / n as f64);
            let points = points.context("aucun visage trouvé")?;
            let (pose, err) =
                solver.solve(&points, frame.width, frame.height, Config::default().fov).context("pose introuvable")?;
            println!("{}", show(&pose.relative_to(&HeadPose::from_user(&[0.0; 6], 0.0))));
            println!("erreur de reprojection {err:.2} px");
            if let Some(out) = args.get(2) {
                for p in &points {
                    let (x, y) = (p[0] as usize, p[1] as usize);
                    if x < frame.width && y < frame.height {
                        frame.rgb[(y * frame.width + x) * 3..][..3].copy_from_slice(&[0, 255, 0]);
                    }
                }
                image::save_buffer(out, &frame.rgb, frame.width as u32, frame.height as u32, image::ColorType::Rgb8)?;
            }
        }
        Some("camera") => {
            // Aucune sortie vers les jeux et aucune image enregistrée : mesures seulement.
            let cfg = Config { freetrack: false, udp: false, ..Config::load() };
            let t = Tracker::start(cfg)?;
            let end = Instant::now() + Duration::from_secs_f64(seconds()?);
            while Instant::now() < end {
                std::thread::sleep(Duration::from_millis(500));
                let s = t.shared.status.lock().unwrap().clone();
                if let Some(e) = &s.camera_error {
                    println!("{e}");
                }
                println!(
                    "{:4.1} i/s {:4.1} ms  visage {}  distance {:5.1} cm  erreur {:.2} px  {}",
                    s.fps, s.process_ms, s.face, s.distance, s.reprojection_px, show(&s.head)
                );
            }
            println!("{}", t.shared.status.lock().unwrap().camera);
        }
        Some("simulate") => {
            // Mouvement lent et connu, pour régler un jeu ou un client UDP sans caméra.
            let cfg = Config::load();
            let udp = Udp::new(&cfg.udp_address)?;
            #[cfg(windows)]
            let mut ft = camtracker6d::output::FreeTrack::new(true)?;
            let start = Instant::now();
            let end = seconds()?;
            loop {
                let t = start.elapsed().as_secs_f64();
                if t > end {
                    break;
                }
                let p = [40.0 * t.sin(), 15.0 * (t * 0.7).sin(), 0.0, 8.0 * (t * 0.5).sin(), 0.0, 0.0];
                udp.send(&p);
                #[cfg(windows)]
                ft.send(&p, &p);
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        _ => bail!("usage : camtracker6d-cli cameras | image <fichier> [sortie annotée] | camera [secondes] | simulate [secondes]"),
    }
    Ok(())
}
