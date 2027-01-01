//! What the panels are made of. A panel is a function that runs on the thread of the
//! engine and names its controls one after the other, each with the value that it
//! shows; a control answers at once with what the user did to it since the last time.
//! The interface draws the list (`editor/shell`), on its own thread, and sends back the
//! events. Nothing here knows how a control looks.
//!
//! The part of a label after `##` is not shown: it tells apart two controls of a panel
//! that have the same name.

use super::icons::Icon;
use crate::{
    ecs::id::EntityId,
    editor::{asset_tree::FolderId, assets::Asset},
    textures::TextureFile,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// Which part of the window a form is for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Panel {
    Toolbar,
    /// The buttons above the picture of a workspace.
    ViewBar,
    /// The tree of the assets of the library.
    Assets,
    Scene,
    Properties,
    Settings,
    Tree,
    Biome,
    Model,
    Material,
    Texture,
    Effect,
    /// The HDR calibration, over the view.
    Calibration,
    /// The dialog that blocks the rest.
    Dialog,
}

/// The identity of a control.
pub type Id = u64;

/// What is dragged from a list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Drag {
    Entity(EntityId),
    /// Of the library, over the scene too.
    Asset(Asset),
    /// A folder of the library.
    Folder(FolderId),
}

/// What can be dropped on a row or on the room under the rows.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Takes {
    #[default]
    Nothing,
    Entities,
    /// What a biome takes in: the models of the library.
    Flora,
    /// The assets and the folders of the library.
    Assets,
}

impl Takes {
    pub fn accepts(self, drag: &Drag) -> bool {
        match self {
            Self::Nothing => false,
            Self::Entities => matches!(drag, Drag::Entity(_)),
            Self::Flora => matches!(drag, Drag::Asset(Asset::Model(_))),
            Self::Assets => matches!(drag, Drag::Asset(_) | Drag::Folder(_)),
        }
    }
}

/// What the user did to a control.
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    /// A click, or Enter in a search field.
    Press,
    DoubleClick,
    /// The arrow of a row, which opens and closes what is under it.
    Toggle,
    Number(f64),
    Index(usize),
    Text(String),
    Color([f32; 3]),
    /// The keys of a curve that was changed.
    Curve(Vec<[f32; 2]>),
    /// The same of a gradient, with the key that is picked.
    Gradient(Vec<[f32; 4]>, usize),
    Drop(Drag),
    /// A field was left with its text, or a slider let go.
    Leave,
    /// A field was left with Escape.
    Cancel,
}

pub struct Event {
    pub id: Id,
    pub action: Action,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Tone {
    #[default]
    Plain,
    Dim,
    Warning,
}

/// How a number answers to the mouse.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Scale {
    /// The bar from the least to the greatest value.
    Linear,
    Logarithmic,
    /// A field without ends to show, which changes by this much for each unit that the
    /// mouse is dragged.
    Drag(f64),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Number {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub scale: Scale,
    pub whole: bool,
    /// The value in the format of `printf`: `%.2f m`.
    pub format: String,
}

impl Number {
    pub fn text(&self, value: f64) -> String {
        print(&self.format, value)
    }

    /// The number alone, for a field in which it is typed.
    pub fn digits(&self, value: f64) -> String {
        format!("{value:.*}", self.precision())
    }

    fn precision(&self) -> usize {
        let digits = self.format.split_once("%.").map(|(_, rest)| rest);
        match digits.and_then(|rest| rest.split_once('f')) {
            Some((digits, _)) if !self.whole => digits.parse().unwrap_or(0),
            _ => 0,
        }
    }

    /// The value that a number shown in this format can have, nearest to `value`.
    pub fn nearest(&self, value: f64) -> f64 {
        let steps = 10f64.powi(self.precision() as i32);
        ((value * steps).round() / steps).clamp(self.min, self.max)
    }

    /// Where the value is on its bar, from 0 to 1.
    pub fn fraction(&self, value: f64) -> f64 {
        let linear = (value - self.min) / (self.max - self.min);
        let fraction = match self.scale {
            Scale::Logarithmic if self.min > 0.0 => {
                (value / self.min).ln() / (self.max / self.min).ln()
            }
            // From zero: the small values still take more of the bar.
            Scale::Logarithmic => linear.max(0.0).cbrt(),
            _ => linear,
        };
        fraction.clamp(0.0, 1.0)
    }

