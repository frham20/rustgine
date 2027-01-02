//! Frame-time measurements of the editor, for comparing builds. Set `RG_MEASURE=1`
//! to generate a map and time its passes, and see `docs/PERFORMANCE.md` for
//! the other variables: `RG_SIDE_KM`, `RG_STEP_M`, `RG_SCENARIOS` (`all`, `stroke`, `still` or
//! `none` for a capture), `RG_POSE=low`, `RG_FILE` and `RG_MEASURE_MAX`.

use super::{
    map_file as file, map_text,
    tools::{
        brush::{self, BrushTool},
        spline_tool::Mode,
        tree_tool,
    },
    ui::{play, SceneItem, Shell},
    EditorState,
};
use crate::{
    biomes::biome::Biome,
    renderer::{RenderMode, Renderer},
    roads::network::{Place, RoadNetwork, Style, Surface},
    scene::TransparencyQuality,
    terrain::{
        generator::{generate, GeneratorParams, Progress},
        ground::TilingMethod,
        map::TerrainMap,
    },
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
    /// Sows trees under a tool that goes around the map.
    Plant,
    /// Stands on the ground in Play mode.
    Play,
    /// Drags the point where the first road of `RG_ROADS` meets others.
    Roads,
}

struct Sample {
    gpu: [f64; 10],
    /// The test patch of the biome editor.
    patch: f64,
    record: f64,
    update: f64,
    settle: f64,
    wall: f64,
    ui: f64,
    /// Allocations and bytes allocated during the frame.
    allocations: (u64, u64),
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
    /// CPU time of the interface in the last frame, in milliseconds.
    pub ui_ms: f64,
    frame_allocations: (u64, u64),
    /// `RG_FLY_SHOT=frame:path`: a picture of this frame of the flight.
    fly_shot: Option<(usize, std::path::PathBuf)>,
}

/// `groups` times the same roads, a kilometre apart: a wide one that a side road, a road that
/// crosses it and two that leave at sharp angles meet, and that goes on as a narrow one.
fn test_roads(groups: usize) -> RoadNetwork {
    const APART_M: f32 = 1_000.0;
    let mut network = RoadNetwork::default();
    let across = (groups as f32).sqrt().ceil().max(1.0) as usize;
    for group in 0..groups {
        let cell = Vec2::new((group % across) as f32, (group / across) as f32);
        let middle = (cell - 0.5 * (across - 1) as f32) * APART_M;
        let ground = |x: f32, z: f32| Place::Ground(middle + Vec2::new(x, z));
        let like = |width_m, surface| Style {
            width_m,
            surface,
            ..Style::default()
        };
        let main = [
            (-380.0, -60.0),
            (-150.0, 20.0),
            (0.0, 0.0),
            (170.0, -40.0),
            (380.0, 50.0),
        ];
        let main = network.add(
            "Main",
            like(9.0, Surface::Asphalt),
            &main.map(|(x, z)| ground(x, z)),
        );
        let points = network.path(main).expect("it was added").points.clone();
        let mut add = |name, style, places: [Place; 3]| {
            network.add(name, style, &places);
        };
        let on = |at: usize| Place::Point(points[at]);
        let side = like(6.0, Surface::Gravel);
        add(
            "Side",
            side,
            [on(2), ground(60.0, 150.0), ground(20.0, 330.0)],
        );
        let cross = like(4.5, Surface::Dirt);
        add(
            "Cross",
            cross,
            [ground(230.0, -300.0), on(3), ground(120.0, 180.0)],
        );
        let fork = like(6.0, Surface::Asphalt);
        add(
            "Fork",
            fork,
            [on(1), ground(-280.0, 130.0), ground(-400.0, 330.0)],
        );
        add(
            "Fork",
            fork,
            [on(1), ground(-230.0, 180.0), ground(-200.0, 390.0)],
        );
        let narrow = like(5.0, Surface::Asphalt);
        add(
            "Narrow",
            narrow,
            [on(4), ground(430.0, 230.0), ground(260.0, 350.0)],
        );
    }
    network
}

