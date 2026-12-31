//! The tool that reads the profiler: what the frames spend on the GPU, the CPU and the
//! memory.

use super::{args::Args, Answer, Context, Outcome};
use crate::profiler::{
    self,
    heap::{self, Tag},
    memory::{self, Category},
    stats::{cpu_rows, gpu_rows, gpu_split, spread, GpuCategory, Row, Spread},
    trace, Client,
};
use serde_json::{json, Value};

/// The zones and the resources that an answer lists, at most.
const MOST: usize = 30;

/// Two decimals say enough.
fn round(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

fn times(spread: Spread) -> Value {
    json!({ "mean_ms": round(spread.mean), "p95_ms": round(spread.p95), "max_ms": round(spread.max) })
}

fn zone(row: &Row) -> Value {
    let mut zone = json!({
        "zone": row.path,
        "mean_ms": round(row.total_ms),
        "own_ms": round(row.own_ms),
        "p95_ms": round(row.p95_ms),
        "max_ms": round(row.max_ms),
        "calls": round(row.calls),
    });
    if !row.track.is_empty() {
        zone["thread"] = row.track.clone().into();
        zone["allocations"] = round(row.allocations).into();
    }
    if row.wait {
        zone["wait"] = true.into();
    }
    if let Some(work) = row.work {
        zone["draws"] = work.draws.into();
        zone["triangles"] = work.triangles.into();
        zone["pixels"] = work.pixels.into();
    }
    zone
}

fn summary() -> Result<Value, String> {
    let frames = profiler::frames();
    if frames.is_empty() {
        return Err("Nothing has been recorded. Use action start, then ask again.".into());
    }
    let known = frames.iter().filter(|frame| !frame.gpu.is_empty()).count();
    let mut categories = [0.0f32; GpuCategory::ALL.len()];
    for frame in &frames {
        for (sum, value) in categories.iter_mut().zip(gpu_split(frame)) {
            *sum += value / known.max(1) as f32;
        }
    }
    let by_category: serde_json::Map<String, Value> = GpuCategory::ALL
        .into_iter()
        .zip(categories)
        .map(|(category, value)| (category.name().to_owned(), round(value).into()))
        .collect();
    Ok(json!({
        "frames": frames.len(),
        "recording": profiler::recording(),
        "frame": times(spread(frames.iter().map(|frame| frame.ms()))),
        "gpu": times(spread(frames.iter().filter_map(|frame| frame.gpu_ms()))),
        "cpu_engine_thread": times(spread(frames.iter().map(|frame| frame.cpu_ms()))),
        "gpu_ms_by_category": by_category,
        "gpu_zones": gpu_rows(&frames).iter().map(zone).collect::<Vec<_>>(),
        "cpu_zones": cpu_rows(&frames).iter().take(MOST).map(zone).collect::<Vec<_>>(),
    }))
}

fn memory_held() -> Value {
    let sample = memory::session().0.last().copied().unwrap_or_default();
    let resources = memory::resources();
    let gpu: serde_json::Map<String, Value> = Category::VIDEO
        .into_iter()
        .chain([Category::System])
        .map(|category| {
            let bytes = memory::total(&resources, category);
            (category.name().to_owned(), bytes.into())
        })
        .collect();
    let rust: serde_json::Map<String, Value> = Tag::ALL
        .into_iter()
        .map(|tag| (tag.name().to_owned(), heap::held(tag).bytes.into()))
        .collect();
    let largest: Vec<_> = resources
        .iter()
        .take(MOST)
        .map(|resource| {
            json!({
                "name": resource.name,
                "category": resource.category.name(),
                "bytes": resource.bytes,
                "detail": resource.detail,
            })
        })
        .collect();
    json!({
        "video_bytes": sample.video,
        "video_budget_bytes": sample.budget,
        "process_private_bytes": sample.process,
        "gpu_resources_bytes": gpu,
        "rust_heap_bytes": rust,
        "largest_resources": largest,
    })
}

pub fn read(_: &mut Context, args: Args) -> Answer {
    args.only(&["action", "path"])?;
    let value = match args.name("action")? {
        "start" => {
            profiler::set_wanted(Client::Mcp, true);
            json!({ "recording": profiler::recording() })
        }
        "stop" => {
            profiler::set_wanted(Client::Mcp, false);
            json!({ "recording": profiler::recording() })
        }
        "summary" => summary()?,
        "memory" => memory_held(),
        "save" => {
            let path = args.name("path")?;
            let frames = profiler::frames();
            if frames.is_empty() {
                return Err("Nothing has been recorded.".into());
            }
            let path = std::path::Path::new(path);
            if path.exists() {
                return Err(format!("{} exists already.", path.display()));
            }
            std::fs::write(path, trace::write(&frames))
                .map_err(|error| format!("{}: {error}", path.display()))?;
            json!({ "saved": path, "frames": frames.len() })
        }
        other => return Err(format!("There is no action named {other}.")),
    };
    Ok(Outcome::json(&value))
}