    /// The value at a place of its bar.
    pub fn at(&self, fraction: f64) -> f64 {
        let fraction = fraction.clamp(0.0, 1.0);
        let value = match self.scale {
            Scale::Logarithmic if self.min > 0.0 => self.min * (self.max / self.min).powf(fraction),
            Scale::Logarithmic => self.min + (self.max - self.min) * fraction.powi(3),
            _ => self.min + (self.max - self.min) * fraction,
        };
        self.nearest(value)
    }
}

/// A small square that shows what a control or a line refers to.
#[derive(Clone, PartialEq, Debug)]
pub enum Thumbnail {
    /// Nothing is referred to, or it has no picture.
    Empty,
    /// The sRGB colour of a look without a texture.
    Color([f32; 3]),
    /// The picture of a texture of the library.
    Texture(TextureFile),
}

/// A small button at the right end of a line, about what the line names.
#[derive(Clone, PartialEq, Debug)]
pub struct LineButton {
    pub picture: Picture,
    pub help: String,
    pub active: bool,
    pub enabled: bool,
    /// What the line answers in `chosen` when the button is pressed.
    pub choice: usize,
}

/// What a reference can be set to, as the control and the list to choose from show it.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Candidate {
    pub name: String,
    /// The sign of its kind, where it has no thumbnail.
    pub picture: Option<Picture>,
    pub thumbnail: Option<Thumbnail>,
}

impl Candidate {
    /// A name alone, such as "None".
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn pictured(name: impl Into<String>, picture: Picture) -> Self {
        Self {
            picture: Some(picture),
            ..Self::named(name)
        }
    }

    pub fn thumbnailed(name: impl Into<String>, thumbnail: Thumbnail) -> Self {
        Self {
            thumbnail: Some(thumbnail),
            ..Self::named(name)
        }
    }
}

/// A button of a row of tools.
#[derive(Clone, PartialEq, Debug)]
pub struct Tool {
    pub name: String,
    pub help: String,
    pub active: bool,
    pub icon: Option<Icon>,
}

/// An entry of the menu that the right button opens on a line, or on the room under the
/// lines.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ContextEntry {
    Item {
        name: &'static str,
        shortcut: &'static str,
        enabled: bool,
        /// What the line answers when the item is chosen.
        choice: usize,
    },
    Submenu {
        name: &'static str,
        entries: ContextMenu,
    },
    Separator,
}

/// Many lines share one.
pub type ContextMenu = Arc<[ContextEntry]>;

/// A line of a list or of a tree.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Line {
    pub id: Id,
    pub depth: u16,
    /// Before the name.
    pub picture: Option<Picture>,
    /// A square of this sRGB colour before the name.
    pub swatch: Option<[f32; 3]>,
    /// What the line refers to, before the name.
    pub thumbnail: Option<Thumbnail>,
    /// Buttons after the detail.
    pub buttons: Vec<LineButton>,
    pub name: String,
    /// At the right end, dimmed.
    pub detail: String,
    pub help: String,
    pub selected: bool,
    /// Whether what is under the row shows, if it can have something under it.
    pub open: Option<bool>,
    /// The name is being typed in its place.
    pub renaming: bool,
    pub drag: Option<Drag>,
    pub takes: Takes,
    /// What the right button opens. It presses the line too.
    pub menu: Option<ContextMenu>,
}

/// What happened to a line.
#[derive(Default)]
pub struct LineActions {
    pub clicked: bool,
    pub double_clicked: bool,
    pub toggled: bool,
    pub renamed: Option<String>,
    pub cancelled: bool,
    pub dropped: Option<Drag>,
    /// The `choice` of an item of its menu.
    pub chosen: Option<usize>,
}

/// What happened to the room under the lines.
#[derive(Default)]
pub struct RoomActions {
    pub dropped: Option<Drag>,
    /// The `choice` of an item of its menu.
    pub chosen: Option<usize>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Choice {
    pub name: String,
    pub help: String,
    /// Those that follow each other with the same group open in a submenu of that name;
    /// empty for one of the menu itself.
    pub group: &'static str,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Control {
    Text {
        text: String,
        tone: Tone,
        /// The text takes the whole width, on as many lines as it needs.
        wrapped: bool,
    },
    Separator(String),
    Space,
    /// The title of a group that opens and closes.
    Section {
        title: String,
        open: bool,
    },
    Button {
        name: String,
        /// It takes the width that is left.
        wide: bool,
        active: bool,
        picture: Option<Picture>,
    },
    Check(bool),
    Number(Number),
    Field {
        text: String,
        hint: String,
    },
    Choice {
        names: Vec<String>,
        current: usize,
    },
    /// What is referred to, and a button that opens the list to choose it from.
    Reference(Candidate),
    /// A field that takes the keys when it shows. Enter presses it.
    Search(String),
    /// The list to choose from. It shows a part and scrolls.
    Gallery {
        /// Those that the search keeps, each with its place among all of them.
        items: Vec<(usize, Candidate)>,
        current: Option<usize>,
        /// How many there are with no search, which sets the height of the list.
        total: usize,
        /// The lines are tall enough for thumbnails.
        tall: bool,
    },
    Color([f32; 3]),
    /// A curve of a value over a life, whose keys the mouse moves.
    Curve {
        keys: Vec<[f32; 2]>,
        /// The value at the top of the chart, and the most that a key may have.
        top: f32,
        most: f32,
    },
    /// Colours over a life, in linear red, green and blue, with their keys.
    Gradient {
        keys: Vec<[f32; 4]>,
        picked: usize,
    },
    Tools {
        tools: Vec<Tool>,
        /// The height of a button, in interface units.
        side: f32,
    },
    /// A button that opens a menu.
    Menu {
        name: String,
        choices: Vec<Choice>,
    },
    Progress(f32),
    Lines(Vec<Line>),
    /// Where what scrolls starts: the rows above stay.
    ScrollStart,
    /// The height that is left in the panel, where something can be dropped.
    DropRoom {
        takes: Takes,
        menu: Option<ContextMenu>,
    },
    /// Room that the engine fills, under the interface.
    Patch([f32; 2]),
}

/// A symbol of the font of the interface on a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Picture {
    Play,
    Select,
    Move,
    Rotate,
    Scale,
    Folder,
    FolderOpen,
    NewFolder,
    /// Through what was shown before.
    Back,
    Forward,
    /// What acts on the element of a row.
    Trash,
    Clear,
    Edit,
    Import,
    /// Three dots: another file is chosen.
    Browse,
    Open,
    Up,
    Down,
    Duplicate,
    Reset,
    Eye,
    Unlink,
    Dice,
    /// The kinds of assets.
    Tree,
    Biome,
    Model,
    Material,
    Texture,
    Effect,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub id: Id,
    pub control: Control,
    pub enabled: bool,
    pub help: String,
}

