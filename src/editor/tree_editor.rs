//! The state of the tree editor: the parameters of the conifer, the mesh and the
//! materials that grew from them, how the preview looks at it, the saved trees and
//! the export. The renderer draws the preview from this.

use super::asset_folder::AssetFolder;
use crate::{
    ecs::id::MaterialId,
    renderer::TreePreview,
    trees::{
        bark::Assigned,
        model::{generate, Detail, TreeMesh},
        params::ConiferParams,
        texture::Materials,
        usd,
        view::{OrbitCamera, ViewSettings},
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct TreeEditor {
    /// What the panel edits. The mesh follows it.
    pub params: ConiferParams,
    pub view: ViewSettings,
    pub camera: OrbitCamera,
    /// Whether the tree turns on its own.
    pub turntable: bool,
    /// The level of detail that the preview shows.
    pub detail: Detail,
    pub library: AssetFolder<ConiferParams>,
    /// Set by the Export button: the file is chosen and written after the frame.
    pub export_asked: bool,
    /// The last file that was exported.
    pub exported: Option<PathBuf>,
    /// What the last export wrote.
    pub export_report: Option<String>,
    /// What the mesh was grown from.
    grown: (ConiferParams, Detail, u64),
    mesh: TreeMesh,
    materials: Materials,
    materials_key: (([f32; 3], [Option<MaterialId>; 2]), u64),
    /// Where the materials of the library and their textures are.
    content: Option<PathBuf>,
    /// Changes when a material of the library that the tree wears does.
    pub bark_stamp: u64,
    /// Changes with the mesh, so that the renderer knows to take it again.
    serial: u64,
    /// The size of the preview in pixels, once it has been shown.
    size: Option<[u32; 2]>,
}

impl TreeEditor {
    /// `content` is the content folder, where its library is.
    pub fn new(content: Option<PathBuf>) -> Self {
        let params = ConiferParams::default();
        Self {
            params,
            view: ViewSettings::default(),
            camera: OrbitCamera::framing(params.height_m),
            turntable: false,
            detail: Detail::Full,
            library: AssetFolder::new(content.clone()),
            export_asked: false,
            exported: None,
            export_report: None,
            grown: (params, Detail::Full, 0),
            mesh: generate(&params, Detail::Full),
            materials: Materials::new(&params, [None, None]),
            materials_key: (Materials::key(&params), 0),
            content,
            bark_stamp: 0,
            serial: 0,
            size: None,
        }
    }

    /// The tree as its file keeps it, with its values in their ranges.
    pub fn tree(&self) -> ConiferParams {
        self.params.clamped()
    }

    /// Edits a tree of the library in place of the last one.
    pub fn show(&mut self, tree: ConiferParams) {
        self.params = tree;
        self.export_report = None;
        self.frame();
    }

    /// The content folder, where the materials of the trees are.
    pub fn content(&self) -> Option<&Path> {
        self.content.as_deref()
    }

    /// The mesh that the preview shows.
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
        if (self.params, self.detail, self.bark_stamp) != self.grown {
            self.params = self.params.clamped();
            self.grown = (self.params, self.detail, self.bark_stamp);
            self.grow();
            self.serial += 1;
        }
        self.size = Some(size);
    }

    fn grow(&mut self) {
        let key = (Materials::key(&self.params), self.bark_stamp);
        if key != self.materials_key {
            let assigned = Assigned::of(self.content.as_deref(), &self.params);
            let bark = assigned.map(|bark| bark.map(Assigned::bark));
            self.materials = Materials::new(&self.params, bark);
            self.materials_key = key;
        }
        self.mesh = generate(&self.params, self.detail);
        self.mesh.tile_bark(self.materials.tiling());
    }

    /// What the renderer draws in the preview.
    pub fn preview(&self) -> Option<TreePreview<'_>> {
        let size = self.size.filter(|_| self.library.opened().is_some())?;
        Some(TreePreview {
            size,
            mesh: &self.mesh,
            serial: self.serial,
            cards: &self.materials.needles.color,
            bark: &self.materials.bark,
            camera: self.camera,
            view: self.view,
        })
    }

    /// Writes the tree to a `.usdz` file.
    pub fn export_to(&mut self, path: &Path) -> Result<(), String> {
        let content = self.content.as_deref();
        let package = write_usdz(&self.params, content, path)?;
        let levels: Vec<String> = package
            .levels
            .iter()
            .map(|(name, triangles)| format!("{name} {triangles}"))
            .collect();
        let name = path.file_name().unwrap_or(path.as_os_str());
        self.export_report = Some(format!(
            "Saved {} ({} KB). Triangles: {}.",
            name.to_string_lossy(),
            package.bytes.len().div_ceil(1024),
            levels.join(", ")
        ));
        self.exported = Some(path.to_path_buf());
        Ok(())
    }
}

/// Writes a tree to a `.usdz` file, with the materials of the content folder `content`
/// on its bark.
pub fn write_usdz(
    params: &ConiferParams,
    content: Option<&Path>,
    path: &Path,
) -> Result<usd::Package, String> {
    let bark = Assigned::of(content, params).map(|bark| bark.map(Assigned::bark));
    let package = usd::package(params, bark).map_err(|error| error.to_string())?;
    // Beside the file first, so that a failure does not lose the old one.
    let partial = path.with_extension("partial");
    fs::write(&partial, &package.bytes)
        .and_then(|()| fs::rename(&partial, path))
        .map_err(|error| error.to_string())?;
    Ok(package)
}
