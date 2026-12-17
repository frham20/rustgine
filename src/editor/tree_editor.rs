//! The state of the tree editor: the parameters of the conifer, the mesh that
//! grew from them, and how the preview looks at it. The renderer draws the
//! preview from this.

use crate::{
    renderer::TreePreview,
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
    /// Changes with the mesh, so that the renderer knows to take it again.
    serial: u64,
    /// The size of the preview in pixels, once it has been shown.
    size: Option<[u32; 2]>,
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
            serial: 0,
            size: None,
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

    /// Brings the mesh and the camera up to date for a preview of `size`
    /// pixels. `seconds` is the time since the last frame.
    pub fn refresh(&mut self, size: [u32; 2], seconds: f32) {
        if self.turntable {
            self.camera.yaw += seconds.min(0.1) * 0.5;
        }
        if self.params != self.grown {
            self.params = self.params.clamped();
            self.grown = self.params;
            self.mesh = generate(&self.params);
            self.serial += 1;
        }
        self.size = Some(size);
    }

    /// What the renderer draws in the preview.
    pub fn preview(&self) -> Option<TreePreview<'_>> {
        self.size.map(|size| TreePreview {
            size,
            mesh: &self.mesh,
            serial: self.serial,
            tone: self.params.tone,
            camera: self.camera,
            view: self.view,
        })
    }
}
