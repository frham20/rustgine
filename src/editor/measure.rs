//! Frame-time measurements of the editor, for comparing builds. Set `RG_MEASURE=1`
//! to generate a map and time its passes, and see `README.md` for the other
//! variables: `RG_SIDE_KM`, `RG_STEP_M`, `RG_SCENARIOS` (`all`, `stroke`, `still` or
//! `none` for a capture), `RG_POSE=low`, `RG_FILE` and `RG_MEASURE_MAX`.

use super::{
    map_file as file,
    tools::brush::{self, BrushTool},
    ui::Shell,
    EditorState,
};
use crate::{
    renderer::Renderer,
    terrain::generator::{generate, GeneratorParams, Progress},
    AppResult,
};
use glam::{Vec2, Vec3};
use std::{path::PathBuf, time::Instant};

const FRAMES: usize = 120;
const FLY_FRAMES: usize = 180;
const MAX_WAIT: u32 = 900;
const DT: f32 = 1.0 / 60.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    StillHigh,
    StillLow,
    Fly,
    StrokeSmall,
    StrokeLarge,
    Settle,
}

struct Sample {
    gpu: [f64; 10],
    record: f64,
    update: f64,
    settle: f64,
    wall: f64,
}

pub struct Measure {
    kinds: Vec<Kind>,
    index: usize,
    waiting: bool,
    quiet: u32,
    frame: u32,
    samples: Vec<Sample>,
    center: Vec2,
    last_edit: Option<Instant>,
    settle_cpu: f64,
    settled_at: Option<f64>,
}

/// Flies 250 m above the ground, a third of the way up the map, facing north.
fn low_pose(shell: &mut Shell, state: &EditorState) {
    let side = state.map.side_m();
    let xz = Vec2::new(0.0, 0.30 * side);
    let y = state.map.height_at(xz).max(state.map.water_level) + 250.0;
    shell.camera.eye = Vec3::new(xz.x, y, xz.y);
    shell.camera.yaw = 0.0;
    shell.camera.pitch = -0.05;
    shell.camera.draw_distance = (2.0 * side).max(18_000.0);
}

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok()?.parse().ok()
}

fn mem(renderer: &Renderer, label: &str) {
    let (used, budget) = unsafe { renderer.video_memory() }.unwrap_or((0, 0));
    println!(
        "MEMPOINT {label} vram_used_mb={} vram_budget_mb={}",
        used >> 20,
        budget >> 20
    );
    std::thread::sleep(std::time::Duration::from_millis(900));
}

impl Measure {
    pub fn from_env() -> Option<Self> {
        std::env::var_os("RG_MEASURE")?;
        let which = std::env::var("RG_SCENARIOS").unwrap_or_else(|_| "all".into());
        let mut kinds = vec![Kind::StillHigh, Kind::StillLow, Kind::Fly];
        if which == "none" {
            kinds.clear();
        }
        if which == "all" || which == "stroke" {
            kinds.extend([Kind::StrokeSmall, Kind::StrokeLarge, Kind::Settle]);
        }
        Some(Self {
            kinds,
            index: 0,
            waiting: true,
            quiet: 0,
            frame: 0,
            samples: Vec::new(),
            center: Vec2::ZERO,
            last_edit: None,
            settle_cpu: 0.0,
            settled_at: None,
        })
    }

    /// Whether there is nothing to measure, so that the window only shows the
    /// generated map, for a capture.
    pub fn idle(&self) -> bool {
        self.kinds.is_empty()
    }

