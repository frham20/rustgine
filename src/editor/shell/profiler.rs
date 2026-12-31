//! The window of the profiler. It reads what the profiler keeps (`crate::profiler`) on
//! the thread of the interface, a few times a second; the engine draws nothing in it
//! and does not know of it.

mod chart;
mod cpu;
mod gpu;
mod memory;
mod overview;

use crate::profiler::{
    self,
    heap::{self, Tag},
    stats::{cpu_rows, gpu_rows, Row},
    trace, Bypass, Client, Frame,
};
use component::{
    button::{Button, ButtonVariants as _},
    Selectable as _, Sizable as _, StyledExt as _,
};
use gpui_kit::*;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

/// Between two looks at what the profiler keeps.
const PERIOD: Duration = Duration::from_millis(250);
/// The times over which a frame stops the recording, in milliseconds, in turn.
const SPIKES: [Option<f32>; 4] = [None, Some(20.0), Some(33.0), Some(50.0)];

/// The colours of the window.
mod ink {
    pub const PAGE: u32 = 0x1b1c1f;
    pub const PANEL: u32 = 0x222327;
    pub const LINE: u32 = 0x34353b;
    pub const TEXT: u32 = 0xe6e7ea;
    pub const SOFT: u32 = 0xa9abb2;
    pub const FAINT: u32 = 0x7c7f87;
    pub const WARN: u32 = 0xe8a33d;
    pub const GOOD: u32 = 0x4fbf7a;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Gpu,
    Cpu,
    Memory,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Overview, Self::Gpu, Self::Cpu, Self::Memory];

    fn name(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Gpu => "GPU",
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
        }
    }

    /// The tab that `RG_PROFILER` names.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tab| tab.name().eq_ignore_ascii_case(name))
    }
}

/// The mean times of the zones at a moment, to compare later ones with.
struct Reference {
    gpu: HashMap<String, f32>,
    cpu: HashMap<(String, String), f32>,
}

impl Reference {
    fn of(frames: &[Arc<Frame>]) -> Self {
        let gpu = gpu_rows(frames).into_iter();
        let cpu = cpu_rows(frames).into_iter();
        Self {
            gpu: gpu.map(|row| (row.path, row.total_ms)).collect(),
            cpu: cpu
                .map(|row| ((row.track, row.path), row.total_ms))
                .collect(),
        }
    }
}

/// What the window shows of what the profiler keeps, taken at one moment.
#[derive(Default)]
struct Data {
    frames: Vec<Arc<Frame>>,
    /// The frame that the window looks at, by its place in `frames`.
    selected: Option<usize>,
    /// What the memory held, on its tab; the last sample of it elsewhere.
    memory_held: memory::Held,
    /// The zones of the tab that is shown.
    rows: Vec<Row>,
    /// Where the selected frame is in the histories of the rows.
    known: Option<usize>,
}

impl Data {
    /// `pinned` is the number of the frame that the user picked, if one is.
    fn collect(frames: Vec<Arc<Frame>>, tab: Tab, pinned: Option<u64>) -> Self {
        let at = |number| frames.iter().position(|frame| frame.number == number);
        // Without a pick, the last frame whose GPU times are known.
        let selected = pinned.and_then(at).or_else(|| {
            frames
                .iter()
                .rposition(|frame| !frame.gpu.is_empty())
                .or(frames.len().checked_sub(1))
        });
        let (rows, known) = match tab {
            Tab::Overview | Tab::Memory => (Vec::new(), None),
            Tab::Cpu => (cpu_rows(&frames), selected),
            // The histories of the GPU only have the frames whose times are known.
            Tab::Gpu => {
                let known = selected.filter(|&at| !frames[at].gpu.is_empty()).map(|at| {
                    let before = frames[..at].iter();
                    before.filter(|frame| !frame.gpu.is_empty()).count()
                });
                (gpu_rows(&frames), known)
            }
        };
        Self {
            selected,
            memory_held: match tab {
                Tab::Memory => memory::Held::now(),
                _ => memory::Held::last_sample(),
            },
            rows,
            known,
            frames,
        }
    }

    fn selected(&self) -> Option<&Frame> {
        self.selected.map(|at| &*self.frames[at])
    }
}

