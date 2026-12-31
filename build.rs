use std::{env, ffi::OsString, fs, path::PathBuf, process::Command};

fn find_dxc() -> OsString {
    if let Some(path) = env::var_os("DXC_PATH") {
        return path;
    }
    if Command::new("dxc.exe").arg("-help").output().is_ok() {
        return "dxc.exe".into();
    }
    let kits = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
        .join("Windows Kits/10/bin");
    let mut versions: Vec<_> = fs::read_dir(kits)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let version: Vec<u32> = entry
                .file_name()
                .to_str()?
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            let path = entry.path().join("x64/dxc.exe");
            path.is_file().then_some((version, path))
        })
        .collect();
    versions.sort_by(|a, b| a.0.cmp(&b.0));
    versions
        .pop()
        .expect("Install Windows SDK with DXC, or set DXC_PATH to dxc.exe")
        .1
        .into()
}

/// Puts the DLLs of FSR, if `tools/fetch_fsr.ps1` got them, beside the program.
fn copy_fsr(out: &std::path::Path) {
    let source = PathBuf::from(".tooling/fsr");
    println!("cargo:rerun-if-changed={}", source.display());
    // OUT_DIR is somewhere in target/<profile>/build, at a depth that depends on Cargo.
    let in_build = |folder: &&std::path::Path| folder.ends_with("build");
    let Some(target) = out
        .ancestors()
        .find(in_build)
        .and_then(std::path::Path::parent)
    else {
        return;
    };
    for entry in fs::read_dir(source).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if entry.path().extension().is_some_and(|kind| kind == "dll") {
            // A running program holds its DLLs, which are then already there.
            if let Err(error) = fs::copy(entry.path(), target.join(&name)) {
                println!(
                    "cargo:warning={} was not copied: {error}",
                    name.to_string_lossy()
                );
            }
        }
    }
}

/// Puts the icon into the program. It is the resource 1, which is where the windows of
/// GPUI look for their icon.
fn embed_icon() {
    println!("cargo:rerun-if-changed=assets/app");
    embed_resource::compile("assets/app/rustgine.rc", embed_resource::NONE)
        .manifest_required()
        .expect("compile the icon with the resource compiler of the Windows SDK");
}

