//! Whole-map generation: base relief, erosion and hydrology. It runs on a worker
//! thread, uses rayon, and gives the same map for the same parameters. The
//! water of a map is derived from the same drainage and hollows.

pub mod base;
mod detail;
pub mod erosion;
pub mod hydrology;

use super::{
    map::{flow_factor, grid_for, TerrainMap},
    vista::VistaParams,
};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Preset {
    #[default]
    HighMountains,
    Hills,
    Plateau,
}

#[derive(Clone)]
pub struct GeneratorParams {
    pub seed: u32,
    pub side_m: f32,
    pub step_m: f32,
    pub preset: Preset,
    /// Height between the lowest and highest ground before erosion.
    pub relief_m: f32,
    pub water_level: f32,
    pub erosion: erosion::ErosionParams,
    pub rivers: hydrology::RiverParams,
    /// What lies beyond the edge of the map, and for water, how the map falls
    /// under it.
    pub vista: VistaParams,
}

/// The size of a generated map that the panel starts with.
const DEFAULT_SIDE_M: f32 = 5_000.0;
const DEFAULT_STEP_M: f32 = 2.0;

impl Default for GeneratorParams {
    fn default() -> Self {
        Self {
            seed: 1,
            side_m: DEFAULT_SIDE_M,
            step_m: DEFAULT_STEP_M,
            preset: Preset::default(),
            relief_m: 900.0,
            water_level: 165.0,
            erosion: erosion::ErosionParams::default(),
            rivers: hydrology::RiverParams::default(),
            vista: VistaParams::default(),
        }
    }
}

/// Shared between the worker thread and the interface.
#[derive(Default)]
pub struct Progress {
    permille: AtomicU32,
    cancelled: AtomicBool,
}

impl Progress {
    pub fn set(&self, fraction: f32) {
        let permille = (fraction.clamp(0.0, 1.0) * 1000.0) as u32;
        self.permille.store(permille, Ordering::Relaxed);
    }

    pub fn fraction(&self) -> f32 {
        self.permille.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Long stages check this and return early.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// Returns `None` if the generation was cancelled.
pub fn generate(params: &GeneratorParams, progress: &Progress) -> Option<TerrainMap> {
    // Dense maps are shaped on a coarser grid, then refined.
    let (cells, step_m) = grid_for(params.side_m, params.step_m);
    let factor = flow_factor(cells, step_m);
    let coarse_m = step_m * factor as f32;
    let mut map = TerrainMap::on_grid(cells / factor, coarse_m, params.water_level, |_| 0.0);
    map.vista = params.vista.clamped();
    let mut clock = StageClock::new();
    base::shape(&mut map, params, progress);
    clock.stage("shape");
    let mut sediment = erosion::erode(&mut map, &params.erosion, params.seed, progress);
    clock.stage("erosion");
    let lake_depth = params.erosion.lake_depth_m;
    let rivers = hydrology::route(
        &mut map,
        &mut sediment,
        &params.rivers,
        lake_depth,
        progress,
    );
    clock.stage("hydrology");
    if progress.is_cancelled() {
        return None;
    }
    if factor > 1 {
        detail::refine(&mut map, &sediment, factor, params.seed, &rivers);
        clock.stage("detail");
    }
    // Their channels are dug into the ground as it now is.
    map.set_rivers(rivers);
    clock.stage("rivers");
    progress.set(1.0);
    Some(map)
}

/// Prints how long each stage of a generation took, when `RG_MEASURE` is set.
pub(super) struct StageClock(Option<std::time::Instant>);

impl StageClock {
    pub(super) fn new() -> Self {
        Self(std::env::var_os("RG_MEASURE").map(|_| std::time::Instant::now()))
    }

    pub(super) fn stage(&mut self, name: &str) {
        if let Some(started) = &mut self.0 {
            println!(
                "GEN_STAGE {name} ms={:.0}",
                started.elapsed().as_secs_f64() * 1000.0
            );
            *started = std::time::Instant::now();
        }
    }
}
