//! The state of the tree editor: the parameters of the conifer, the mesh that
//! grew from them, and the picture of the preview.
//!
//! The picture is made on the CPU (`trees::raster`) and handed to the renderer,
//! which shows it like any other image of the interface. While something moves,
//! the picture is cheap; it is drawn again with smoothing once the preview has
//! been still for a moment.

use crate::{
    renderer::PreviewPicture,
    trees::{
        model::{generate, TreeMesh},
        params::ConiferParams,
        raster::{render, Image, OrbitCamera, ViewSettings},
        texture::{needle_spray, Texture},
    },
};
use std::time::{Duration, Instant};

/// How long the preview stands still before it is drawn with smoothing.
const REFINE_AFTER: Duration = Duration::from_millis(150);
/// The largest picture, in pixels, that is smoothed. Bigger ones stay plain.
const MAX_SMOOTHED_PIXELS: u32 = 1_800_000;

/// What a picture was drawn from.
#[derive(Clone, Copy, PartialEq)]
struct Source {
    params: ConiferParams,
    camera: OrbitCamera,
    view: ViewSettings,
    size: [u32; 2],
}

struct Shown {
    source: Source,
    since: Instant,
    smoothed: bool,
}

pub struct TreeEditor {
    /// What the panel edits. The mesh follows it.
    pub params: ConiferParams,
    pub view: ViewSettings,
    pub camera: OrbitCamera,
    /// Whether the tree turns on its own.
    pub turntable: bool,
    /// Draws the smoothed picture without waiting for the preview to stand
    /// still, for a capture.
    pub smooth_at_once: bool,
    grown: ConiferParams,
    mesh: TreeMesh,
    texture: Texture,
    shown: Option<Shown>,
    image: Option<Image>,
    serial: u64,
}

impl TreeEditor {
    pub fn new() -> Self {
        let params = ConiferParams::default();
        Self {
            params,
            view: ViewSettings::default(),
            camera: OrbitCamera::framing(params.height_m),
            turntable: false,
            smooth_at_once: false,
            grown: params,
            mesh: generate(&params),
            texture: needle_spray(),
            shown: None,
            image: None,
            serial: 0,
        }
    }

    pub fn mesh(&self) -> &TreeMesh {
        &self.mesh
    }

    /// Puts the camera back to see the whole tree, from the side that it looks at.
    pub fn frame(&mut self) {
        let turn = self.camera.yaw;
        self.camera = OrbitCamera::framing(self.params.clamped().height_m);
        self.camera.yaw = turn;
    }

    /// Brings the mesh and the picture up to date for a preview of `size`
    /// pixels. `seconds` is the time since the last frame.
    pub fn refresh(&mut self, size: [u32; 2], seconds: f32) {
        if self.turntable {
            self.camera.yaw += seconds.min(0.1) * 0.5;
        }
        if self.params != self.grown {
            self.params = self.params.clamped();
            self.grown = self.params;
            self.mesh = generate(&self.params);
        }
        let source = Source {
            params: self.params,
            camera: self.camera,
            view: self.view,
            size,
        };
        let now = Instant::now();
        let smooth = match &mut self.shown {
            Some(shown) if shown.source == source => {
                let due = !shown.smoothed
                    && (self.smooth_at_once || now.duration_since(shown.since) >= REFINE_AFTER)
                    && size[0] * size[1] <= MAX_SMOOTHED_PIXELS;
                shown.smoothed |= due;
                if !due {
                    return;
                }
                2
            }
            _ => {
                self.shown = Some(Shown {
                    source,
                    since: now,
                    smoothed: false,
                });
                1
            }
        };
        self.image = Some(render(
            &self.mesh,
            &self.texture,
            self.params.tone,
            &self.camera,
            &self.view,
            size,
            smooth,
        ));
        self.serial += 1;
    }

    /// The picture that the last `refresh` left, for the renderer.
    pub fn picture(&self) -> Option<PreviewPicture<'_>> {
        self.image.as_ref().map(|image| PreviewPicture {
            size: image.size,
            rgba: &image.rgba,
            serial: self.serial,
        })
    }
}
