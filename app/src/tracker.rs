//! Trois fils d'exécution, indépendants de l'interface pour que le suivi continue
//! quand un jeu est au premier plan : caméra, analyse d'image, envoi aux jeux.

use crate::config::Config;
use crate::output::Udp;
use crate::pose::{map_pose, HeadPose, Pose, PoseFilter};
use crate::solver::Solver;
use crate::vision::{FaceTracker, Frame};
use anyhow::{Context, Result};
use nalgebra::Vector3;
use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const OUTPUT_PERIOD: Duration = Duration::from_millis(4);
/// Visage perdu : la vue reste en place, puis revient doucement au centre.
const LOST_HOLD: Duration = Duration::from_millis(1500);
const CENTER_FRAMES: usize = 10;

#[derive(Clone, Default)]
pub struct Status {
    pub camera: String,
    pub camera_error: Option<String>,
    pub output_errors: Vec<String>,
    pub fps: f64,
    pub process_ms: f64,
    pub face: bool,
    /// Distance caméra-visage en cm, pour vérifier le réglage du champ de vision.
    pub distance: f64,
    pub reprojection_px: f64,
    pub head: Pose,
    pub game_view: Pose,
    pub landmarks: Vec<[f32; 2]>,
    pub preview: Option<Arc<Frame>>,
    pub frames: u64,
    pub game: Option<String>,
}

#[derive(Default)]
struct Target {
    pose: Pose,
    seen: Option<Instant>,
}

pub struct Shared {
    pub config: RwLock<Config>,
    pub status: Mutex<Status>,
    pub center: AtomicBool,
    frame: Mutex<Option<Arc<Frame>>>,
    frame_ready: Condvar,
    target: Mutex<Target>,
    quit: AtomicBool,
}