fn main() {
    embed_icon();
    println!("cargo:rerun-if-env-changed=DXC_PATH");
    println!("cargo:rerun-if-changed=shaders");
    let dxc = find_dxc();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    copy_fsr(&out);
    let entries = [
        ("wireframe_ps", "ps_6_0"),
        ("output_vs", "vs_6_0"),
        ("output_ps", "ps_6_0"),
        ("bloom_down_ps", "ps_6_0"),
        ("bloom_up_ps", "ps_6_0"),
        ("dof_prefilter_ps", "ps_6_0"),
        ("dof_gather_ps", "ps_6_0"),
        ("dof_tent_ps", "ps_6_0"),
        ("dof_composite_ps", "ps_6_0"),
        ("grass_vs", "vs_6_0"),
        ("grass_ps", "ps_6_0"),
        ("grass_plain_ps", "ps_6_0"),
        ("grass_ms", "ms_6_5"),
        ("grass_classify", "cs_6_0"),
        ("grass_scan", "cs_6_0"),
        ("grass_commands", "cs_6_0"),
        ("grass_scatter", "cs_6_0"),
        ("terrain_normals", "cs_6_0"),
        ("terrain_normal_mip", "cs_6_0"),
        ("terrain_vs", "vs_6_0"),
        ("terrain_ps", "ps_6_0"),
        ("deferred_ps", "ps_6_0"),
        ("god_rays_march_ps", "ps_6_0"),
        ("god_rays_ps", "ps_6_0"),
        ("clouds_ps", "ps_6_0"),
        ("clouds_fresh_ps", "ps_6_0"),
        ("clouds_reuse_ps", "ps_6_0"),
        ("water_ps", "ps_6_0"),
        ("cloud_shadow_ps", "ps_6_0"),
        ("horizon_table_ps", "ps_6_0"),
        ("road_vs", "vs_6_0"),
        ("road_ps", "ps_6_0"),
        ("land_vs", "vs_6_0"),
        ("land_ps", "ps_6_0"),
        ("model_vs", "vs_6_0"),
        ("model_posed_vs", "vs_6_0"),
        ("model_scattered_vs", "vs_6_0"),
        ("model_ps", "ps_6_0"),
        ("model_cutout_ps", "ps_6_0"),
        ("model_glass_ps", "ps_6_0"),
        ("model_glass_layered_ps", "ps_6_0"),
        ("transparency_weighted_ps", "ps_6_0"),
        ("transparency_layered_ps", "ps_6_0"),
        ("model_billboard_vs", "vs_6_0"),
        ("model_billboard_scattered_vs", "vs_6_0"),
        ("model_billboard_ps", "ps_6_0"),
        ("model_shadow_ps", "ps_6_0"),
        ("model_voxel_vs", "vs_6_0"),
        ("model_voxel_scattered_vs", "vs_6_0"),
        ("model_voxel_ps", "ps_6_0"),
        ("model_voxel_shadow_ps", "ps_6_0"),
        ("anchor_trees", "cs_6_0"),
        ("count_forest", "cs_6_0"),
        ("scan_forest", "cs_6_0"),
        ("scatter_forest", "cs_6_0"),
        ("parts_forest", "cs_6_0"),
        ("lake_vs", "vs_6_0"),
        ("lake_ps", "ps_6_0"),
        ("inland_vs", "vs_6_0"),
        ("overlay_vs", "vs_6_0"),
        ("overlay_ps", "ps_6_0"),
        ("preview_sky_vs", "vs_6_0"),
        ("preview_sky_ps", "ps_6_0"),
        ("preview_texture_vs", "vs_6_0"),
        ("preview_texture_ps", "ps_6_0"),
        ("model_preview_vs", "vs_6_0"),
        ("model_preview_ps", "ps_6_0"),
        ("model_preview_glass_ps", "ps_6_0"),
        ("model_preview_wire_ps", "ps_6_0"),
        ("model_preview_billboard_ps", "ps_6_0"),
        ("model_preview_billboard_vs", "vs_6_0"),
        ("model_preview_voxel_vs", "vs_6_0"),
        ("model_preview_voxel_ps", "ps_6_0"),
        ("tree_vs", "vs_6_0"),
        ("tree_ps", "ps_6_0"),
        ("tree_wire_ps", "ps_6_0"),
        ("tree_line_vs", "vs_6_0"),
        ("tree_line_ps", "ps_6_0"),
        ("guide_vs", "vs_6_0"),
        ("guide_ps", "ps_6_0"),
        ("guide_road_vs", "vs_6_0"),
        ("guide_road_ps", "ps_6_0"),
        ("motion_camera_ps", "ps_6_0"),
        ("motion_model_vs", "vs_6_0"),
        ("motion_posed_vs", "vs_6_0"),
        ("motion_model_ps", "ps_6_0"),
        ("picture_depth_ps", "ps_6_0"),
    ];
    // Every entry point is its own run of the compiler, and they do not depend
    // on each other: compile them all at once.
    let compile = |entry: &str, profile: &str| {
        let source = if entry == "deferred_ps"
            || entry == "horizon_table_ps"
            || entry.starts_with("cloud")
        {
            "shaders/deferred.hlsl"
        } else if entry == "water_ps" {
            "shaders/water.hlsl"
        } else if entry.ends_with("_forest") {
            "shaders/forest_cull.hlsl"
        } else if entry == "inland_vs" {
            "shaders/inland.hlsl"
        } else if entry.starts_with("road_") {
            "shaders/road.hlsl"
        } else if entry == "anchor_trees" {
            "shaders/forest_anchor.hlsl"
        } else if entry.starts_with("land_")
            || entry.starts_with("forest_")
            || entry.starts_with("lake_")
        {
            "shaders/scenery.hlsl"
        } else if entry.starts_with("preview_texture_") {
            "shaders/preview_texture.hlsl"
        } else if entry.starts_with("preview_") {
            "shaders/preview_sky.hlsl"
        } else if entry.starts_with("model_preview_") {
            "shaders/model_preview.hlsl"
        } else if entry.starts_with("model_") {
            "shaders/model.hlsl"
        } else if entry.starts_with("transparency_") {
            "shaders/transparency.hlsl"
        } else if entry.starts_with("god_rays_") {
            "shaders/god_rays.hlsl"
        } else if entry.starts_with("bloom_") {
            "shaders/bloom.hlsl"
        } else if entry.starts_with("motion_") || entry == "picture_depth_ps" {
            "shaders/motion.hlsl"
        } else if entry.starts_with("dof_") {
            "shaders/dof.hlsl"
        } else if entry.starts_with("guide_") {
            "shaders/guides.hlsl"
        } else if entry.starts_with("overlay_") {
            "shaders/overlay.hlsl"
        } else if entry.starts_with("tree_") {
            "shaders/tree_preview.hlsl"
        } else if entry.starts_with("grass_") && profile == "cs_6_0" {
            "shaders/grass_generate.hlsl"
        } else if entry.starts_with("grass_") {
            "shaders/grass.hlsl"
        } else if entry.starts_with("terrain_normal") {
            "shaders/terrain_normals.hlsl"
        } else if entry.starts_with("terrain_") {
            "shaders/terrain.hlsl"
        } else {
            "shaders/scene.hlsl"
        };
        let status = Command::new(&dxc)
            .args(["-nologo", "-WX", "-O3", "-T", profile, "-E", entry, "-Fo"])
            .arg(out.join(format!("{entry}.dxil")))
            .arg(source)
            .status()
            .expect("launch the DirectX Shader Compiler");
        assert!(status.success(), "DXC failed to compile {entry}");
    };
    std::thread::scope(|scope| {
        let compile = &compile;
        let jobs: Vec<_> = entries
            .into_iter()
            .map(|(entry, profile)| scope.spawn(move || compile(entry, profile)))
            .collect();
        for job in jobs {
            job.join().expect("a shader failed to compile");
        }
    });
}
