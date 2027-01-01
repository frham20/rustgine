//! The panel of an effect of the library: its light, what an entity can change of it,
//! and its emitters. Those who play it follow a change at once; the file is written when
//! the mouse lets go.

use super::{
    form::{Candidate, Panel, Picture, Scale, Thumbnail, Ui},
    panels::{heading, label, section, toggle, tooltip, value_column},
    thumbnails,
};
use crate::{
    editor::{
        effect_library::EffectLibrary, effect_view::EffectView, texture_library::TextureLibrary,
    },
    grass::linear,
    vfx::{
        Blend, Collision, Effect, EffectLight, Emitter, Facing, ShapeKind, Space, Sprite,
        MAX_EMITTERS, MAX_PARTICLES, MAX_WARMUP_S,
    },
};

const SHAPES: [(&str, ShapeKind); 5] = [
    ("Point", ShapeKind::Point),
    ("Sphere", ShapeKind::Sphere),
    ("Box", ShapeKind::Box),
    ("Disc", ShapeKind::Disc),
    ("Cone", ShapeKind::Cone),
];
const SPACES: [(&str, Space); 3] = [
    ("World", Space::World),
    ("Entity", Space::Entity),
    ("Camera", Space::Camera),
];
const COLLISIONS: [(&str, Collision); 4] = [
    ("None", Collision::None),
    ("Bounce", Collision::Bounce),
    ("Slide", Collision::Slide),
    ("Die", Collision::Die),
];
const BLENDS: [(&str, Blend); 2] = [("Additive", Blend::Additive), ("Alpha", Blend::Alpha)];
const FACINGS: [(&str, Facing); 4] = [
    ("Camera", Facing::Camera),
    ("Flat", Facing::Flat),
    ("Ribbon", Facing::Ribbon),
    ("Solid", Facing::Solid),
];
const SPRITES: [(&str, Sprite); 3] = [
    ("Soft glow", Sprite::Soft),
    ("Puff", Sprite::Puff),
    ("Disc", Sprite::Disc),
];

/// The widest names of the values, which the column of the values makes room for.
const NAMES: [&str; 4] = [
    "Born per metre",
    "Bounce keeps",
    "Entity speed",
    "Flipbook cycles",
];

/// What was asked of the list of the emitters, done once they have all been drawn.
enum Asked {
    Add,
    Duplicate(usize),
    Remove(usize),
    /// Swaps an emitter with the one before it.
    Raise(usize),
}

pub fn draw(
    ui: &Ui,
    library: &mut EffectLibrary,
    textures: &TextureLibrary,
    view: &mut EffectView,
) {
    ui.panel(Panel::Effect, || {
        let chosen = library.selected().and_then(|id| library.get(id));
        let Some((name, old)) = chosen.map(|entry| (entry.name.clone(), entry.effect.clone()))
        else {
            ui.text_dim("No effect is open.");
            return;
        };
        let mut effect = (*old).clone();
        ui.text(name);
        let particles: u32 = (0..effect.emitters.len())
            .map(|at| effect.capacity_of(at))
            .sum();
        let count = effect.emitters.len();
        let word = if count == 1 { "emitter" } else { "emitters" };
        ui.text_dim(format!("{count} {word}, up to {particles} particles"));
        ui.space();
        let column = value_column(ui, &NAMES);
        general(ui, column, &mut effect);
        light(ui, column, &mut effect);
        let mut asked = None;
        let count = effect.emitters.len();
        // The names as they were, and which of them others can be born from.
        let names: Vec<(String, bool)> = (effect.emitters.iter())
            .map(|emitter| (emitter.name.clone(), emitter.born_from.is_empty()))
            .collect();
        for (at, emitter) in effect.emitters.iter_mut().enumerate() {
            // The first one is open: the panel says what it can do.
            let title = format!("{}###effect_emitter{at}", emitter.name);
            if !section(ui, &title, at == 0) {
                continue;
            }
            if let Some(chosen) = buttons(ui, at, count) {
                asked = Some(chosen);
            }
            let picked = &mut view.picked[at.min(MAX_EMITTERS - 1)];
            let sources: Vec<&str> = (names.iter().enumerate())
                .filter(|(place, (_, own))| *place != at && *own)
                .map(|(_, (name, _))| name.as_str())
                .collect();
            let fields = Fields {
                ui,
                column,
                at,
                sources: &sources,
            };
            fields.draw(emitter, textures, picked);
        }
        // Those born from an emitter that was renamed follow its new name.
        for (at, (old_name, _)) in names.iter().enumerate() {
            let name = effect.emitters[at].name.clone();
            if name != *old_name {
                for other in &mut effect.emitters {
                    if other.born_from == *old_name {
                        other.born_from.clone_from(&name);
                    }
                }
            }
        }
        ui.space();
        {
            let _full = ui.disabled(count >= MAX_EMITTERS);
            if ui.wide_button("Add emitter") {
                asked = Some(Asked::Add);
            }
        }
        tooltip(
            ui,
            "Another kind of particle in the same effect, up to 8. They are drawn in the order \
             of this list.",
        );
        match asked {
            Some(Asked::Add) => {
                effect.emitters.push(Emitter {
                    name: format!("Emitter {}", count + 1),
                    ..Emitter::default()
                });
            }
            Some(Asked::Duplicate(at)) => {
                let copy = effect.emitters[at].clone();
                effect.emitters.insert(at + 1, copy);
            }
            Some(Asked::Remove(at)) => {
                effect.emitters.remove(at);
            }
            Some(Asked::Raise(at)) => effect.emitters.swap(at - 1, at),
            None => {}
        }
        if effect != *old {
            effect.emitters = effect.emitters.into_iter().map(Emitter::clamped).collect();
            library.edit(effect);
        }
        // Once the mouse lets go.
        library.save_asked |= library.changed && ui.held.get().is_none();
    });
}

