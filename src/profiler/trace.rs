//! Captures: the kept frames as a file in the trace event format, which `chrome://tracing`
//! and Perfetto also open. Each event says in `args.frame` which frame it belongs to, so
//! that the window of the profiler can read the frames back.

use super::frame::{nest, Event, Frame, Span, Track, Work};
use serde_json::{json, Map, Value};
use std::{collections::BTreeMap, sync::Arc};

/// The thread of the events that are not zones of a thread.
const FRAMES: u64 = 0;
const GPU: u64 = 1;

fn microseconds(nanoseconds: u64) -> f64 {
    nanoseconds as f64 / 1e3
}

fn zone(span: &Span, category: &str, thread: u64, frame: u64) -> Value {
    let mut args = Map::new();
    args.insert("frame".into(), frame.into());
    if span.wait {
        args.insert("wait".into(), true.into());
    }
    if span.allocations > 0 {
        args.insert("allocations".into(), span.allocations.into());
    }
    if let Some(work) = span.work {
        args.insert("draws".into(), work.draws.into());
        args.insert("triangles".into(), work.triangles.into());
        args.insert("pixels".into(), work.pixels.into());
        args.insert("compute".into(), work.compute.into());
    }
    json!({
        "name": span.name,
        "cat": category,
        "ph": "X",
        "ts": microseconds(span.start),
        "dur": microseconds(span.end.saturating_sub(span.start)),
        "pid": 1,
        "tid": thread,
        "args": args,
    })
}

fn thread_name(thread: u64, name: &str) -> Value {
    json!({ "name": "thread_name", "ph": "M", "pid": 1, "tid": thread, "args": { "name": name } })
}

/// The text of a capture of `frames`.
pub fn write(frames: &[Arc<Frame>]) -> String {
    let mut threads: Vec<&str> = Vec::new();
    let mut events = Vec::new();
    for frame in frames {
        events.push(json!({
            "name": "Frame",
            "cat": "frame",
            "ph": "X",
            "ts": microseconds(frame.start),
            "dur": microseconds(frame.end.saturating_sub(frame.start)),
            "pid": 1,
            "tid": FRAMES,
            "args": {
                "frame": frame.number,
                "allocations": frame.allocations,
                "allocated": frame.allocated,
            },
        }));
        for event in &frame.events {
            events.push(json!({
                "name": event.title,
                "cat": "event",
                "ph": "i",
                "s": "t",
                "ts": microseconds(frame.start),
                "pid": 1,
                "tid": FRAMES,
                "args": { "frame": frame.number, "detail": event.detail },
            }));
        }
        let gpu = frame.gpu.iter();
        events.extend(gpu.map(|span| zone(span, "gpu", GPU, frame.number)));
        for track in &frame.tracks {
            let known = threads.iter().position(|&name| name == track.name);
            let at = known.unwrap_or_else(|| {
                threads.push(&track.name);
                threads.len() - 1
            });
            let thread = GPU + 1 + at as u64;
            let spans = track.spans.iter();
            events.extend(spans.map(|span| zone(span, "cpu", thread, frame.number)));
        }
    }
    events.push(thread_name(FRAMES, "Frames"));
    events.push(thread_name(GPU, "GPU"));
    let names = threads.iter().enumerate();
    events.extend(names.map(|(at, name)| thread_name(GPU + 1 + at as u64, name)));
    json!({ "traceEvents": events, "displayTimeUnit": "ms" }).to_string()
}

fn nanoseconds(event: &Value, field: &str) -> u64 {
    (event[field].as_f64().unwrap_or(0.0) * 1e3)
        .round()
        .max(0.0) as u64
}

fn span(event: &Value) -> Span {
    let args = &event["args"];
    let start = nanoseconds(event, "ts");
    let number = |name: &str| args[name].as_u64().unwrap_or(0);
    let name = event["name"].as_str().unwrap_or_default().to_owned();
    Span {
        wait: args["wait"].as_bool().unwrap_or(false),
        allocations: number("allocations") as u32,
        work: args.get("triangles").map(|_| Work {
            draws: number("draws") as u32,
            triangles: number("triangles"),
            pixels: number("pixels"),
            compute: number("compute"),
        }),
        ..Span::new(name, start, start + nanoseconds(event, "dur"))
    }
}

/// The frames of a capture.
pub fn read(text: &str) -> Result<Vec<Arc<Frame>>, String> {
    let capture: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let events = capture["traceEvents"]
        .as_array()
        .ok_or("It has no traceEvents.")?;
    let mut threads = BTreeMap::new();
    for event in events {
        if event["ph"] == "M" && event["name"] == "thread_name" {
            let name = event["args"]["name"].as_str().unwrap_or_default();
            threads.insert(event["tid"].as_u64().unwrap_or(0), name.to_owned());
        }
    }
    let mut frames: BTreeMap<u64, Frame> = BTreeMap::new();
    // The threads of each frame, by their numbers, which keep their order.
    let mut tracks: BTreeMap<u64, BTreeMap<u64, Vec<Span>>> = BTreeMap::new();
    for event in events {
        let Some(number) = event["args"]["frame"].as_u64() else {
            continue;
        };
        let frame = frames.entry(number).or_default();
        frame.number = number;
        match event["cat"].as_str() {
            Some("frame") => {
                frame.start = nanoseconds(event, "ts");
                frame.end = frame.start + nanoseconds(event, "dur");
                frame.allocations = event["args"]["allocations"].as_u64().unwrap_or(0);
                frame.allocated = event["args"]["allocated"].as_u64().unwrap_or(0);
            }
            Some("event") => frame.events.push(Event {
                title: event["name"].as_str().unwrap_or_default().to_owned().into(),
                detail: event["args"]["detail"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            }),
            Some("gpu") => frame.gpu.push(span(event)),
            Some("cpu") => {
                let thread = event["tid"].as_u64().unwrap_or(0);
                let of_frame = tracks.entry(number).or_default();
                of_frame.entry(thread).or_default().push(span(event));
            }
            _ => {}
        }
    }
    for (number, of_frame) in tracks {
        let Some(frame) = frames.get_mut(&number) else {
            continue;
        };
        for (thread, mut spans) in of_frame {
            nest(&mut spans);
            let name = threads.get(&thread).cloned().unwrap_or_default();
            frame.tracks.push(Track { name, spans });
        }
    }
    if frames.is_empty() {
        return Err("It has no frames of this profiler.".into());
    }
    Ok(frames
        .into_values()
        .map(|mut frame| {
            nest(&mut frame.gpu);
            Arc::new(frame)
        })
        .collect())
}