/// A capture that is looked at in place of the frames that are recorded.
struct Opened {
    name: String,
    frames: Vec<Arc<Frame>>,
}

pub struct Profiler {
    tab: Tab,
    data: Rc<Data>,
    /// The number of the frame that the user picked in a chart.
    pinned: Option<u64>,
    /// The zone that was picked in the table of the GPU, by its path.
    zone: Option<String>,
    /// The zone that was picked in the timeline.
    picked: Option<cpu::Picked>,
    /// The times that the tables show the change from.
    reference: Option<Reference>,
    /// What the memory held when the user asked to remember it.
    snapshot: Option<memory::Snapshot>,
    capture: Option<Opened>,
    /// Why the last capture could not be saved or opened.
    error: Option<String>,
    /// What was last seen of the history.
    version: u64,
    _refresh: Task<()>,
}

impl Profiler {
    /// Starts the recording, which ends with the view.
    pub fn new(tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> Self {
        profiler::set_wanted(Client::Window, true);
        cx.on_release(|_, _| profiler::set_wanted(Client::Window, false))
            .detach();
        let refresh = cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(PERIOD).await;
            if this.update(cx, |this, cx| this.refresh(false, cx)).is_err() {
                return;
            }
        });
        Self {
            tab,
            data: Rc::default(),
            pinned: None,
            zone: None,
            picked: None,
            reference: None,
            snapshot: None,
            capture: None,
            error: None,
            version: 0,
            _refresh: refresh,
        }
    }

    /// Takes in what is new, or all of it again if `all` is set.
    fn refresh(&mut self, all: bool, cx: &mut Context<Self>) {
        let version = profiler::version();
        // A capture does not change, but the memory goes on beside it.
        let still = self.capture.is_some() && self.tab != Tab::Memory;
        if (version == self.version || still) && !all {
            return;
        }
        self.version = version;
        let _tag = heap::tagged(Tag::Profiler);
        let frames = match &self.capture {
            Some(capture) => capture.frames.clone(),
            None => profiler::frames(),
        };
        // Unless the user picked one, the frame that stopped the recording is shown.
        let spike = self.capture.is_none().then(profiler::spike).flatten();
        self.data = Rc::new(Data::collect(frames, self.tab, self.pinned.or(spike)));
        cx.notify();
    }

    /// Looks at one frame, or follows the last one.
    fn pin(&mut self, frame: Option<u64>, cx: &mut Context<Self>) {
        self.pinned = frame;
        self.refresh(true, cx);
    }

    /// Asks where to write the frames that are shown.
    fn save_capture(&mut self, cx: &mut Context<Self>) {
        let frames = self.data.frames.clone();
        let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let chosen = cx.prompt_for_new_path(&folder, Some("capture.json"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = std::fs::write(&path, trace::write(&frames));
            let _ = this.update(cx, |this, cx| {
                this.error = written
                    .err()
                    .map(|error| format!("{}: {error}", path.display()));
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks for a capture and shows it.
    fn open_capture(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            let read = read_capture(path);
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(capture) => {
                        this.capture = Some(capture);
                        this.error = None;
                    }
                    Err(error) => this.error = Some(format!("{}: {error}", path.display())),
                }
                this.pin(None, cx);
            });
        })
        .detach();
    }

    /// The buttons of the captures and of the reference.
    fn captures(&self, cx: &mut Context<Self>) -> Div {
        let save = Button::new("save")
            .label("Save capture")
            .small()
            .on_click(cx.listener(|this, _, _, cx| this.save_capture(cx)));
        let open = Button::new("open")
            .label("Open capture")
            .small()
            .on_click(cx.listener(|this, _, _, cx| this.open_capture(cx)));
        let shown = self.capture.as_ref().map(|capture| {
            Button::new("live")
                .label(format!("{}: back to live", capture.name))
                .small()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.capture = None;
                    this.pin(None, cx);
                }))
        });
        let reference = Button::new("reference")
            .label(if self.reference.is_some() {
                "Drop the reference"
            } else {
                "Set as reference"
            })
            .small()
            .on_click(cx.listener(|this, _, _, cx| {
                this.reference = match this.reference {
                    Some(_) => None,
                    None => Some(Reference::of(&this.data.frames)),
                };
                cx.notify();
            }));
        div()
            .h_flex()
            .gap_1()
            .children(shown)
            .child(save)
            .child(open)
            .child(reference)
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = Tab::ALL.map(|tab| {
            Button::new(tab.name())
                .label(tab.name())
                .ghost()
                .small()
                .selected(self.tab == tab)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    this.refresh(true, cx);
                }))
        });
        let paused = profiler::paused();
        let pause = Button::new("pause")
            .label(if paused { "Record" } else { "Pause" })
            .small()
            .on_click(cx.listener(move |this, _, _, cx| {
                profiler::set_paused(!paused);
                if paused {
                    this.pinned = None;
                }
                this.refresh(true, cx);
            }));
        let limit = profiler::spike_ms();
        let spike = Button::new("spike")
            .label(match limit {
                Some(ms) => format!("Stop on a spike over {ms:.0} ms"),
                None => "Stop on a spike: off".into(),
            })
            .small()
            .on_click(cx.listener(move |_, _, _, cx| {
                let at = SPIKES.iter().position(|&known| known == limit).unwrap_or(0);
                profiler::set_spike_ms(SPIKES[(at + 1) % SPIKES.len()]);
                cx.notify();
            }));
        let state = if profiler::spike().is_some() {
            "Stopped on a spike"
        } else if paused {
            "Paused"
        } else {
            "Recording"
        };
        let without: Vec<_> = Bypass::ALL
            .into_iter()
            .filter(|effect| effect.on())
            .map(Bypass::name)
            .collect();
        let without = (!without.is_empty()).then(|| {
            div()
                .px_2()
                .text_color(rgb(ink::WARN))
                .child(format!("Without: {}", without.join(", ")))
        });
        div()
            .h_flex()
            .flex_none()
            .gap_1()
            .px_2()
            .py_1()
            .bg(rgb(ink::PANEL))
            .border_b_1()
            .border_color(rgb(ink::LINE))
            .children(tabs)
            .child(div().flex_1())
            .children(without)
            .children(self.pinned.map(|number| {
                Button::new("follow")
                    .label(format!("Frame {number} held: follow the last"))
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.pin(None, cx)))
            }))
            .child(
                div()
                    .px_2()
                    .text_color(rgb(if paused { ink::WARN } else { ink::SOFT }))
                    .child(state),
            )
            .child(self.captures(cx))
            .child(spike)
            .child(pause)
    }
}

