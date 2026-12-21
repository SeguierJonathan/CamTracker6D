//! Suivi complet sur une photo réelle (Eileen Collins, NASA, domaine public),
//! transformée de façon connue.

use camtracker6d::pose::{HeadPose, Pose, ROLL, X, Z};
use camtracker6d::solver::Solver;
use camtracker6d::vision::{FaceTracker, Frame};

/// Place la photo dans une image 640×480, tournée, agrandie puis décalée autour du visage.
fn view(angle_deg: f32, zoom: f32, shift_x: f32) -> Frame {
    let img = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/astronaut.png")).unwrap().to_rgb8();
    let (s, c) = angle_deg.to_radians().sin_cos();
    let mut rgb = Vec::with_capacity(640 * 480 * 3);
    for y in 0..480 {
        for x in 0..640 {
            let (dx, dy) = ((x as f32 - 320.0 - shift_x) / zoom, (y as f32 - 240.0) / zoom);
            let (sx, sy) = (222.0 + c * dx + s * dy, 115.0 - s * dx + c * dy);
            let inside = sx >= 0.0 && sy >= 0.0 && sx < 512.0 && sy < 512.0;
            rgb.extend(if inside { img.get_pixel(sx as u32, sy as u32).0 } else { [90; 3] });
        }
    }
    Frame { width: 640, height: 480, rgb }
}

fn measure(frame: &Frame) -> HeadPose {
    let points = FaceTracker::new().unwrap().process(frame).unwrap().expect("visage non trouvé");
    let (pose, err) = Solver::new().solve(&points, 640, 480, 70.0).unwrap();
    assert!(err < 6.0, "erreur de reprojection {err}");
    pose
}

#[test]
fn follows_known_motion() {
    let center = measure(&view(0.0, 1.0, 0.0));
    let rel = |f: Frame| -> Pose { measure(&f).relative_to(&center) };

    // Image tournée dans le sens horaire : la personne penche la tête vers sa gauche.
    let tilted = rel(view(20.0, 1.0, 0.0));
    println!("roulis de 20° : {tilted:.1?}");
    assert!((tilted[ROLL] + 20.0).abs() < 3.0, "{tilted:?}");

    // Visage 1,25 fois plus grand : distance divisée par 1,25.
    let closer = rel(view(0.0, 1.25, 0.0));
    let expected = center.pos.z.abs() * (1.0 / 1.25 - 1.0);
    println!("rapprochement attendu {expected:.1} cm : {closer:.1?}");
    assert!((closer[Z] - expected).abs() < 5.0, "{closer:?}");

    // Vers la gauche de l'image : la personne va vers sa droite.
    let moved = rel(view(0.0, 1.0, -80.0));
    println!("décalage à droite : {moved:.1?}");
    assert!(moved[X] > 5.0, "{moved:?}");
}

#[test]
fn no_face_in_plain_image() {
    let blank = Frame { width: 640, height: 480, rgb: vec![120; 640 * 480 * 3] };
    assert!(FaceTracker::new().unwrap().process(&blank).unwrap().is_none());
}