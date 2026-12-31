# Profiler

A window of the editor that shows what its frames spend on the GPU, on the CPU and in memory. The **Profiler** button of the toolbar, or View → Profiler, opens it; it can go to another screen. It records while it is open (and while a client of the [MCP server](MCP.md) asks for it). `RG_PROFILER=overview` (or `gpu`, `cpu`, `memory`) opens it with the editor, on that tab.

It is for the editor, Play included; the runtime has no profiler.

## What the window shows

| Tab | Shows |
|---|---|
| Overview | The times of a frame, of the GPU and of the engine's thread; video and process memory; the time of each frame by category, on the GPU and on the CPU; what the frame that is looked at spent, and what happened in it |
| GPU | Every zone as a tree: in the looked-at frame, mean, 95th percentile, most, and its history; for one zone, its distribution and, for the sections of a view, its draws and dispatches, triangles, pixels shaded and compute threads. **Try without** turns effects off to see what they cost |
| CPU | The zones of every thread and of the GPU during one frame, on one clock, the waits hatched; every zone over the frames, by its own time, with its calls and allocations |
| Memory | Video memory by what it is for, with its history and the marks of what happened; the process, its Rust heap by what asked for it; a snapshot to compare with; allocations of each frame; the largest resources of Direct3D |

A click in a chart holds that frame; **follow the last** lets it go. **Pause** stops the recording, and **Stop on a spike** pauses by itself once the GPU or the engine's thread takes longer than the limit in a frame, and shows that frame. The history keeps the last 600 frames.

**Set as reference** keeps the mean time of each zone; the tables then show the change since. With captures: open the one of before, set it as reference, go back to live.

**Save capture** writes the frames that are shown to a JSON file in the [trace event format](https://docs.google.com/document/d/1CvAClvFfyA5R-PhYUmn5OOQtYMH4h6I0nSsKchNAySU), which `chrome://tracing` and Perfetto also open; **Open capture** shows one in place of the live frames. A capture holds times, not memory.

**Try without** (`profiler::Bypass`) turns an effect off in the renderer only: the map and the settings do not change, and everything comes back when the window closes.

## How it measures

| What | How | Code |
|---|---|---|
| GPU | Timestamps around named zones of the command list, read back once the frame's fence has passed, some frames later, so that nothing waits. While the profiler records, the sections of a view also count the work of the pipeline. Draws and dispatches are counted by `gpu::drew`, next to each call | `renderer/timing.rs` |
| CPU | `let _zone = profiler::zone("name");` lasts as long as the value. `profiler::wait` marks what the thread only waits for, which the CPU time leaves out. Each thread has its own list, taken at the end of the engine's frame | `profiler/cpu.rs` |
| Rust heap | The global allocator counts every block under the tag that is current on its thread (`heap::tagged`), written in a 16-byte header before the block. A block keeps the tag it was made with | `profiler/heap.rs` |
| GPU memory | `gpu::resource`, through which every committed resource is made, records its size and a name, and drops them when Direct3D releases it. `gpu::label` names those that matter; the others are named after the line that made them | `profiler/memory.rs`, `gpu.rs` |
| Process memory | Private bytes and video memory, once a second | `editor/app.rs` |
| What happened | `profiler::event` says why the frame that runs takes its time: shadow cascades drawn again, terrain prepared again | `renderer/passes.rs` |

A zone of the GPU that is recorded in a new place needs nothing more than `gpu.timing.zone(list, "name")`. To give it a category of the charts, add its name in `profiler/stats.rs` (`GpuCategory::of`, or `CpuCategory::of` for the CPU); otherwise it counts in that of the zone around it.

The window is drawn by GPUI on the thread of the interface (`editor/shell/profiler.rs`, `shell/profiler/`); the engine draws nothing in it and does not know of it.

## Cost

While nothing records, a zone costs the test of a flag and no timestamp is written. The counting of the heap is always on: 16 bytes a block and a few atomic additions. `RG_MEASURE` times its frames with the same zones, with or without the window; the work of the pipeline is not counted without it, so those queries do not weigh on a measurement.

## Limits

* The GPU runs passes over one another: a zone lasts from its first command to its last, and the zones do not add up exactly to the frame.
* With a frame rate limit, the GPU may lower its clock, so that its times grow. Compare with the limit off.
* The interface of the profiler is drawn by the same GPU, outside the measures; its window can change them a little.
* Memory that does not go through `gpu::resource` or the Rust heap (the driver, FSR, GPUI, DLLs) shows as one line, *not tracked* or *outside the Rust heap*.
* What rayon's workers ask of the heap counts under *Other*.
* The allocations of a frame are those of the engine's thread, without those of the profiler's own history.