    pub unsafe fn prepare(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        state: &mut EditorState,
        renderer: &mut Renderer,
        shell: &mut Shell,
    ) -> AppResult<()> {
        if std::env::var_os("RG_MEASURE_MAX").is_some() {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
        let side_km = env_f32("RG_SIDE_KM").unwrap_or(5.0);
        let step_m = env_f32("RG_STEP_M").unwrap_or(side_km * 1000.0 / 512.0);
        println!("CONFIG side_km={side_km} step_m={step_m}");
        mem(renderer, "startup");
        let params = GeneratorParams {
            side_m: side_km * 1000.0,
            step_m,
            ..Default::default()
        };
        let t = Instant::now();
        let map = generate(&params, &Progress::default()).expect("generation was cancelled");
        println!(
            "GENERATE ms={:.0} cells={} step={:.3}",
            t.elapsed().as_secs_f64() * 1000.0,
            map.cells,
            map.step_m
        );
        if let Ok(path) = std::env::var("RG_FILE") {
            let path = PathBuf::from(path);
            let t = Instant::now();
            file::save(&map, &path)?;
            let save = t.elapsed().as_secs_f64() * 1000.0;
            let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
            let t = Instant::now();
            let again = file::load(&path)?;
            println!(
                "FILE save_ms={save:.0} load_ms={:.0} bytes={bytes} same_cells={}",
                t.elapsed().as_secs_f64() * 1000.0,
                again.cells == map.cells
            );
            let _ = std::fs::remove_file(&path);
        }
        state.map = map;
        let t = Instant::now();
        renderer.load_map(&state.map)?;
        println!("LOAD_MAP ms={:.0}", t.elapsed().as_secs_f64() * 1000.0);
        println!("FOREST trees_stands={:?}", renderer.forest_size());
        mem(renderer, "after_load");
        shell.frame_map(state);
        if std::env::var("RG_POSE").is_ok_and(|pose| pose == "low") {
            low_pose(shell, state);
        }
        let span = state.map.side_m().min(6_000.0);
        self.center = Vec2::new(0.0, 0.04 * span);
        Ok(())
    }

    fn begin(&mut self, shell: &mut Shell, state: &mut EditorState) {
        let kind = self.kinds[self.index];
        self.waiting = true;
        self.quiet = 0;
        self.frame = 0;
        self.samples.clear();
        match kind {
            Kind::Settle => {}
            Kind::StillHigh | Kind::StrokeSmall | Kind::StrokeLarge => {
                shell.frame_map(state);
            }
            Kind::StillLow => low_pose(shell, state),
            Kind::Fly => {}
        }
        if matches!(kind, Kind::StrokeSmall | Kind::StrokeLarge) {
            state.brush.enabled = true;
            state.brush.tool = BrushTool::Raise;
            state.brush.radius_m = if kind == Kind::StrokeSmall {
                100.0
            } else {
                800.0
            };
            state.brush.strength = 20.0;
            state.brush.falloff = 0.5;
        }
        if kind == Kind::Fly {
            // The still low pose just ended settled; no wait, the view moves.
            self.waiting = false;
        }
        println!("PHASE {kind:?} start");
    }

    pub fn before(&mut self, shell: &mut Shell, state: &mut EditorState) {
        if self.index >= self.kinds.len() {
            return;
        }
        if self.frame == 0 && self.samples.is_empty() && self.quiet == 0 && self.last_phase_fresh()
        {
            self.begin(shell, state);
        }
        let kind = self.kinds[self.index];
        if kind == Kind::StillHigh && !self.waiting && self.samples.is_empty() {
            println!("VIEW size={:?}", shell.scene_size);
        }
        match kind {
            Kind::Fly if !self.waiting => {
                let step = shell.camera.forward() * (300.0 * DT);
                shell.camera.eye += step;
            }
            Kind::StrokeSmall | Kind::StrokeLarge if !self.waiting => {
                let t = Instant::now();
                let rect = brush::apply(&mut state.map, &state.brush, self.center, DT);
                println!("BRUSH_APPLY ms={:.2}", t.elapsed().as_secs_f64() * 1000.0);
                state.mark_region(rect);
                self.last_edit = Some(Instant::now());
            }
            _ => {}
        }
    }

    fn last_phase_fresh(&self) -> bool {
        // `begin` runs once per phase, on its first frame.
        self.frame == 0 && self.quiet == 0 && self.samples.is_empty() && !self.started()
    }

    fn started(&self) -> bool {
        STARTED.with(|s| s.get()) == Some(self.index)
    }

    /// Returns true when every phase is done.
    pub fn after(
        &mut self,
        renderer: &Renderer,
        refining: bool,
        update_ms: f64,
        settle_ms: f64,
        wall_ms: f64,
    ) -> bool {
        if self.index >= self.kinds.len() {
            return true;
        }
        STARTED.with(|s| s.set(Some(self.index)));
        let kind = self.kinds[self.index];
        self.frame += 1;
        if self.waiting {
            self.quiet = if refining { 0 } else { self.quiet + 1 };
            if (self.quiet >= 5 && self.frame >= 30) || self.frame >= MAX_WAIT {
                println!(
                    "PHASE {kind:?} settled after {} frames{}",
                    self.frame,
                    if self.frame >= MAX_WAIT { " (cap)" } else { "" }
                );
                self.waiting = false;
                self.frame = 0;
            }
            if kind == Kind::Settle && self.settled_at.is_none() && !refining {
                self.settled_at = self.last_edit.map(|t| t.elapsed().as_secs_f64() * 1000.0);
                println!(
                    "SETTLE_LAG ms_since_last_edit={:.0}",
                    self.settled_at.unwrap_or(0.0)
                );
            }
            if kind == Kind::Settle {
                self.settle_cpu += settle_ms;
            }
            return false;
        }
        self.samples.push(Sample {
            gpu: renderer.last_gpu_ms,
            record: renderer.last_record_ms,
            update: update_ms,
            settle: settle_ms,
            wall: wall_ms,
        });
        let wanted = if kind == Kind::Fly {
            FLY_FRAMES
        } else {
            FRAMES
        };
        if self.samples.len() >= wanted {
            self.report(kind);
            if kind == Kind::StillHigh || kind == Kind::StrokeLarge {
                mem(renderer, &format!("after_{kind:?}"));
            }
            self.index += 1;
            self.frame = 0;
            self.quiet = 0;
            self.samples.clear();
            STARTED.with(|s| s.set(None));
            return self.index >= self.kinds.len();
        }
        false
    }

    fn report(&self, kind: Kind) {
        let n = self.samples.len();
        let mean = |f: &dyn Fn(&Sample) -> f64| self.samples.iter().map(f).sum::<f64>() / n as f64;
        let p95 = |f: &dyn Fn(&Sample) -> f64| {
            let mut v: Vec<f64> = self.samples.iter().map(f).collect();
            v.sort_by(|a, b| a.total_cmp(b));
            v[(n * 95 / 100).min(n - 1)]
        };
        let total = |s: &Sample| s.gpu.iter().sum::<f64>();
        let mut line = format!(
            "RESULT {kind:?} n={n} wall_mean={:.2} wall_p95={:.2} gpu_mean={:.2} gpu_p95={:.2} record_mean={:.2} update_mean={:.2} update_max={:.2} settle_mean={:.2}",
            mean(&|s| s.wall),
            p95(&|s| s.wall),
            mean(&total),
            p95(&total),
            mean(&|s| s.record),
            mean(&|s| s.update),
            self.samples.iter().map(|s| s.update).fold(0.0, f64::max),
            mean(&|s| s.settle),
        );
        let names = [
            "lod",
            "forest_draws",
            "anchor",
            "grass_gen",
            "shadows",
            "surfaces",
            "grass",
            "clouds",
            "lighting",
            "output",
        ];
        for (i, name) in names.iter().enumerate() {
            line += &format!(" {name}={:.3}", mean(&|s| s.gpu[i]));
        }
        println!("{line}");
    }
}

thread_local! {
    static STARTED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