/// The row of buttons of an emitter.
fn buttons(ui: &Ui, at: usize, count: usize) -> Option<Asked> {
    let mut asked = None;
    {
        let _first = ui.disabled(at == 0);
        if ui.icon_button(&format!("Draw before##fx_raise{at}"), Picture::Up) {
            asked = Some(Asked::Raise(at));
        }
    }
    tooltip(ui, "Draw this emitter before the one above it.");
    ui.same_line();
    {
        let _full = ui.disabled(count >= MAX_EMITTERS);
        if ui.icon_button(&format!("Duplicate##fx_copy{at}"), Picture::Duplicate) {
            asked = Some(Asked::Duplicate(at));
        }
    }
    tooltip(ui, "Add a copy of this emitter.");
    ui.same_line();
    {
        let _last = ui.disabled(count == 1);
        if ui.icon_button(&format!("Remove##fx_remove{at}"), Picture::Trash) {
            asked = Some(Asked::Remove(at));
        }
    }
    tooltip(ui, "Remove this emitter from the effect.");
    asked
}

/// The choice of a word of `words`.
fn choose<T: Copy + PartialEq>(ui: &Ui, id: &str, words: &[(&str, T)], value: &mut T) {
    let mut at = words
        .iter()
        .position(|(_, known)| known == value)
        .unwrap_or(0);
    let names: Vec<&str> = words.iter().map(|&(name, _)| name).collect();
    if ui.combo(id, &mut at, &names) {
        *value = words[at].1;
    }
}

fn general(ui: &Ui, column: f32, effect: &mut Effect) {
    if !section(ui, "Effect##fx_general", true) {
        return;
    }
    label(ui, column, "Warm-up");
    ui.slider(
        "##fx_warmup",
        [0.0, MAX_WARMUP_S],
        Scale::Linear,
        "%.1f s",
        &mut effect.warmup_s,
    );
    tooltip(
        ui,
        "How far the effect is run ahead when it starts, so that a fire does not begin empty. \
         A blast wants 0.",
    );
    heading(ui, "Entities can change");
    let exposed = &mut effect.exposed;
    for (name, value, help) in [
        (
            "Brightness",
            &mut exposed.intensity,
            "of the particles and of the light",
        ),
        (
            "Colour",
            &mut exposed.color,
            "that multiplies those of the effect",
        ),
        ("Size", &mut exposed.size, "of the particles"),
        ("Rate", &mut exposed.rate, "of the births"),
    ] {
        toggle(ui, column, name, &format!("##fx_exposed_{name}"), value);
        tooltip(
            ui,
            &format!("Each Effect component can then set its own factor {help}."),
        );
    }
}