/// Flies 250 m above the ground, a third of the way up the map, facing north.
fn low_pose(shell: &mut Shell, state: &EditorState) {
    let side = state.map.side_m();
    let xz = Vec2::new(0.0, 0.30 * side);
    let y = state.map.height_at(xz).max(state.map.water_level) + 250.0;
    shell.camera.eye = Vec3::new(xz.x, y, xz.y);
    shell.camera.yaw = 0.0;
    shell.camera.pitch = -0.05;
}

/// `RG_CAM=x,z,height,yaw,pitch` places the camera, over the pose of the phase.
fn env_camera(shell: &mut Shell, map: &TerrainMap) {
    if let Ok(cam) = std::env::var("RG_CAM") {
        let v: Vec<f32> = cam
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect();
        if let [x, z, height, yaw, pitch] = v[..] {
            shell.camera.eye = Vec3::new(x, height, z);
            shell.camera.yaw = yaw;
            shell.camera.pitch = pitch;
        }
    }
    // Looks at a place `s` metres along a road, from `distance` metres away. The yaw is
    // from the direction of the road.
    if let Ok(cam) = std::env::var("RG_ROAD_CAM") {
        let v: Vec<f32> = cam
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect();
        let [road, s, distance, yaw, pitch] = v[..] else {
            return;
        };
        let Some(line) = map.roads.shape().lines.get(road as usize) else {
            return;
        };
        let Some(station) = line.stations.iter().find(|station| station.s >= s) else {
            return;
        };
        let along = station.direction;
        shell.camera.yaw = along.x.atan2(-along.y) + yaw;
        shell.camera.pitch = pitch;
        shell.camera.eye =
            Vec3::new(station.at.x, station.y, station.at.y) - shell.camera.forward() * distance;
    }
}