impl Render for Profiler {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _tag = heap::tagged(Tag::Profiler);
        let page = match self.tab {
            Tab::Overview => self.overview(cx),
            Tab::Gpu => self.gpu_tab(cx),
            Tab::Cpu => self.cpu_tab(cx),
            Tab::Memory => self.memory_tab(cx),
        };
        div()
            .size_full()
            .v_flex()
            .bg(rgb(ink::PAGE))
            .text_color(rgb(ink::TEXT))
            .text_xs()
            .child(self.header(cx))
            .children(
                self.error
                    .clone()
                    .map(|error| div().px_2().py_1().text_color(rgb(ink::WARN)).child(error)),
            )
            .child(
                div()
                    .id("page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_2()
                    .child(page),
            )
    }
}

fn read_capture(path: &Path) -> Result<Opened, String> {
    let _tag = heap::tagged(Tag::Profiler);
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Ok(Opened {
        name: name.into_owned(),
        frames: trace::read(&text)?,
    })
}

/// A box with a title.
fn panel(title: impl Into<SharedString>) -> Div {
    div()
        .v_flex()
        .gap_1()
        .p_2()
        .rounded_md()
        .bg(rgb(ink::PANEL))
        .child(div().font_semibold().child(title.into()))
}

/// A number of milliseconds, as the window writes it.
fn ms(value: f32) -> String {
    format!("{value:.2} ms")
}

/// Bytes in megabytes, or in gigabytes once they are many.
fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / f64::from(1u32 << 20);
    if megabytes >= 10_000.0 {
        format!("{:.1} GB", megabytes / 1024.0)
    } else if megabytes >= 10.0 {
        format!("{megabytes:.0} MB")
    } else {
        format!("{megabytes:.1} MB")
    }
}
