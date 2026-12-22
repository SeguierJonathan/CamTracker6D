#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Color32, RichText};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use camtracker6d::config::Config;
use camtracker6d::pose::{AXIS_NAMES, X};
use camtracker6d::tracker::{list_cameras, Status, Tracker};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const HOTKEYS: [&str; 8] = ["F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"];
const GREEN: Color32 = Color32::from_rgb(70, 200, 120);
const RED: Color32 = Color32::from_rgb(230, 90, 80);

struct App {
    tracker: Tracker,
    config: Config,
    cameras: Vec<(u32, String)>,
    hotkeys: Option<GlobalHotKeyManager>,
    active_hotkey: Option<(String, HotKey)>,
    error: Option<String>,
    texture: Option<egui::TextureHandle>,
    shown_frame: u64,
    changed_at: Option<Instant>,
}

impl App {
    fn new(tracker: Tracker, config: Config) -> Self {
        let shared = tracker.shared.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state == HotKeyState::Pressed {
                shared.center.store(true, Ordering::Release);
            }
        }));
        let mut app = Self {
            tracker,
            config,
            cameras: list_cameras(),
            hotkeys: GlobalHotKeyManager::new().ok(),
            active_hotkey: None,
            error: None,
            texture: None,
            shown_frame: 0,
            changed_at: None,
        };
        app.apply_hotkey();
        app
    }

    fn apply_hotkey(&mut self) {
        if self.active_hotkey.as_ref().is_some_and(|(n, _)| *n == self.config.hotkey) {
            return;
        }
        let Some(m) = &self.hotkeys else { return };
        if let Some((_, old)) = self.active_hotkey.take() {
            let _ = m.unregister(old);
        }
        self.error = None;
        let name = self.config.hotkey.clone();
        match name.parse::<HotKey>().map_err(|e| e.to_string()).and_then(|k| {
            m.register(k).map_err(|e| e.to_string())?;
            Ok(k)
        }) {
            Ok(k) => self.active_hotkey = Some((name, k)),
            Err(_) => self.error = Some(format!("Touche {name} déjà prise par un autre logiciel")),
        }
    }

    fn save(&mut self) {
        if let Err(e) = self.config.save() {
            self.error = Some(format!("Réglages non enregistrés : {e:#}"));
        }
        self.changed_at = None;
    }

    fn preview(&mut self, ui: &mut egui::Ui, st: &Status) {
        let Some(frame) = &st.preview else {
            ui.label("En attente de la caméra…");
            return;
        };
        if self.shown_frame != st.frames {
            self.shown_frame = st.frames;
            let img = egui::ColorImage::from_rgb([frame.width, frame.height], &frame.rgb);
            match &mut self.texture {
                Some(t) => t.set(img, Default::default()),
                None => self.texture = Some(ui.ctx().load_texture("camera", img, Default::default())),
            }
        }
        let width = ui.available_width();
        let size = egui::vec2(width, width * frame.height as f32 / frame.width as f32);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        // Image en miroir, plus naturelle pour se regarder.
        let mirror = egui::Rect::from_min_max(egui::pos2(1.0, 0.0), egui::pos2(0.0, 1.0));
        if let Some(t) = &self.texture {
            painter.image(t.id(), rect, mirror, Color32::WHITE);
        }
        let k = size.x / frame.width as f32;
        for p in &st.landmarks {
            let at = egui::pos2(rect.right() - p[0] * k, rect.top() + p[1] * k);
            painter.circle_filled(at, 1.0, GREEN);
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui, st: &Status) {
        let c = &mut self.config;
        ui.heading("Axes");
        ui.label("« Tête » : mouvement mesuré. « Jeu » : valeur envoyée.");
        egui::Grid::new("axes").num_columns(9).striped(true).spacing([10.0, 6.0]).show(ui, |ui| {
            for h in ["", "Actif", "Tête", "Jeu", "Gain", "Zone morte", "Courbe", "Maximum", "Inverser"] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for i in 0..6 {
                let unit = if i < X { "°" } else { " cm" };
                let a = &mut c.axes[i];
                ui.label(AXIS_NAMES[i]);
                ui.checkbox(&mut a.enabled, "");
                ui.monospace(format!("{:6.1}{unit}", st.head[i]));
                ui.monospace(format!("{:6.1}{unit}", st.game_view[i]));
                ui.add(egui::DragValue::new(&mut a.gain).speed(0.02).range(0.0..=20.0).prefix("×"));
                ui.add(egui::DragValue::new(&mut a.deadzone).speed(0.02).range(0.0..=20.0).suffix(unit));
                ui.add(egui::DragValue::new(&mut a.curve).speed(0.01).range(1.0..=3.0));
                let limit = if i < X { 180.0 } else { 50.0 };
                ui.add(egui::DragValue::new(&mut a.max).speed(0.5).range(0.0..=limit).suffix(unit));
                ui.checkbox(&mut a.invert, "");
                ui.end_row();
            }
        });

        ui.separator();
        ui.heading("Filtrage");
        ui.add(egui::Slider::new(&mut c.smoothing, 0.0..=1.0).text("Stabilité au repos"));
        ui.add(egui::Slider::new(&mut c.reactivity, 0.0..=0.3).text("Réactivité en mouvement"));
        ui.add(egui::Slider::new(&mut c.fluidity, 0.0..=0.2).suffix(" s").text("Fluidité (au prix d'un peu de retard)"));
        ui.label("Vue trop nerveuse : monte la stabilité ou la fluidité. Vue en retard : monte la réactivité.");

        ui.separator();
        ui.heading("Géométrie");
        ui.add(egui::Slider::new(&mut c.fov, 40.0..=120.0).suffix("°").text("Champ de vision diagonal"));
        ui.label(format!(
            "Distance mesurée : {:.0} cm. Si elle ne correspond pas à la réalité, ajuste le champ de vision.",
            st.distance
        ));
        ui.add(egui::Slider::new(&mut c.pivot_down, 0.0..=20.0).suffix(" cm").text("Pivot du cou, vers le bas"));
        ui.add(egui::Slider::new(&mut c.pivot_back, 0.0..=20.0).suffix(" cm").text("Pivot du cou, vers l'arrière"));
        ui.label("Si X, Y ou Z bougent quand tu ne fais que tourner la tête, ajuste le pivot.");

        ui.separator();
        ui.heading("Sorties");
        #[cfg(windows)]
        {
            ui.checkbox(&mut c.freetrack, "TrackIR et FreeTrack (simulateurs)");
            match &st.game {
                Some(g) => ui.colored_label(GREEN, format!("Jeu connecté : {g}")),
                None => ui.label("Aucun jeu connecté. Lance CamTracker6D avant le jeu."),
            };
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut c.udp, "UDP (format opentrack) vers");
            ui.add_enabled(c.udp, egui::TextEdit::singleline(&mut c.udp_address).desired_width(160.0));
        });

        ui.separator();
        if ui.button("Rétablir les réglages par défaut").clicked() {
            *c = Config { camera: c.camera, ..Config::default() };
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let st = self.tracker.shared.status.lock().unwrap().clone();
        let before = self.config.clone();

        egui::Panel::left("apercu").default_size(360.0).show(ui, |ui| {
            ui.add_space(6.0);
            let current = self.cameras.iter().find(|c| c.0 == self.config.camera).map(|c| c.1.clone());
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("camera")
                    .width(240.0)
                    .selected_text(current.unwrap_or("Choisir une caméra".into()))
                    .show_ui(ui, |ui| {
                        for (i, name) in &self.cameras {
                            ui.selectable_value(&mut self.config.camera, *i, name);
                        }
                    });
                if ui.button("Actualiser").clicked() {
                    self.cameras = list_cameras();
                }
            });
            self.preview(ui, &st);
            ui.horizontal(|ui| {
                let (color, text) = if st.face { (GREEN, "Visage suivi") } else { (RED, "Visage non détecté") };
                ui.colored_label(color, text);
                ui.label(format!("{:.0} i/s, analyse {:.0} ms", st.fps, st.process_ms));
            });
            ui.label(RichText::new(&st.camera).small());
            ui.add_space(8.0);
            if ui.add_sized([ui.available_width(), 36.0], egui::Button::new("Centrer la vue")).clicked() {
                self.tracker.shared.center.store(true, Ordering::Release);
            }
            ui.horizontal(|ui| {
                ui.label("Touche pour centrer, même en jeu :");
                egui::ComboBox::from_id_salt("touche").width(60.0).selected_text(&self.config.hotkey).show_ui(ui, |ui| {
                    for k in HOTKEYS {
                        ui.selectable_value(&mut self.config.hotkey, k.to_string(), k);
                    }
                });
            });
            for e in st.camera_error.iter().chain(&st.output_errors).chain(&self.error) {
                ui.colored_label(RED, e);
            }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| self.settings(ui, &st));
        });

        if self.config != before {
            *self.tracker.shared.config.write().unwrap() = self.config.clone();
            self.apply_hotkey();
            self.changed_at = Some(Instant::now());
        }
        // Une seule écriture sur disque une fois le curseur relâché.
        if self.changed_at.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
            self.save();
        }
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }

    fn on_exit(&mut self) {
        if self.changed_at.is_some() {
            self.save();
        }
    }
}

/// Windows 11 ralentit les applications en arrière-plan, ce qui saccaderait le suivi en jeu.
#[cfg(windows)]
fn stay_fast_in_background() {
    use windows_sys::Win32::System::Threading::*;
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        StateMask: 0,
    };
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        );
        SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
    }
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    stay_fast_in_background();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1120.0, 720.0]).with_title("CamTracker6D"),
        ..Default::default()
    };
    eframe::run_native(
        "CamTracker6D",
        options,
        Box::new(|_| {
            let config = Config::load();
            let tracker = Tracker::start(config.clone())?;
            Ok(Box::new(App::new(tracker, config)))
        }),
    )
}