/// What was allocated since the last call, with `--features alloc-stats`.
fn alloc_delta(last: &mut (u64, u64)) -> (u64, u64) {
    let now = crate::profiler::heap::made();
    let delta = (now.0 - last.0, now.1 - last.1);
    *last = now;
    delta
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
    /// Whether this run is a measurement.
    pub fn is_asked() -> bool {
        std::env::var_os("RG_MEASURE").is_some()
    }

    pub fn from_env() -> Option<Self> {
        if !Self::is_asked() {
            return None;
        }
        let which = std::env::var("RG_SCENARIOS").unwrap_or_else(|_| "all".into());
        let mut kinds = vec![Kind::StillHigh, Kind::StillLow, Kind::Fly];
        if which == "none" {
            kinds.clear();
        }
        if which == "plant" {
            kinds = vec![Kind::Plant, Kind::Settle];
        }
        if which == "roads" {
            kinds = vec![Kind::Roads, Kind::Settle];
        }
        if which == "play" {
            kinds = vec![Kind::Play];
        }
        if which == "all" || which == "stroke" {
            kinds.extend([Kind::StrokeSmall, Kind::StrokeLarge, Kind::Settle]);
        }
        Some(Self {
            fly_shot: std::env::var("RG_FLY_SHOT").ok().and_then(|v| {
                let (frame, path) = v.split_once(':')?;
                Some((frame.parse().ok()?, path.into()))
            }),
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
            ui_ms: 0.0,
            frame_allocations: (0, 0),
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
            seed: std::env::var("RG_SEED")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1),
            preset: match std::env::var("RG_PRESET").as_deref() {
                Ok("hills") => crate::terrain::generator::Preset::Hills,
                _ => crate::terrain::generator::Preset::default(),
            },
            vista: {
                use crate::terrain::vista::{VistaKind, VistaParams};
                let mut v = VistaParams::mountains();
                if let Ok(t) = std::env::var("RG_VISTA") {
                    let f: Vec<&str> = t.split(',').collect();
                    let n = |i: usize, d: f32| f.get(i).and_then(|x| x.parse().ok()).unwrap_or(d);
                    v.kind = match f[0] {
                        "hills" => VistaKind::Hills,
                        "flat" => VistaKind::Flat,
                        "water" => VistaKind::Water,
                        _ => VistaKind::Mountains,
                    };
                    v.seed = n(1, 0.0) as u32;
                    v.height = n(2, v.height);
                    v.scale = n(3, v.scale);
                    v.roughness = n(4, v.roughness);
                    v.blend = n(5, v.blend);
                    v.foot_m = n(6, v.foot_m);
                    v.depth_m = n(7, v.depth_m);
                    v.shore_m = n(8, v.shore_m);
                }
                v
            },
            ..Default::default()
        };
        let t = Instant::now();
        let map = if let Ok(f) = std::env::var("RG_LOAD") {
            let (m, entities) = file::load(std::path::Path::new(&f))?;
            state.entities = entities;
            println!("LOADED vista={:?} cells={}", m.vista, m.cells);
            m
        } else if std::env::var_os("RG_FLATMAP").is_some() {
            let mut m = TerrainMap::flat(params.side_m, params.step_m);
            // Hills of a kilometre, as many metres high as it says.
            let high = 0.5 * env_f32("RG_FLATMAP").unwrap_or(0.0);
            if high > 1.0 {
                m = TerrainMap::from_fn(params.side_m, params.step_m, m.water_level, |p| {
                    let waves = (p.x * 0.0061).sin() + (p.y * 0.0073 + p.x * 0.002).cos();
                    200.0 + high * (1.0 + 0.5 * waves)
                });
            }
            // The grass that is measured.
            m.ground.wear_on_base(Biome::default());
            m.vista = params.vista;
            m
        } else {
            let mut generated =
                generate(&params, &Progress::default()).expect("generation was cancelled");
            // A generated map has no biome: the grass that is measured is that of the
            // default one. It has no forest, which only models of a library grow.
            generated.ground.wear_on_base(Biome::default());
            generated
        };
        println!(
            "GENERATE ms={:.0} cells={} step={:.3}",
            t.elapsed().as_secs_f64() * 1000.0,
            map.cells,
            map.step_m
        );
        // As the Terrain properties do.
        let map = match env_f32("RG_SPACING") {
            Some(step_m) => {
                let t = Instant::now();
                let map = map.with_spacing(step_m);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                println!("SPACING ms={ms:.0} cells={}", map.cells);
                map
            }
            None => map,
        };
        // Tells whether two builds generate the same map.
        let hash = |values: &[f32]| {
            values
                .iter()
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, value| {
                    (hash ^ u64::from(value.to_bits())).wrapping_mul(0x0100_0000_01b3)
                })
        };
        println!("MAP_HASH heights={:016x}", hash(&map.heights));
        if let Ok(path) = std::env::var("RG_FILE") {
            let path = map_text::path_for(&PathBuf::from(path));
            let heights = map_text::heights_path(&path);
            let t = Instant::now();
            map_text::save(&map, &crate::ecs::world::World::default(), &path)?;
            let save = t.elapsed().as_secs_f64() * 1000.0;
            let size = |path| std::fs::metadata(path).map_or(0, |m| m.len());
            let bytes = size(&path) + size(&heights);
            let t = Instant::now();
            let again = file::load(&path)?.0;
            let load = t.elapsed().as_secs_f64() * 1000.0;
            let off_m = (again.heights.iter().zip(map.heights.iter()))
                .fold(0.0_f32, |off, (a, b)| off.max((a - b).abs()));
            println!(
                "FILE save_ms={save:.0} load_ms={load:.0} bytes={bytes} same_cells={} same_vista={} heights_off_mm={:.2} vista={:?}",
                again.cells == map.cells,
                again.vista == map.vista,
                off_m * 1000.0,
                again.vista
            );
            if std::env::var_os("RG_KEEP").is_none() {
                let _ = (std::fs::remove_file(&path), std::fs::remove_file(&heights));
            }
        }
        state.map = map;
        // `RG_ROADS=n`: n groups of roads that meet in every way, on a square grid.
        if let Some(groups) = env_f32("RG_ROADS") {
            let roads = test_roads(groups as usize);
            let t = Instant::now();
            state.map.set_roads(roads);
            println!(
                "ROADS ms={:.1} roads={} stations={}",
                t.elapsed().as_secs_f64() * 1000.0,
                state.map.roads.network().paths().len(),
                (state.map.roads.shape().lines.iter())
                    .map(|line| line.stations.len())
                    .sum::<usize>()
            );
        }
        // `RG_SELECT_ROAD=n`: the road n of those is selected, with the Edit tool. With no such
        // road, the Roads row is.
        if let Some(index) = env_f32("RG_SELECT_ROAD") {
            shell.selection = SceneItem::Roads;
            state.roads.set_mode(Mode::Edit);
            let road = state.map.roads.network().paths().get(index as usize);
            state.roads.select(road.map(|road| road.id));
        }
        // The same for the rivers.
        if let Some(index) = env_f32("RG_SELECT_RIVER") {
            shell.selection = SceneItem::Rivers;
            state.rivers.set_mode(Mode::Edit);
            let river = state.map.courses.network().paths().get(index as usize);
            state.rivers.select(river.map(|river| river.id));
        }
        let t = Instant::now();
        renderer.map().load_map(&state.map)?;
        println!("LOAD_MAP ms={:.0}", t.elapsed().as_secs_f64() * 1000.0);
        println!("FOREST trees_stands={:?}", renderer.forest_size());
        mem(renderer, "after_load");
        shell.frame_map(state);
        if std::env::var("RG_POSE").is_ok_and(|pose| pose == "low") {
            low_pose(shell, state);
        }
        env_camera(shell, &state.map);
        let eye = shell.camera.eye;
        println!(
            "CAMERA eye={eye:.1} ground={:.1}",
            state.map.height_at(Vec2::new(eye.x, eye.z))
        );
        if let Some(detail) = env_f32("RG_DETAIL") {
            *renderer.terrain_detail() = detail as u32;
        }
        // 1 for the wireframe over the scene, 2 for the wireframe alone.
        shell.render_mode = match env_f32("RG_WIREFRAME") {
            Some(1.0) => RenderMode::WireframeOverlay,
            Some(2.0) => RenderMode::WireframeOnly,
            _ => RenderMode::Normal,
        };
        // The elevation and the azimuth of the Sun, in degrees.
        if let Ok(sun) = std::env::var("RG_SUN") {
            let look = renderer.look();
            for (value, set) in [&mut look.sun_elevation, &mut look.sun_azimuth]
                .into_iter()
                .zip(sun.split(',').filter_map(|x| x.trim().parse().ok()))
            {
                *value = set;
            }
        }
        // A preset of the sky, by its name with dashes for spaces.
        if let Ok(name) = std::env::var("RG_CLOUDS") {
            let found = crate::clouds::PRESETS
                .iter()
                .find(|preset| preset.name.replace(' ', "-").eq_ignore_ascii_case(&name));
            match found {
                Some(preset) => renderer.clouds().layers = preset.layers,
                None => eprintln!("RG_CLOUDS: no preset is named {name}"),
            }
        }
        if let Ok(l) = std::env::var("RG_LOOK") {
            let v: Vec<f32> = l.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if let Some(&cover) = v.get(4) {
                renderer.clouds().layers[0].cover = cover;
            }
            let look = renderer.look();
            for (value, set) in [
                Some(&mut look.sun_size),
                Some(&mut look.sun_glow),
                Some(&mut look.haze),
                Some(&mut look.sky_depth),
                None,
                Some(&mut look.bloom),
                Some(&mut look.starburst),
                Some(&mut look.vignette),
                Some(&mut look.grain),
                Some(&mut look.ray_softness),
                Some(&mut look.curvature),
            ]
            .into_iter()
            .zip(v)
            {
                if let Some(value) = value {
                    *value = set;
                }
            }
        }
        // The quality of the transparency, by the first word of its name in the panel.
        if let Ok(name) = std::env::var("RG_TRANSPARENCY") {
            let names = ["low", "medium", "high", "ultra"];
            match names.iter().position(|&known| known == name) {
                Some(at) => {
                    let mut transparency = renderer.transparency();
                    transparency.quality = TransparencyQuality::ALL[at];
                    unsafe { renderer.set_transparency(transparency)? };
                }
                None => eprintln!("RG_TRANSPARENCY: low, medium, high or ultra"),
            }
        }
        if let Ok(off) = std::env::var("RG_OFF") {
            for name in off.split(',') {
                match name.trim() {
                    "clouds" => renderer.effects().clouds = false,
                    "god_rays" => renderer.effects().god_rays = false,
                    "lights" => renderer.effects().lights = false,
                    "particles" => renderer.effects().particles = false,
                    "transparency" => {
                        let mut transparency = renderer.transparency();
                        transparency.enabled = false;
                        if let Err(error) = unsafe { renderer.set_transparency(transparency) } {
                            eprintln!("Transparency change failed: {error}");
                        }
                    }
                    "dof" => renderer.dof().enabled = false,
                    "ocean" => renderer.ocean().enabled = false,
                    "details" => {
                        for layer in &mut state.map.ground.layers {
                            for detail in &mut layer.details {
                                detail.enabled = false;
                            }
                        }
                    }
                    "hex" => {
                        for layer in &mut state.map.ground.layers {
                            layer.tiling.method = TilingMethod::Shifted;
                        }
                    }
                    "grass" => {
                        if let Some(grass) = renderer.grass_settings() {
                            grass.enabled = false;
                        }
                    }
                    _ => {}
                }
            }
        }
        // `RG_LIGHTS=count,range_m,intensity`: point lights lying in a spiral over
        // the map, three metres over the ground (range 250 m, intensity 50).
        if let Ok(lights) = std::env::var("RG_LIGHTS") {
            let v: Vec<f32> = lights
                .split(',')
                .filter_map(|x| x.trim().parse().ok())
                .collect();
            let count = v.first().copied().unwrap_or(0.0) as usize;
            let (range, intensity) = (
                v.get(1).copied().unwrap_or(250.0),
                v.get(2).copied().unwrap_or(50.0),
            );
            let reach = 0.4 * state.map.side_m();
            for i in 0..count {
                let t = (i as f32 + 0.5) / count as f32;
                let angle = i as f32 * 2.4;
                let spot = glam::Vec2::new(angle.cos(), angle.sin()) * (reach * t.sqrt());
                let position = glam::Vec3::new(spot.x, state.map.height_at(spot) + 3.0, spot.y);
                let world = state.edit_entities();
                if let Ok(id) = world.spawn(
                    &format!("Light {}", i + 1),
                    crate::ecs::transform::Transform::at(position),
                    None,
                ) {
                    world.insert(
                        id,
                        crate::ecs::component::Light {
                            color: [1.0, 0.85, 0.6],
                            intensity,
                            range_m: range,
                            ..Default::default()
                        },
                    );
                }
            }
        }
        // `RG_MODEL=name,count,spacing_m`: copies of a model of the library, on a square
        // grid around the middle of the map, on the ground. The Asset Library opens it.
        if let Ok(value) = std::env::var("RG_MODEL") {
            let mut words = value.split(',').map(str::trim);
            let name = words.next().unwrap_or_default();
            let count: usize = words.next().and_then(|w| w.parse().ok()).unwrap_or(1);
            let spacing: f32 = words.next().and_then(|w| w.parse().ok()).unwrap_or(10.0);
            let found = state.models.entries().iter().find(|e| e.name == name);
            let model = found.map(|entry| entry.id);
            match model {
                Some(id) => state.models.select(id),
                None => eprintln!("RG_MODEL: the library has no model named {name}"),
            }
            let side = (count as f32).sqrt().ceil() as usize;
            for i in 0..count {
                let place = Vec2::new((i % side) as f32, (i / side) as f32);
                let spot = (place - 0.5 * (side as f32 - 1.0)) * spacing;
                let position = Vec3::new(spot.x, state.map.height_at(spot), spot.y);
                let world = state.edit_entities();
                if let Ok(id) = world.spawn(
                    &format!("Model {}", i + 1),
                    crate::ecs::transform::Transform::at(position),
                    None,
                ) {
                    let model = crate::ecs::component::Model {
                        model,
                        ..Default::default()
                    };
                    world.insert(id, model);
                }
            }
        }
        // `RG_OCEAN=wind,direction,swell,choppiness`: the waves of the sea, leading values
        // suffice.
        if let Ok(sea) = std::env::var("RG_OCEAN") {
            let ocean = renderer.ocean();
            for (value, set) in [
                &mut ocean.wind_speed,
                &mut ocean.wind_direction,
                &mut ocean.swell,
                &mut ocean.choppiness,
            ]
            .into_iter()
            .zip(sea.split(',').filter_map(|x| x.trim().parse().ok()))
            {
                *value = set;
            }
        }
        if let Ok(w) = std::env::var("RG_WATER") {
            let v: Vec<f32> = w.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            let water = renderer.water();
            match v[..] {
                [absorption, visibility, refraction, reflect] => {
                    water.absorption = absorption;
                    water.visibility = visibility;
                    water.refraction = refraction;
                    water.reflect = reflect > 0.5;
                }
                _ => eprintln!("RG_WATER: four numbers are needed"),
            }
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
            Kind::Settle | Kind::Roads => {}
            Kind::StillHigh | Kind::StrokeSmall | Kind::StrokeLarge | Kind::Plant => {
                shell.frame_map(state);
            }
            Kind::StillLow => low_pose(shell, state),
            Kind::Play => {
                low_pose(shell, state);
                play::start(state, shell);
            }
            Kind::Fly => {}
        }
        if kind == Kind::StillHigh || kind == Kind::StillLow {
            env_camera(shell, &state.map);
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
        if self.waiting {
            // Only the frames that are timed count.
            alloc_delta(&mut self.frame_allocations);
        }
        let kind = self.kinds[self.index];
        if kind == Kind::StillHigh && !self.waiting && self.samples.is_empty() {
            println!("VIEW size={:?}", shell.pane.size);
        }
        match kind {
            Kind::Fly if !self.waiting => {
                let step = shell.camera.forward() * (300.0 * DT);
                shell.camera.eye += step;
            }
            Kind::Plant if !self.waiting => {
                let t = Instant::now();
                let angle = self.samples.len() as f32 * 0.07;
                let center = self.center + 250.0 * Vec2::from_angle(angle);
                tree_tool::plant_at(state, center);
                println!("PLANT_APPLY ms={:.2}", t.elapsed().as_secs_f64() * 1000.0);
                self.last_edit = Some(Instant::now());
            }
            Kind::Roads if !self.waiting => {
                let network = state.map.roads.network();
                let dragged = network.paths().first().map(|road| road.points[1]);
                let Some((id, point)) =
                    dragged.and_then(|id| Some((id, network.points().get(&id)?)))
                else {
                    return;
                };
                // Around a circle, faster than a hand would.
                let angle = self.samples.len() as f32 * 0.05;
                let at = point.position + 1.5 * Vec2::from_angle(angle);
                let t = Instant::now();
                state.edit_roads(|network| {
                    if let Some(point) = network.point_mut(id) {
                        point.position = at;
                    }
                });
                println!("ROADS_APPLY ms={:.2}", t.elapsed().as_secs_f64() * 1000.0);
                self.last_edit = Some(Instant::now());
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

    /// Where to save a picture of the frame that is drawn, if it is the frame
    /// of the flight that `RG_FLY_SHOT` names.
    pub fn fly_shot(&self) -> Option<&std::path::Path> {
        let (frame, path) = self.fly_shot.as_ref()?;
        (self.kinds.get(self.index) == Some(&Kind::Fly)
            && !self.waiting
            && self.samples.len() == *frame)
            .then_some(path.as_path())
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
            patch: renderer.last_patch_ms,
            record: renderer.last_record_ms,
            update: update_ms,
            settle: settle_ms,
            wall: wall_ms,
            ui: self.ui_ms,
            allocations: alloc_delta(&mut self.frame_allocations),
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
            "RESULT {kind:?} n={n} wall_mean={:.2} wall_p95={:.2} gpu_mean={:.2} gpu_p95={:.2} patch_mean={:.2} record_mean={:.2} update_mean={:.2} update_max={:.2} settle_mean={:.2} ui_mean={:.2}",
            mean(&|s| s.wall),
            p95(&|s| s.wall),
            mean(&total),
            p95(&total),
            mean(&|s| s.patch),
            mean(&|s| s.record),
            mean(&|s| s.update),
            self.samples.iter().map(|s| s.update).fold(0.0, f64::max),
            mean(&|s| s.settle),
            mean(&|s| s.ui),
        );
        let names = [
            "forest_draws",
            "anchor",
            "grass_gen",
            "shadows",
            "surfaces",
            "grass",
            "ground",
            "clouds",
            "lighting",
            "output",
        ];
        for (i, name) in names.iter().enumerate() {
            line += &format!(" {name}={:.3}", mean(&|s| s.gpu[i]));
        }
        line += &format!(
            " allocs_mean={:.0} alloc_kb_mean={:.1}",
            mean(&|s| s.allocations.0 as f64),
            mean(&|s| s.allocations.1 as f64 / 1024.0)
        );
        println!("{line}");
    }
}

thread_local! {
    static STARTED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
