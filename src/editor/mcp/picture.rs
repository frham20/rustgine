//! The pictures that a client is shown: what the views of the editor draw, and the map
//! seen from above.

use super::{args::Args, Answer, Context, Outcome, Pending};
use crate::{
    editor::ui::Workspace,
    mcp::{Content, Reply},
    renderer::{Grabbed, Pixels},
    terrain::map::TerrainMap,
};
use glam::{Vec2, Vec3};
use std::time::Instant;

const DEFAULT_WIDTH: u32 = 1280;
/// The side of the picture of the map, in pixels.
const MAP_SIDE: u32 = 768;

fn png(size: [u32; 2], rgb: &[u8]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size[0], size[1]);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let failed = |error| format!("Could not make the picture: {error}");
    let mut writer = encoder.write_header().map_err(failed)?;
    writer.write_image_data(rgb).map_err(failed)?;
    writer.finish().map_err(failed)?;
    Ok(bytes)
}

/// The picture at most `width` pixels wide, each pixel the mean of the ones that it
/// stands for.
fn shrunk(picture: Pixels, width: u32) -> Pixels {
    let from = picture.size.map(|side| side as usize);
    let to_width = (width.max(1) as usize).min(from[0]);
    if to_width == from[0] {
        return picture;
    }
    let to = [to_width, (from[1] * to_width / from[0]).max(1)];
    // Where the pixels of one of the smaller picture begin and end along a side.
    let span =
        |at: usize, side: usize| at * from[side] / to[side]..(at + 1) * from[side] / to[side];
    let mut rgb = Vec::with_capacity(to[0] * to[1] * 3);
    for y in 0..to[1] {
        for x in 0..to[0] {
            let mut sum = [0u32; 3];
            let mut count = 0;
            for line in span(y, 1) {
                for column in span(x, 0) {
                    let pixel = &picture.rgb[(line * from[0] + column) * 3..][..3];
                    for (sum, &value) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(value);
                    }
                    count += 1;
                }
            }
            rgb.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    Pixels {
        size: to.map(|side| side as u32),
        rgb,
    }
}

pub fn ask(context: &mut Context, args: Args) -> Answer {
    args.only(&["view", "max_width"])?;
    let what = match args.text("view")?.unwrap_or("scene") {
        "scene" => Grabbed::Scene,
        "asset" if context.shell.library.workspace == Workspace::Biomes => Grabbed::Patch,
        "asset" => Grabbed::Preview,
        "tree" => Grabbed::Tree,
        _ => return Err("`view` is scene, asset or tree.".into()),
    };
    let width = args.count("max_width")?.unwrap_or(DEFAULT_WIDTH);
    Ok(Outcome::Later(Pending::Picture {
        what,
        width: width.clamp(64, 4096),
        frames: 0,
        since: Instant::now(),
    }))
}

/// The answer to `ask`. `changing` says that the scene had not settled.
pub fn take(context: Context, what: Grabbed, width: u32, changing: bool) -> Result<Reply, String> {
    let hidden = match what {
        Grabbed::Scene => context.shell.pane.rect.is_none(),
        Grabbed::Patch | Grabbed::Preview => context.shell.library.pane.rect.is_none(),
        Grabbed::Tree => context.shell.tree_editor.pane.rect.is_none(),
    };
    let picture = if hidden {
        None
    } else {
        // The renderer is between two frames.
        unsafe { context.renderer.grab(what) }.map_err(|error| error.to_string())?
    };
    let picture = picture.ok_or(match what {
        Grabbed::Scene => "The view of the scene is not shown.",
        Grabbed::Tree => "The Tree Editor shows no preview. Open a tree with show_asset first.",
        _ => "The Asset Library shows no preview. Open an asset with show_asset first.",
    })?;
    let picture = shrunk(picture, width);
    let mut reply = Reply {
        content: vec![Content::Png(png(picture.size, &picture.rgb)?)],
        failed: false,
    };
    if changing {
        reply.content.push(Content::Text(
            "The view was still changing when this was taken.".into(),
        ));
    }
    Ok(reply)
}

/// The colour of dry ground at `height`, from the lowest to the highest of the map.
fn ramp(height: f32) -> Vec3 {
    const STOPS: [[f32; 3]; 4] = [
        [86.0, 122.0, 66.0],
        [150.0, 134.0, 90.0],
        [136.0, 128.0, 120.0],
        [240.0, 240.0, 244.0],
    ];
    let at = height.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let below = (at as usize).min(STOPS.len() - 2);
    Vec3::from(STOPS[below]).lerp(Vec3::from(STOPS[below + 1]), at - below as f32)
}

/// The map seen from above, north at the top, lit from the north-west.
pub fn map_view(map: &TerrainMap) -> Result<Vec<u8>, String> {
    let side_m = map.side_m();
    let texel = side_m / MAP_SIDE as f32;
    let at = |i: u32| (i as f32 + 0.5) * texel - 0.5 * side_m;
    let (low, high) = map
        .heights
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), &h| {
            (low.min(h), high.max(h))
        });
    let low = low.max(map.water_level);
    // A nearly flat map is not stretched over every colour.
    let range = (high - low).max(100.0);
    let light = Vec3::new(-1.0, 1.4, -1.0).normalize();
    let mut rgb = Vec::with_capacity((MAP_SIDE * MAP_SIDE * 3) as usize);
    for j in 0..MAP_SIDE {
        for i in 0..MAP_SIDE {
            let p = Vec2::new(at(i), at(j));
            let height = map.height_at(p);
            let color = if height < map.water_level {
                let depth = ((map.water_level - height) / 60.0).clamp(0.0, 1.0);
                Vec3::new(88.0, 140.0, 180.0).lerp(Vec3::new(24.0, 52.0, 96.0), depth)
            } else {
                let dx = map.height_at(p + Vec2::X * texel) - map.height_at(p - Vec2::X * texel);
                let dz = map.height_at(p + Vec2::Y * texel) - map.height_at(p - Vec2::Y * texel);
                let normal = Vec3::new(-dx, 2.0 * texel, -dz).normalize();
                let shade = 0.35 + 0.85 * normal.dot(light).max(0.0);
                ramp((height - low) / range) * shade
            };
            rgb.extend(color.to_array().map(|c| c.clamp(0.0, 255.0) as u8));
        }
    }
    let side = MAP_SIDE as i64;
    for tree in &map.trees.placed {
        let [x, y] = ((tree.position + Vec2::splat(0.5 * side_m)) / texel)
            .to_array()
            .map(|v| v as i64);
        for (x, y) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
            if (0..side).contains(&x) && (0..side).contains(&y) {
                let at = (y * side + x) as usize * 3;
                rgb[at..at + 3].copy_from_slice(&[18, 46, 24]);
            }
        }
    }
    png([MAP_SIDE, MAP_SIDE], &rgb)
}
