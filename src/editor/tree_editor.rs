//! The state of the tree editor: the parameters of the conifer, the mesh that
//! grew from them, and what the preview needs to draw it.
//!
//! The renderer draws the preview on the GPU (`renderer::tree_preview`); this
//! type only hands it the mesh, the camera and the size of the panel.

use crate::{
    renderer::TreePreviewFrame,
    trees::{
        model::{generate, TreeMesh},
        params::ConiferParams,
        view::{OrbitCamera, ViewSettings},
    },
};

pub struct TreeEditor {
    /// What the panel edits. The mesh follows it.
    pub params: ConiferParams,
    pub view: ViewSettings,
    pub camera: OrbitCamera,
    /// Whether the tree turns on its own.
    pub turntable: bool,
    grown: ConiferParams,
    mesh: TreeMesh,
    /// Changes with every mesh, so that the renderer knows when to upload it.
    mesh_serial: u64,
    /// The size of the preview panel in pixels, if the frame shows one.
    preview_size: Option<[u32; 2]>,
}

impl TreeEditor {
    pub fn new() -> Self {
        let params = ConiferParams::default();
        Self {
            params,
            view: ViewSettings::default(),
            camera: OrbitCamera::framing(params.height_m),
            turntable: false,
            grown: params,
            mesh: generate(&params),
            mesh_serial: 1,
            preview_size: None,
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

    /// Turns the tree if it is on the turntable and grows the mesh again if the
    /// parameters changed. `seconds` is the time since the last frame.
    pub fn update(&mut self, seconds: f32) {
        if self.turntable {
            self.camera.yaw += seconds.min(0.1) * 0.5;
        }
        if self.params != self.grown {
            self.params = self.params.clamped();
            self.grown = self.params;
            self.mesh = generate(&self.params);
            self.mesh_serial += 1;
        }
    }

    /// Tells where the preview is drawn this frame, in pixels.
    pub fn show_preview(&mut self, size: [u32; 2]) {
        self.preview_size = Some(size);
    }

    /// The preview has no panel this frame.
    pub fn hide_preview(&mut self) {
        self.preview_size = None;
    }

    /// What the renderer draws, if the preview has a panel.
    pub fn preview_frame(&self) -> Option<TreePreviewFrame<'_>> {
        self.preview_size.map(|size| TreePreviewFrame {
            size,
            mesh: &self.mesh,
            mesh_serial: self.mesh_serial,
            camera: self.camera,
            view: self.view,
            tone: self.params.tone,
        })
    }
}