/// Controls side by side, after their name if they have one.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Row {
    pub label: Option<String>,
    /// Where what follows the label starts, in interface units.
    pub column: f32,
    pub items: Vec<Item>,
}

pub type Form = Vec<Row>;

#[derive(Clone, PartialEq, Debug)]
pub enum MenuEntry {
    Item {
        id: Id,
        name: String,
        shortcut: &'static str,
        enabled: bool,
        checked: bool,
    },
    Separator,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Menu {
    pub name: &'static str,
    pub entries: Vec<MenuEntry>,
}

/// Everything that the engine asks the interface to show.
#[derive(Clone, PartialEq, Default)]
pub struct Forms {
    pub panels: HashMap<Panel, Arc<Form>>,
    pub menus: Vec<Menu>,
    /// The title of `Panel::Dialog`, while there is one.
    pub dialog: Option<&'static str>,
    /// The two ends of the status bar.
    pub status: Option<[String; 2]>,
}

/// The value in a format of `printf` with at most one number: `%.2f`, `%u`, `%d`, `%%`.
fn print(format: &str, value: f64) -> String {
    let mut text = String::new();
    let mut rest = format;
    while let Some(at) = rest.find('%') {
        text += &rest[..at];
        rest = &rest[at + 1..];
        let kind = rest.find(['%', 'f', 'u', 'd']).unwrap_or(0);
        match rest.as_bytes().get(kind) {
            Some(b'f') => {
                let digits = rest[..kind].trim_start_matches('.').parse().unwrap_or(6);
                text += &format!("{value:.digits$}");
            }
            Some(b'%') => text.push('%'),
            _ => text += &format!("{value:.0}"),
        }
        rest = rest.get(kind + 1..).unwrap_or_default();
    }
    text + rest
}

/// Whether a tree lists a name under what `Ui::filter` returned.
pub fn is_listed(name: &str, filter: &str) -> bool {
    name.to_lowercase().contains(filter)
}

/// The part of a label that is shown.
fn shown(label: &str) -> String {
    label.split("##").next().unwrap_or_default().to_owned()
}

/// The identity of the button that the interface presses when Escape is typed in a
/// dialog.
pub const DISMISS: Id = 0;
/// What the interface presses when a side button of the mouse asks to go back, and to go
/// forward. No control has an even identity.
pub const MOUSE_BACK: Id = 2;
pub const MOUSE_FORWARD: Id = 4;

/// The list to choose from that a control has open.
struct Picking {
    /// The control that chooses.
    owner: Id,
    /// Tells the controls of this opening from those of the ones before.
    serial: u32,
    search: String,
    /// Its control was named in this frame.
    named: bool,
}

/// Builds the forms of a frame.
#[derive(Default)]
pub struct Ui {
    /// The sections that were opened or closed.
    open: RefCell<HashMap<Id, bool>>,
    /// The rows of the trees that are open; the others are folded.
    open_lines: RefCell<HashSet<Id>>,
    events: RefCell<Vec<Event>>,
    /// The control that is being dragged or typed in.
    pub held: Cell<Option<Id>>,
    /// What was typed in the fields that the user has not left yet.
    drafts: RefCell<HashMap<Id, String>>,
    /// Where the interface left room for the patches, in physical pixels.
    pub patches: RefCell<HashMap<Id, [f32; 4]>>,
    forms: RefCell<Forms>,
    panel: Cell<Option<Panel>>,
    rows: RefCell<Form>,
    /// The next control goes on the row of the last one.
    same_row: Cell<bool>,
    disabled: Cell<u32>,
    picking: RefCell<Option<Picking>>,
    /// How many lists to choose from were opened.
    openings: Cell<u32>,
}

/// What is named while this lives cannot be used.
pub struct Disabled<'a> {
    ui: &'a Ui,
    counted: bool,
}