fn light(ui: &Ui, column: f32, effect: &mut Effect) {
    if !section(ui, "Light##fx_light", effect.light.is_some()) {
        return;
    }
    let mut on = effect.light.is_some();
    toggle(ui, column, "Casts light", "##fx_light_on", &mut on);
    tooltip(
        ui,
        "A point light with the effect, which goes out with its last particle.",
    );
    if on != effect.light.is_some() {
        effect.light = on.then(EffectLight::default);
    }
    let Some(light) = &mut effect.light else {
        return;
    };
    label(ui, column, "Colour");
    let mut shown = light.color.map(screen);
    if ui.color("##fx_light_color", &mut shown) {
        light.color = shown.map(linear);
    }
    label(ui, column, "Intensity");
    ui.slider(
        "##fx_light_intensity",
        [0.1, 1_000.0],
        Scale::Logarithmic,
        "%.1f",
        &mut light.intensity,
    );
    label(ui, column, "Range");
    ui.slider(
        "##fx_light_range",
        [0.5, 500.0],
        Scale::Logarithmic,
        "%.1f m",
        &mut light.range_m,
    );
    heading(ui, "Offset");
    triple(ui, "fx_light_offset", &mut light.offset, -100.0, 100.0);
    label(ui, column, "Flicker");
    ui.slider(
        "##fx_light_flicker",
        [0.0, 1.0],
        Scale::Linear,
        "%.2f",
        &mut light.flicker,
    );
    label(ui, column, "Fades over");
    ui.slider(
        "##fx_light_fade",
        [0.0, 60.0],
        Scale::Drag(0.02),
        "%.2f s",
        &mut light.fade_s,
    );
    tooltip(
        ui,
        "The light dies out over this time from the start, as that of a blast. 0: it stays.",
    );
}

/// The sRGB value of a linear one, as the colour controls show it.
pub fn screen(value: f32) -> f32 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// Three numbers of metres along x, y and z.
fn triple(ui: &Ui, id: &str, values: &mut [f32; 3], min: f32, max: f32) {
    for (axis, (value, name)) in values.iter_mut().zip(["x", "y", "z"]).enumerate() {
        if axis > 0 {
            ui.same_line();
        }
        ui.slider(
            &format!("##{id}_{name}"),
            [min, max],
            Scale::Drag(0.01),
            &format!("{name} %.2f"),
            value,
        );
    }
}

/// The controls of one emitter.
struct Fields<'a> {
    ui: &'a Ui,
    column: f32,
    /// Its place in the effect, which tells its controls from those of the others.
    at: usize,
    /// The names of the emitters that it can be born from.
    sources: &'a [&'a str],
}