pub struct Tracker {
    pub shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Tracker {
    pub fn start(config: Config) -> Result<Self> {
        let vision = FaceTracker::new().context("chargement des modèles")?;
        let shared = Arc::new(Shared {
            config: RwLock::new(config),
            status: Default::default(),
            center: AtomicBool::new(false),
            frame: Default::default(),
            frame_ready: Condvar::new(),
            target: Default::default(),
            quit: AtomicBool::new(false),
        });
        let (a, b, c) = (shared.clone(), shared.clone(), shared.clone());
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new().name(name.into()).spawn(f)
        };
        let threads = vec![
            spawn("camera", Box::new(move || a.camera_loop()))?,
            spawn("analyse", Box::new(move || b.vision_loop(vision)))?,
            spawn("sortie", Box::new(move || c.output_loop()))?,
        ];
        Ok(Self { shared, threads })
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Release);
        self.shared.frame_ready.notify_all();
        let deadline = Instant::now() + Duration::from_secs(2);
        for t in self.threads.drain(..) {
            // Une caméra bloquée ne doit pas empêcher de quitter.
            while !t.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

pub fn list_cameras() -> Vec<(u32, String)> {
    #[cfg(target_os = "macos")]
    nokhwa::nokhwa_initialize(|_| {});
    let mut list: Vec<_> = nokhwa::query(ApiBackend::Auto)
        .unwrap_or_default()
        .iter()
        .filter_map(|c| Some((c.index().as_index().ok()?, c.human_name())))
        .collect();
    list.sort();
    list
}

/// Préfère environ 640×480 (suffisant pour le modèle) à la cadence la plus élevée, jusqu'à 60 i/s.
fn choose_format(formats: &[CameraFormat]) -> Option<CameraFormat> {
    formats
        .iter()
        .filter(|f| matches!(f.format(), FrameFormat::MJPEG | FrameFormat::YUYV | FrameFormat::NV12))
        .max_by_key(|f| {
            let height = f.resolution().height() as i64;
            let fps = f.frame_rate().min(60) as i64;
            let size_penalty = if height < 480 { (480 - height) * 4 } else { height - 480 };
            (fps * 10 - size_penalty, f.format() != FrameFormat::MJPEG)
        })
        .copied()
}

fn open_camera(index: u32) -> Result<nokhwa::Camera> {
    #[cfg(target_os = "macos")]
    nokhwa::nokhwa_initialize(|_| {});
    let any = RequestedFormat::new::<RgbFormat>(RequestedFormatType::None);
    let mut cam = nokhwa::Camera::new(CameraIndex::Index(index), any)?;
    let formats = cam.compatible_camera_formats()?;
    if let Some(f) = choose_format(&formats) {
        let kinds = [f.format()];
        cam.set_camera_requset(RequestedFormat::with_formats(RequestedFormatType::Exact(f), &kinds))?;
    }
    cam.open_stream()?;
    Ok(cam)
}

impl Shared {
    fn quitting(&self) -> bool {
        self.quit.load(Ordering::Acquire)
    }

    fn pause(&self, d: Duration) {
        let end = Instant::now() + d;
        while !self.quitting() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn camera_loop(&self) {
        while !self.quitting() {
            let index = self.config.read().unwrap().camera;
            if let Err(e) = self.capture(index) {
                self.status.lock().unwrap().camera_error = Some(format!("Caméra : {e}"));
                self.pause(Duration::from_secs(1));
            }
        }
    }

    fn capture(&self, index: u32) -> Result<()> {
        let mut cam = open_camera(index)?;
        {
            let (f, mut st) = (cam.camera_format(), self.status.lock().unwrap());
            let r = f.resolution();
            st.camera = format!("{} — {}×{} ({})", cam.info().human_name(), r.width(), r.height(), f.format());
            st.camera_error = None;
        }
        while !self.quitting() && self.config.read().unwrap().camera == index {
            let img = cam.frame()?.decode_image::<RgbFormat>()?;
            let (width, height) = (img.width() as usize, img.height() as usize);
            *self.frame.lock().unwrap() = Some(Arc::new(Frame { width, height, rgb: img.into_raw() }));
            self.frame_ready.notify_one();
        }
        let _ = cam.stop_stream();
        Ok(())
    }

    fn next_frame(&self) -> Option<Arc<Frame>> {
        let guard = self.frame.lock().unwrap();
        self.frame_ready
            .wait_timeout_while(guard, Duration::from_millis(200), |f| f.is_none() && !self.quitting())
            .unwrap()
            .0
            .take()
    }

    fn vision_loop(&self, mut vision: FaceTracker) {
        let mut solver = Solver::new();
        let mut filter = PoseFilter::default();
        let mut recent: VecDeque<HeadPose> = VecDeque::new();
        let mut center: Option<HeadPose> = None;
        let mut geometry = (0.0, 0.0, 0.0);
        let mut last_frame = Instant::now();
        while !self.quitting() {
            let Some(frame) = self.next_frame() else {
                self.status.lock().unwrap().face = false;
                continue;
            };
            let start = Instant::now();
            let dt = (start - last_frame).as_secs_f64().clamp(0.001, 0.2);
            last_frame = start;
            let cfg = self.config.read().unwrap().clone();

            // Changer l'optique ou le pivot déplace l'origine : il faut recentrer.
            let g = (cfg.fov, cfg.pivot_down, cfg.pivot_back);
            if g != geometry {
                geometry = g;
                recent.clear();
                center = None;
            }

            let points = vision.process(&frame).unwrap_or_default();
            let solved = points
                .as_ref()
                .and_then(|p| solver.solve(p, frame.width, frame.height, cfg.fov));
            let mut head = None;
            if let Some((pose, _)) = solved {
                recent.push_back(pose.at_pivot(Vector3::new(0.0, -cfg.pivot_down, -cfg.pivot_back)));
                if recent.len() > CENTER_FRAMES {
                    recent.pop_front();
                }
                let asked = self.center.load(Ordering::Acquire);
                if asked || (center.is_none() && recent.len() == CENTER_FRAMES) {
                    center = HeadPose::average(recent.make_contiguous());
                    filter = PoseFilter::default();
                    self.center.store(false, Ordering::Release);
                }
                if let Some(c) = &center {
                    let p = filter.update(&recent.back().unwrap().relative_to(c), dt, &cfg);
                    *self.target.lock().unwrap() = Target { pose: p, seen: Some(Instant::now()) };
                    head = Some(p);
                }
            } else {
                solver.reset();
                recent.clear();
                filter = PoseFilter::default();
            }

            let mut st = self.status.lock().unwrap();
            st.fps += (1.0 / dt - st.fps) * 0.1;
            st.process_ms += (start.elapsed().as_secs_f64() * 1e3 - st.process_ms) * 0.1;
            st.frames += 1;
            st.face = solved.is_some();
            st.landmarks = points.unwrap_or_default();
            st.preview = Some(frame);
            if let Some((pose, err)) = solved {
                st.distance = -pose.pos.z;
                st.reprojection_px = err;
            }
            if let Some(p) = head {
                st.head = p;
            }
        }
    }

    fn output_loop(&self) {
        let mut pose: Pose = [0.0; 6];
        let mut last = Instant::now();
        let mut udp: Option<(String, Result<Udp>)> = None;
        #[cfg(windows)]
        let mut ft: Option<Result<crate::output::FreeTrack>> = None;
        while !self.quitting() {
            std::thread::sleep(OUTPUT_PERIOD);
            let now = Instant::now();
            let dt = (now - last).as_secs_f64();
            last = now;
            let cfg = self.config.read().unwrap().clone();

            let (goal, seen) = {
                let t = self.target.lock().unwrap();
                (t.pose, t.seen)
            };
            let lost = seen.is_some_and(|s| now - s > LOST_HOLD);
            // La caméra donne 30 images par seconde, les jeux en affichent davantage :
            // on glisse vers la dernière mesure au lieu de sauter d'une à l'autre.
            let (goal, tau) = if lost { ([0.0; 6], 0.5) } else { (goal, cfg.fluidity.max(0.005)) };
            let a = 1.0 - (-dt / tau).exp();
            for i in 0..6 {
                pose[i] += (goal[i] - pose[i]) * a;
            }
            let view = map_pose(&pose, &cfg);

            let mut errors = vec![];
            if !cfg.udp {
                udp = None;
            } else if udp.as_ref().is_none_or(|(addr, _)| *addr != cfg.udp_address) {
                udp = Some((cfg.udp_address.clone(), Udp::new(&cfg.udp_address)));
            }
            match &udp {
                Some((_, Ok(u))) => u.send(&view),
                Some((_, Err(e))) => errors.push(format!("UDP : {e:#}")),
                None => {}
            }

            #[cfg(windows)]
            let game = {
                if !cfg.freetrack {
                    ft = None;
                } else if ft.is_none() {
                    ft = Some(crate::output::FreeTrack::new(true));
                }
                match &mut ft {
                    Some(Ok(f)) => {
                        f.send(&view, &pose);
                        f.game.clone()
                    }
                    Some(Err(e)) => {
                        errors.push(format!("TrackIR : {e:#}"));
                        None
                    }
                    None => None,
                }
            };
            #[cfg(not(windows))]
            let game = None;

            let mut st = self.status.lock().unwrap();
            st.game_view = view;
            st.output_errors = errors;
            st.game = game;
        }
    }
}