impl Drop for Disabled<'_> {
    fn drop(&mut self) {
        if self.counted {
            self.ui.disabled.set(self.ui.disabled.get() - 1);
        }
    }
}

impl Ui {
    /// Starts a frame that answers to `events`.
    pub fn begin(&self, events: Vec<Event>) {
        *self.events.borrow_mut() = events;
        *self.forms.borrow_mut() = Forms::default();
        if let Some(picking) = self.picking.borrow_mut().as_mut() {
            picking.named = false;
        }
    }

    /// Ends the frame. An event that no control took is forgotten: its control is gone.
    pub fn finish(&self) -> Forms {
        self.events.borrow_mut().clear();
        // The list of a control that is gone is closed.
        let mut picking = self.picking.borrow_mut();
        if picking.as_ref().is_some_and(|picking| !picking.named) {
            *picking = None;
        }
        self.forms.take()
    }

    pub fn panel<T>(&self, panel: Panel, contents: impl FnOnce() -> T) -> T {
        let before = (self.panel.replace(Some(panel)), self.rows.take());
        self.same_row.set(false);
        let result = contents();
        let form = Arc::new(self.rows.replace(before.1));
        self.panel.set(before.0);
        self.forms.borrow_mut().panels.insert(panel, form);
        result
    }

    /// The dialog that blocks the rest. Escape sends a press of `DISMISS`.
    pub fn dialog<T>(&self, title: &'static str, contents: impl FnOnce() -> T) -> T {
        self.forms.borrow_mut().dialog = Some(title);
        self.panel(Panel::Dialog, contents)
    }

    /// Whether Escape was typed in the dialog.
    pub fn dismissed(&self) -> bool {
        self.pressed(DISMISS)
    }

    /// Whether the side button of the mouse that goes back was pressed.
    pub fn mouse_back(&self) -> bool {
        self.pressed(MOUSE_BACK)
    }

    /// The same for the one that goes forward.
    pub fn mouse_forward(&self) -> bool {
        self.pressed(MOUSE_FORWARD)
    }

    pub fn status(&self, left: String, right: String) {
        self.forms.borrow_mut().status = Some([left, right]);
    }

    fn id(&self, label: &str) -> Id {
        let mut hasher = DefaultHasher::new();
        (self.panel.get(), label).hash(&mut hasher);
        // Not `DISMISS`.
        hasher.finish() | 1
    }

    /// Takes the events of a control that `answer` knows.
    fn take(&self, id: Id, mut answer: impl FnMut(&Action) -> bool) {
        let mut events = self.events.borrow_mut();
        if !events.is_empty() {
            events.retain(|event| event.id != id || !answer(&event.action));
        }
    }

    fn pressed(&self, id: Id) -> bool {
        let mut pressed = false;
        self.take(id, |action| {
            let press = *action == Action::Press;
            pressed |= press;
            press
        });
        pressed
    }

    fn put(&self, id: Id, control: Control) {
        let item = Item {
            id,
            control,
            enabled: self.disabled.get() == 0,
            help: String::new(),
        };
        let mut rows = self.rows.borrow_mut();
        let joins = self.same_row.take();
        match rows.last_mut() {
            Some(row) if joins => row.items.push(item),
            _ => rows.push(Row {
                items: vec![item],
                ..Default::default()
            }),
        }
    }

    /// The next control goes beside the last one.
    pub fn same_line(&self) {
        self.same_row.set(true);
    }

    /// Starts a row with the name of what follows. `column` is where that starts.
    pub fn label(&self, column: f32, name: &str) {
        self.rows.borrow_mut().push(Row {
            label: Some(name.to_owned()),
            column,
            items: Vec::new(),
        });
        self.same_row.set(true);
    }

    /// The help of the last control.
    pub fn tooltip(&self, text: impl Into<String>) {
        let mut rows = self.rows.borrow_mut();
        if let Some(item) = rows.last_mut().and_then(|row| row.items.last_mut()) {
            match &mut item.control {
                Control::Lines(lines) => {
                    if let Some(line) = lines.last_mut() {
                        line.help = text.into();
                    }
                }
                _ => item.help = text.into(),
            }
        }
    }