impl Fields<'_> {
    fn id(&self, name: &str) -> String {
        format!("##fx_{name}{}", self.at)
    }

    /// A number that is dragged or typed.
    fn number(
        &self,
        name: &str,
        id: &str,
        [min, max]: [f32; 2],
        speed: f64,
        format: &str,
        value: &mut f32,
    ) {
        label(self.ui, self.column, name);
        self.ui
            .slider(&self.id(id), [min, max], Scale::Drag(speed), format, value);
    }

    /// The least and the most of a value that is drawn for each particle.
    fn range(
        &self,
        name: &str,
        id: &str,
        [min, max]: [f32; 2],
        speed: f64,
        format: &str,
        [from, to]: &mut [f32; 2],
    ) {
        label(self.ui, self.column, name);
        let low = format!("{}_from", self.id(id));
        if self
            .ui
            .slider(&low, [min, max], Scale::Drag(speed), format, from)
        {
            *to = to.max(*from);
        }
        self.ui.same_line();
        let high = format!("{}_to", self.id(id));
        if self
            .ui
            .slider(&high, [min, max], Scale::Drag(speed), format, to)
        {
            *from = from.min(*to);
        }
    }

    fn flag(&self, name: &str, id: &str, value: &mut bool) {
        toggle(self.ui, self.column, name, &self.id(id), value);
    }

    fn draw(&self, emitter: &mut Emitter, textures: &TextureLibrary, picked: &mut usize) {
        let ui = self.ui;
        label(ui, self.column, "Name");
        if let Some(name) = ui.committed_field(&self.id("name"), "Name", &emitter.name) {
            emitter.name = name;
        }
        self.births(emitter);
        self.shape(emitter);
        self.start(emitter);
        self.motion(emitter);
        self.over_life(emitter, picked);
        self.drawing(emitter, textures);
    }

    /// Whether its particles are born where those of another emitter die.
    fn born_from(&self, emitter: &mut Emitter) {
        let ui = self.ui;
        label(ui, self.column, "At deaths of");
        let mut names = vec!["None"];
        names.extend_from_slice(self.sources);
        let chosen = self.sources.iter().position(|&n| n == emitter.born_from);
        let missing = chosen.is_none() && !emitter.born_from.is_empty();
        let mut at = chosen.map_or(0, |at| at + 1);
        if missing {
            at = names.len();
            names.push("Missing emitter");
        }
        if ui.combo(&self.id("born_from"), &mut at, &names) && at <= self.sources.len() {
            emitter.born_from =
                (at.checked_sub(1)).map_or_else(String::new, |at| self.sources[at].to_owned());
            if at > 0 && emitter.burst == 0 {
                emitter.burst = 3;
            }
        }
        tooltip(
            ui,
            "Born where the particles of another emitter die: splashes, the stars of a \
             firework. None: births of its own.",
        );
    }

    fn births(&self, emitter: &mut Emitter) {
        let ui = self.ui;
        ui.separator("Births");
        self.born_from(emitter);
        if !emitter.born_from.is_empty() {
            self.whole("Born at each", "burst", 1_000, &mut emitter.burst);
            tooltip(ui, "How many are born at each death.");
            self.flag("Only at hits", "on_hit", &mut emitter.on_hit);
            tooltip(
                ui,
                "Only where the other dies against the ground or the sea, which its Collision \
                 must be Die for.",
            );
            return;
        }
        self.number(
            "Per second",
            "rate",
            [0.0, 100_000.0],
            0.5,
            "%.1f",
            &mut emitter.rate,
        );
        self.whole("Burst", "burst", MAX_PARTICLES, &mut emitter.burst);
        tooltip(
            ui,
            "Born at once when it starts, and at the start of each loop.",
        );
        self.number(
            "Born per metre",
            "per_metre",
            [0.0, 1_000.0],
            0.1,
            "%.1f",
            &mut emitter.per_metre,
        );
        tooltip(ui, "Born for each metre that the entity moves: a trail.");
        self.number(
            "Duration",
            "duration",
            [0.0, 3_600.0],
            0.02,
            "%.2f s",
            &mut emitter.duration_s,
        );
        tooltip(ui, "How long it emits. 0: without end.");
        self.flag("Loop", "loop", &mut emitter.loops);
        self.whole(
            "Most alive",
            "max",
            MAX_PARTICLES,
            &mut emitter.max_particles,
        );
        tooltip(ui, "Past it, the oldest make room for the newest.");
    }

    fn whole(&self, name: &str, id: &str, max: u32, value: &mut u32) {
        label(self.ui, self.column, name);
        self.ui.whole_number(&self.id(id), max, value);
    }

    fn shape(&self, emitter: &mut Emitter) {
        let ui = self.ui;
        ui.separator("Shape");
        label(ui, self.column, "Born in");
        choose(ui, &self.id("shape"), &SHAPES, &mut emitter.shape.kind);
        match emitter.shape.kind {
            ShapeKind::Point => {}
            ShapeKind::Box => {
                heading(ui, "Box");
                triple(ui, &self.id("box"), &mut emitter.shape.size, 0.0, 200.0);
            }
            ShapeKind::Sphere | ShapeKind::Disc | ShapeKind::Cone => self.number(
                "Radius",
                "radius",
                [0.0, 100.0],
                0.01,
                "%.2f m",
                &mut emitter.shape.radius,
            ),
        }
        heading(ui, "Offset");
        triple(ui, &self.id("offset"), &mut emitter.offset, -100.0, 100.0);
        if emitter.shape.kind != ShapeKind::Sphere {
            self.number(
                "Spread",
                "spread",
                [0.0, 180.0],
                0.5,
                "%.0f deg",
                &mut emitter.spread_deg,
            );
            tooltip(
                ui,
                "How far from the up axis of the entity particles leave.",
            );
        }
    }

    fn start(&self, emitter: &mut Emitter) {
        let ui = self.ui;
        ui.separator("At birth");
        let seconds = [0.05, 60.0];
        self.range(
            "Lifetime",
            "life",
            seconds,
            0.02,
            "%.2f s",
            &mut emitter.lifetime_s,
        );
        self.range(
            "Speed",
            "speed",
            [-200.0, 200.0],
            0.02,
            "%.2f",
            &mut emitter.speed,
        );
        tooltip(
            ui,
            "In metres per second. Below 0, a particle leaves the other way: down, or into \
             the shape.",
        );
        self.number(
            "Entity speed",
            "inherit",
            [0.0, 1.0],
            0.005,
            "%.2f",
            &mut emitter.inherit,
        );
        tooltip(
            ui,
            "The part of the speed of the entity that a particle starts with.",
        );
        self.range(
            "Size",
            "size",
            [0.002, 100.0],
            0.005,
            "%.3f m",
            &mut emitter.size_m,
        );
        self.range(
            "Spin",
            "spin",
            [-1_440.0, 1_440.0],
            1.0,
            "%.0f",
            &mut emitter.spin_deg,
        );
        tooltip(ui, "Degrees per second on the screen.");
    }

    fn motion(&self, emitter: &mut Emitter) {
        let ui = self.ui;
        ui.separator("Motion");
        label(ui, self.column, "Moves in");
        choose(ui, &self.id("space"), &SPACES, &mut emitter.space);
        tooltip(
            ui,
            "World: particles stay where they are when the entity moves, as smoke. Entity: \
             they move and turn with it, as an aura. Camera: they are born around the camera, \
             wherever the entity is, as rain.",
        );
        let pull = [0.0, 100.0];
        self.number(
            "Gravity",
            "gravity",
            pull,
            0.05,
            "%.2f",
            &mut emitter.gravity,
        );
        self.number(
            "Buoyancy",
            "buoyancy",
            pull,
            0.05,
            "%.2f",
            &mut emitter.buoyancy,
        );
        self.number("Drag", "drag", [0.0, 20.0], 0.02, "%.2f", &mut emitter.drag);
        tooltip(
            ui,
            "The part of its speed that a particle loses per second.",
        );
        self.number("Wind", "wind", [0.0, 1.0], 0.005, "%.2f", &mut emitter.wind);
        tooltip(
            ui,
            "How much of the ground wind of the map carries a particle.",
        );
        let turbulence = &mut emitter.turbulence;
        self.number(
            "Turbulence",
            "turbulence",
            pull,
            0.05,
            "%.2f",
            &mut turbulence.strength,
        );
        self.number(
            "Swirl size",
            "swirl",
            [0.05, 1_000.0],
            0.02,
            "%.2f m",
            &mut turbulence.scale_m,
        );
        self.number(
            "Vortex",
            "vortex",
            [-1_440.0, 1_440.0],
            1.0,
            "%.0f deg/s",
            &mut emitter.vortex_deg,
        );
        label(ui, self.column, "Collision");
        choose(
            ui,
            &self.id("collision"),
            &COLLISIONS,
            &mut emitter.collision,
        );
        tooltip(ui, "What a particle does on the ground and the sea.");
        if emitter.collision != Collision::None {
            self.flag("Hits objects", "on_objects", &mut emitter.on_objects);
            tooltip(
                ui,
                "Models, vehicles and trees too, as far as the view shows them: not what \
                 is hidden, and not for solid particles.",
            );
        }
        if emitter.collision == Collision::Bounce {
            self.number(
                "Bounce keeps",
                "bounce",
                [0.0, 1.0],
                0.005,
                "%.2f",
                &mut emitter.bounce,
            );
        }
    }

    fn over_life(&self, emitter: &mut Emitter, picked: &mut usize) {
        let ui = self.ui;
        ui.separator("Over life");
        const HOW: &str = "From birth on the left to death on the right. Drag a key, double-click \
                           to add one, right-click to remove one.";
        for (name, id, most, keys) in [
            ("Size", "size_curve", 20.0, &mut emitter.size_over_life),
            ("Spin", "spin_curve", 10.0, &mut emitter.spin_over_life),
            (
                "Opacity",
                "opacity_curve",
                1.0,
                &mut emitter.opacity_over_life,
            ),
        ] {
            heading(ui, name);
            ui.curve(&self.id(id), most, keys);
            tooltip(ui, HOW);
        }
        heading(ui, "Colour");
        ui.gradient(&self.id("gradient"), &mut emitter.color_over_life, picked);
        tooltip(
            ui,
            "Drag a key, double-click the bar to add one, right-click a key to remove it. The \
             colour of the picked key is below.",
        );
        if let Some(key) = emitter.color_over_life.get_mut(*picked) {
            label(ui, self.column, "Key colour");
            let mut shown = [key[1], key[2], key[3]].map(screen);
            if ui.color(&self.id("key_color"), &mut shown) {
                [key[1], key[2], key[3]] = shown.map(linear);
            }
        }
        self.number(
            "Intensity",
            "intensity",
            [0.0, 1_000.0],
            0.05,
            "%.2f",
            &mut emitter.intensity,
        );
        tooltip(ui, "Above 1, a particle is brighter than white.");
    }

    fn drawing(&self, emitter: &mut Emitter, textures: &TextureLibrary) {
        let ui = self.ui;
        ui.separator("Drawing");
        label(ui, self.column, "Blend");
        choose(ui, &self.id("blend"), &BLENDS, &mut emitter.blend);
        tooltip(
            ui,
            "Additive adds light: fire, sparks. Alpha covers: smoke, dust.",
        );
        label(ui, self.column, "Faces");
        choose(ui, &self.id("facing"), &FACINGS, &mut emitter.facing);
        tooltip(
            ui,
            "The camera, flat on the ground as a ring of dust, a ribbon: a strip from each \
             particle to the one born before it, as a trail in one piece, or solid: a small \
             rock that hides what is behind it, for debris.",
        );
        self.flag("Lit", "lit", &mut emitter.lit);
        tooltip(
            ui,
            "Lit by the Sun, the sky and the lights, instead of shining by itself.",
        );
        if emitter.facing != Facing::Ribbon {
            self.flag("Casts shadows", "casts_shadow", &mut emitter.casts_shadow);
            tooltip(
                ui,
                "Shades the ground and what stands under the particles from the Sun, near \
                 the camera: for smoke, dust and debris. Particles are not shaded by it.",
            );
        }
        label(ui, self.column, "Picture");
        choose(ui, &self.id("sprite"), &SPRITES, &mut emitter.sprite);
        heading(ui, "Texture");
        let entries = textures.entries();
        let none = Candidate::thumbnailed("None", Thumbnail::Empty);
        let candidates: Vec<Candidate> = std::iter::once(none)
            .chain(thumbnails::textures(textures))
            .collect();
        let known = emitter
            .texture
            .and_then(|id| entries.iter().position(|entry| entry.id == id));
        let current = match emitter.texture {
            None => Ok(0),
            Some(_) => known.map(|at| at + 1).ok_or("Missing texture"),
        };
        let picked = ui.reference(
            &self.id("texture"),
            "Select a texture",
            &candidates,
            current,
        );
        if let Some(picked) = picked.filter(|&picked| Ok(picked) != current) {
            let entry = picked.checked_sub(1).and_then(|at| entries.get(at));
            emitter.texture = entry.map(|entry| entry.id);
        }
        tooltip(
            ui,
            "A texture of the library, with its alpha, in place of the picture.",
        );
        if emitter.texture.is_some() {
            let flipbook = &mut emitter.flipbook;
            self.whole("Columns", "columns", 64, &mut flipbook.columns);
            self.whole("Rows", "rows", 64, &mut flipbook.rows);
            self.number(
                "Flipbook cycles",
                "cycles",
                [0.0, 1_000.0],
                0.02,
                "%.2f",
                &mut flipbook.cycles,
            );
        }
        self.number(
            "Streak",
            "stretch",
            [0.0, 1.0],
            0.001,
            "%.3f s",
            &mut emitter.stretch_s,
        );
        tooltip(
            ui,
            "A fast particle is drawn as long as its speed times this.",
        );
        self.number(
            "Seen up to",
            "distance",
            [1.0, 10_000.0],
            1.0,
            "%.0f m",
            &mut emitter.distance_m,
        );
    }
}

/// Writes what the panel asked to be written. Call it between frames.
pub fn perform(library: &mut EffectLibrary) -> Result<(), String> {
    if std::mem::take(&mut library.save_asked) {
        library.save()?;
    }
    Ok(())
}