    pub fn disabled(&self, disabled: bool) -> Disabled<'_> {
        if disabled {
            self.disabled.set(self.disabled.get() + 1);
        }
        Disabled {
            ui: self,
            counted: disabled,
        }
    }

    fn write(&self, text: impl Into<String>, tone: Tone, wrapped: bool) {
        let control = Control::Text {
            text: text.into(),
            tone,
            wrapped,
        };
        self.put(DISMISS, control);
    }

    pub fn text(&self, text: impl Into<String>) {
        self.write(text, Tone::Plain, false);
    }

    pub fn text_dim(&self, text: impl Into<String>) {
        self.write(text, Tone::Dim, false);
    }

    pub fn text_wrapped(&self, text: impl Into<String>) {
        self.write(text, Tone::Plain, true);
    }

    pub fn text_warning(&self, text: impl Into<String>) {
        self.write(text, Tone::Warning, true);
    }

    pub fn separator(&self, title: &str) {
        self.put(DISMISS, Control::Separator(title.to_owned()));
    }

    /// The field at the end of the row of the buttons over a tree: only the names that
    /// hold what is typed there are listed. Returns that, as `is_listed` takes it.
    pub fn filter(&self, label: &str, text: &mut String) -> String {
        self.same_line();
        self.field(label, "Filter", text);
        self.tooltip("List only the names that hold this.");
        text.trim().to_lowercase()
    }

    /// What was named stays at the top of the panel; what follows scrolls under it, with
    /// a scrollbar that always shows.
    pub fn scroll_below(&self) {
        self.put(DISMISS, Control::ScrollStart);
    }

    pub fn space(&self) {
        self.put(DISMISS, Control::Space);
    }

    pub fn progress(&self, fraction: f32) {
        self.put(DISMISS, Control::Progress(fraction));
    }

    /// Whether what goes by this identity is open. The first time, it is as `at_first`.
    fn opened(&self, id: Id, at_first: bool) -> bool {
        let mut toggled = false;
        self.take(id, |action| {
            let toggle = *action == Action::Toggle;
            toggled ^= toggle;
            toggle
        });
        let mut open = self.open.borrow_mut();
        let open = open.entry(id).or_insert(at_first);
        *open ^= toggled;
        *open
    }

    /// The title of a group of controls. Returns whether the group is open.
    pub fn section(&self, label: &str, open_first: bool) -> bool {
        let id = self.id(label);
        let open = self.opened(id, open_first);
        self.same_row.set(false);
        self.put(
            id,
            Control::Section {
                title: shown(label),
                open,
            },
        );
        open
    }

    fn push_button(&self, label: &str, wide: bool, active: bool, picture: Option<Picture>) -> bool {
        let id = self.id(label);
        self.put(
            id,
            Control::Button {
                name: shown(label),
                wide,
                active,
                picture,
            },
        );
        self.pressed(id)
    }

    pub fn button(&self, label: &str) -> bool {
        self.push_button(label, false, false, None)
    }

    /// A button over the width that is left.
    pub fn wide_button(&self, label: &str) -> bool {
        self.push_button(label, true, false, None)
    }

    /// A button that stands out while `on`.
    pub fn toggle_button(&self, label: &str, on: bool) -> bool {
        self.push_button(label, false, on, None)
    }

    /// The same with a symbol in place of its name.
    pub fn picture_button(&self, label: &str, picture: Picture, on: bool) -> bool {
        self.push_button(label, false, on, Some(picture))
    }

    pub fn checkbox(&self, label: &str, value: &mut bool) -> bool {
        let id = self.id(label);
        let changed = self.pressed(id);
        *value ^= changed;
        self.put(id, Control::Check(*value));
        changed
    }

    /// Returns whether the user changed the number.
    fn number(&self, label: &str, mut number: Number) -> Option<f64> {
        let id = self.id(label);
        let mut set = None;
        self.take(id, |action| match action {
            Action::Number(value) => {
                set = Some(*value);
                true
            }
            _ => false,
        });
        if let Some(value) = &mut set {
            *value = value.clamp(number.min, number.max);
            number.value = *value;
        }
        self.put(id, Control::Number(number));
        set
    }

    pub fn slider(
        &self,
        label: &str,
        [min, max]: [f32; 2],
        scale: Scale,
        format: &str,
        value: &mut f32,
    ) -> bool {
        let set = self.number(
            label,
            Number {
                value: f64::from(*value),
                min: f64::from(min),
                max: f64::from(max),
                scale,
                whole: false,
                format: format.to_owned(),
            },
        );
        if let Some(set) = set {
            *value = set as f32;
        }
        set.is_some()
    }

    /// A slider over whole numbers.
    pub fn count(&self, label: &str, [min, max]: [u32; 2], format: &str, value: &mut u32) -> bool {
        self.whole(label, [min, max], Scale::Linear, format, value)
    }

    /// A whole number that is typed, or dragged from where it is.
    pub fn whole_number(&self, label: &str, max: u32, value: &mut u32) -> bool {
        self.whole(label, [0, max], Scale::Drag(0.2), "%u", value)
    }

    fn whole(
        &self,
        label: &str,
        [min, max]: [u32; 2],
        scale: Scale,
        format: &str,
        value: &mut u32,
    ) -> bool {
        let set = self.number(
            label,
            Number {
                value: f64::from(*value),
                min: f64::from(min),
                max: f64::from(max),
                scale,
                whole: true,
                format: format.to_owned(),
            },
        );
        if let Some(set) = set {
            *value = set.round() as u32;
        }
        set.is_some()
    }

    /// A field of text. Returns whether the user has left it, with the text or, if
    /// Escape was typed, without it: `Some(false)`.
    pub fn field(&self, label: &str, hint: &str, text: &mut String) -> Option<bool> {
        let id = self.id(label);
        let mut left = None;
        self.take(id, |action| {
            match action {
                Action::Text(typed) => text.clone_from(typed),
                Action::Leave => left = Some(true),
                Action::Cancel => left = Some(false),
                _ => return false,
            }
            true
        });
        self.put(
            id,
            Control::Field {
                text: text.clone(),
                hint: hint.to_owned(),
            },
        );
        left
    }

    /// A field that holds `value` until the user types in it. Returns what was typed
    /// once the user leaves the field, if it differs; Escape leaves `value`.
    pub fn committed_field(&self, label: &str, hint: &str, value: &str) -> Option<String> {
        let id = self.id(label);
        let draft = self.drafts.borrow().get(&id).cloned();
        let mut text = draft.unwrap_or_else(|| value.to_owned());
        let left = self.field(label, hint, &mut text);
        if left.is_none() && text != value {
            self.drafts.borrow_mut().insert(id, text);
            return None;
        }
        self.drafts.borrow_mut().remove(&id);
        (left == Some(true) && text != value).then_some(text)
    }

    fn picked(&self, id: Id, count: usize) -> Option<usize> {
        let mut picked = None;
        self.take(id, |action| match action {
            Action::Index(index) => {
                picked = Some(*index);
                true
            }
            _ => false,
        });
        picked.filter(|&index| index < count)
    }

    /// A button with a symbol, for what acts on the element of its row. The part of
    /// `label` before `##` is its name for the screen readers.
    pub fn icon_button(&self, label: &str, picture: Picture) -> bool {
        self.push_button(label, false, false, Some(picture))
    }

    /// The same that stands out while `on`.
    pub fn toggle_picture(&self, label: &str, picture: Picture, on: bool) -> bool {
        self.push_button(label, false, on, Some(picture))
    }

    /// One of `names`. Returns whether the user chose one.
    pub fn combo<T: AsRef<str>>(&self, label: &str, current: &mut usize, names: &[T]) -> bool {
        let id = self.id(label);
        let picked = self.picked(id, names.len());
        *current = picked.unwrap_or(*current);
        self.put(
            id,
            Control::Choice {
                names: names.iter().map(|name| name.as_ref().to_owned()).collect(),
                current: *current,
            },
        );
        picked.is_some()
    }

    /// What is referred to, with a button that opens the list of what it can be, under
    /// `title`. `current` is its place among the candidates, or what stands for it when
    /// it is none of them. Returns the candidate that the user chose.
    pub fn reference(
        &self,
        label: &str,
        title: &'static str,
        candidates: &[Candidate],
        current: Result<usize, &str>,
    ) -> Option<usize> {
        let id = self.id(label);
        let pressed = self.pressed(id);
        let shown = match current {
            Ok(at) => candidates.get(at).cloned().unwrap_or_default(),
            // With a thumbnail like the others, so that the rows line up.
            Err(name) => Candidate {
                name: name.to_owned(),
                thumbnail: candidates
                    .iter()
                    .any(|candidate| candidate.thumbnail.is_some())
                    .then_some(Thumbnail::Empty),
                picture: None,
            },
        };
        self.put(id, Control::Reference(shown));
        self.pick(id, pressed, title, candidates, current.ok())
    }

    /// A button that opens the same list, to add one of the candidates to something.
    pub fn reference_button(
        &self,
        label: &str,
        title: &'static str,
        candidates: &[Candidate],
    ) -> Option<usize> {
        let id = self.id(label);
        let pressed = self.button(label);
        self.pick(id, pressed, title, candidates, None)
    }

    /// The dialog of the list of `owner`, while it is open. It opens when `opened`.
    fn pick(
        &self,
        owner: Id,
        opened: bool,
        title: &'static str,
        candidates: &[Candidate],
        current: Option<usize>,
    ) -> Option<usize> {
        if opened {
            let serial = self.openings.get().wrapping_add(1);
            self.openings.set(serial);
            *self.picking.borrow_mut() = Some(Picking {
                owner,
                serial,
                search: String::new(),
                named: true,
            });
        }
        let (serial, mut search) = {
            let mut picking = self.picking.borrow_mut();
            let picking = picking.as_mut().filter(|picking| picking.owner == owner)?;
            picking.named = true;
            (picking.serial, picking.search.clone())
        };
        // Another dialog goes first: the list waits for it to close.
        if self.forms.borrow().dialog.is_some() {
            return None;
        }
        let disabled = self.disabled.replace(0);
        let (chosen, cancelled) = self.dialog(title, || {
            let entered = self.search(&format!("##search{serial}"), &mut search);
            let wanted = search.trim().to_lowercase();
            let found: Vec<(usize, Candidate)> = candidates
                .iter()
                .enumerate()
                .filter(|(_, candidate)| candidate.name.to_lowercase().contains(&wanted))
                .map(|(at, candidate)| (at, candidate.clone()))
                .collect();
            let first = found.first().map(|&(at, _)| at).filter(|_| entered);
            let tall = candidates
                .iter()
                .any(|candidate| candidate.thumbnail.is_some());
            let clicked = self.gallery(
                &format!("##gallery{serial}"),
                found,
                current,
                candidates.len(),
                tall,
            );
            let cancelled = self.button("Cancel") || self.dismissed();
            (clicked.or(first), cancelled)
        });
        self.disabled.set(disabled);
        let chosen = chosen.filter(|&at| at < candidates.len());
        if chosen.is_some() || cancelled {
            *self.picking.borrow_mut() = None;
            let mut forms = self.forms.borrow_mut();
            forms.dialog = None;
            forms.panels.remove(&Panel::Dialog);
        } else if let Some(picking) = self.picking.borrow_mut().as_mut() {
            picking.search = search;
        }
        chosen
    }

    /// The field of a search. Returns whether Enter was typed in it.
    fn search(&self, label: &str, text: &mut String) -> bool {
        let id = self.id(label);
        let mut entered = false;
        self.take(id, |action| {
            match action {
                Action::Text(typed) => text.clone_from(typed),
                Action::Press => entered = true,
                _ => return false,
            }
            true
        });
        self.put(id, Control::Search(text.clone()));
        entered
    }

    /// The list to choose from. Returns the place of the candidate that was clicked.
    fn gallery(
        &self,
        label: &str,
        items: Vec<(usize, Candidate)>,
        current: Option<usize>,
        total: usize,
        tall: bool,
    ) -> Option<usize> {
        let id = self.id(label);
        let mut clicked = None;
        self.take(id, |action| match action {
            Action::Index(index) => {
                clicked = Some(*index);
                true
            }
            _ => false,
        });
        self.put(
            id,
            Control::Gallery {
                items,
                current,
                total,
                tall,
            },
        );
        clicked
    }

    /// A button that opens a menu of `(name, help, group)` choices (see `Choice`).
    /// Returns the choice that was made.
    pub fn menu_button(
        &self,
        label: &str,
        choices: &[(&str, &str, &'static str)],
    ) -> Option<usize> {
        let id = self.id(label);
        let choices: Vec<Choice> = choices
            .iter()
            .map(|&(name, help, group)| Choice {
                name: name.to_owned(),
                help: help.to_owned(),
                group,
            })
            .collect();
        let count = choices.len();
        let name = shown(label);
        self.put(id, Control::Menu { name, choices });
        self.picked(id, count)
    }

    pub fn color(&self, label: &str, value: &mut [f32; 3]) -> bool {
        let id = self.id(label);
        let mut changed = false;
        self.take(id, |action| match action {
            Action::Color(color) => {
                *value = *color;
                changed = true;
                true
            }
            _ => false,
        });
        self.put(id, Control::Color(*value));
        changed
    }

    /// A chart of `[time, value]` keys that the mouse moves, adds and removes, of values
    /// from 0 to `most`. Returns whether the user changed them.
    pub fn curve(&self, label: &str, most: f32, keys: &mut Vec<[f32; 2]>) -> bool {
        let id = self.id(label);
        let mut changed = false;
        self.take(id, |action| match action {
            Action::Curve(moved) => {
                keys.clone_from(moved);
                changed = true;
                true
            }
            _ => false,
        });
        // The first of these that holds the highest key, with a little room over it.
        let highest = keys.iter().fold(0.0_f32, |high, key| high.max(key[1]));
        let top = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0]
            .into_iter()
            .find(|&top| highest <= top)
            .unwrap_or(most)
            .min(most);
        self.put(
            id,
            Control::Curve {
                keys: keys.clone(),
                top,
                most,
            },
        );
        changed
    }

    /// A bar of colours with `[time, red, green, blue]` keys that the mouse moves, adds
    /// and removes. `picked` is the key whose colour the caller shows. Returns whether
    /// the user changed the keys.
    pub fn gradient(&self, label: &str, keys: &mut Vec<[f32; 4]>, picked: &mut usize) -> bool {
        let id = self.id(label);
        let mut changed = false;
        self.take(id, |action| match action {
            Action::Gradient(moved, chosen) => {
                changed = moved != keys;
                keys.clone_from(moved);
                *picked = *chosen;
                true
            }
            _ => false,
        });
        *picked = (*picked).min(keys.len().saturating_sub(1));
        self.put(
            id,
            Control::Gradient {
                keys: keys.clone(),
                picked: *picked,
            },
        );
        changed
    }

    /// Buttons side by side, `side` units high, on as many rows as they need. Returns
    /// the one that was pressed.
    pub fn tools(&self, label: &str, tools: Vec<Tool>, side: f32) -> Option<usize> {
        let id = self.id(label);
        let count = tools.len();
        self.put(id, Control::Tools { tools, side });
        self.picked(id, count)
    }

    /// A line of a list, after the last one. `key` tells it from the others.
    pub fn line(&self, key: impl Hash, mut line: Line) -> LineActions {
        line.id = self.line_id(key);
        let mut actions = LineActions::default();
        self.take(line.id, |action| {
            match action {
                Action::Press => actions.clicked = true,
                Action::DoubleClick => actions.double_clicked = true,
                Action::Toggle => actions.toggled = true,
                Action::Text(name) => actions.renamed = Some(name.clone()),
                Action::Cancel => actions.cancelled = true,
                Action::Drop(drag) => actions.dropped = Some(drag.clone()),
                Action::Index(choice) => actions.chosen = Some(*choice),
                _ => return false,
            }
            true
        });
        if actions.toggled {
            // The line shows it from the next frame on.
            let mut open = self.open_lines.borrow_mut();
            if line.open == Some(true) {
                open.remove(&line.id);
            } else {
                open.insert(line.id);
            }
        }
        let mut rows = self.rows.borrow_mut();
        if let Some(Control::Lines(lines)) = rows
            .last_mut()
            .and_then(|row| row.items.last_mut())
            .map(|item| &mut item.control)
        {
            lines.push(line);
        } else {
            drop(rows);
            self.put(DISMISS, Control::Lines(vec![line]));
        }
        actions
    }

    /// The height that is left under the rest of the panel, where something can be dropped
    /// and the right button opens `menu`.
    pub fn drop_room(&self, label: &str, takes: Takes, menu: Option<ContextMenu>) -> RoomActions {
        let id = self.id(label);
        let mut actions = RoomActions::default();
        self.take(id, |action| {
            match action {
                Action::Drop(drag) => actions.dropped = Some(drag.clone()),
                Action::Index(choice) => actions.chosen = Some(*choice),
                _ => return false,
            }
            true
        });
        self.put(id, Control::DropRoom { takes, menu });
        actions
    }

    fn line_id(&self, key: impl Hash) -> Id {
        let mut hasher = DefaultHasher::new();
        (self.panel.get(), "line", key).hash(&mut hasher);
        hasher.finish() | 1
    }

    /// Whether what is under a line shows. It does not until the line is opened.
    pub fn is_line_open(&self, key: impl Hash) -> bool {
        self.open_lines.borrow().contains(&self.line_id(key))
    }

    /// Shows what is under a line, from the next frame on.
    pub fn open_line(&self, key: impl Hash) {
        self.open_lines.borrow_mut().insert(self.line_id(key));
    }

    /// Folds every row of the trees of this window.
    pub fn close_lines(&self) {
        self.open_lines.borrow_mut().clear();
    }

    /// Room for the engine to draw in, in interface units. Returns where the interface
    /// put it, in pixels.
    pub fn patch(&self, label: &str, size: [f32; 2]) -> Option<[f32; 4]> {
        let id = self.id(label);
        self.put(id, Control::Patch(size));
        self.patches.borrow().get(&id).copied()
    }

    pub fn menu(&self, name: &'static str, contents: impl FnOnce()) {
        self.forms.borrow_mut().menus.push(Menu {
            name,
            entries: Vec::new(),
        });
        contents();
    }

    fn menu_entry(&self, entry: MenuEntry) {
        if let Some(menu) = self.forms.borrow_mut().menus.last_mut() {
            menu.entries.push(entry);
        }
    }

    pub fn menu_item(&self, name: &str, shortcut: &'static str, enabled: bool) -> bool {
        self.push_menu_item(name, shortcut, enabled, false)
    }

    pub fn menu_toggle(&self, name: &str, value: &mut bool) {
        *value ^= self.push_menu_item(name, "", true, *value);
    }

    fn push_menu_item(
        &self,
        name: &str,
        shortcut: &'static str,
        enabled: bool,
        checked: bool,
    ) -> bool {
        let id = self.id(name);
        self.menu_entry(MenuEntry::Item {
            id,
            name: name.to_owned(),
            shortcut,
            enabled,
            checked,
        });
        self.pressed(id)
    }

    pub fn menu_separator(&self) {
        self.menu_entry(MenuEntry::Separator);
    }
}
