//! The effects that a new one of the library can start from.

use super::{
    Blend, Collision, Effect, EffectLight, Emitter, Exposed, Facing, Shape, ShapeKind, Space,
    Sprite, Turbulence,
};

pub struct Template {
    pub name: &'static str,
    pub help: &'static str,
    pub make: fn() -> Effect,
}

pub const TEMPLATES: [Template; 11] = [
    Template {
        name: "Campfire",
        help: "Flames, sparks and smoke, with their light.",
        make: Effect::campfire,
    },
    Template {
        name: "Chimney smoke",
        help: "A column of smoke that the wind carries.",
        make: chimney_smoke,
    },
    Template {
        name: "Sparks",
        help: "Bursts of sparks that fall and bounce, as from a broken cable.",
        make: sparks,
    },
    Template {
        name: "Dust",
        help: "Dust kicked up from the ground, with a trail behind what moves.",
        make: dust,
    },
    Template {
        name: "Explosion",
        help: "One blast: fireball, smoke, embers, flying rocks and a ring of dust.",
        make: explosion,
    },
    Template {
        name: "Fountain",
        help: "A jet of water that falls back, with a little mist.",
        make: fountain,
    },
    Template {
        name: "Rain",
        help: "Rain around the camera, wherever the entity is, with its splashes.",
        make: rain,
    },
    Template {
        name: "Snow",
        help: "Snow that drifts down around the camera, wherever the entity is.",
        make: snow,
    },
    Template {
        name: "Fireflies",
        help: "Small lights that wander around the camera.",
        make: fireflies,
    },
    Template {
        name: "Fireworks",
        help: "Rockets that burst into stars.",
        make: fireworks,
    },
    Template {
        name: "Trail",
        help: "A glowing ribbon behind what moves.",
        make: trail,
    },
];

fn shape(kind: ShapeKind, radius: f32) -> Shape {
    Shape {
        kind,
        radius,
        size: [1.0; 3],
    }
}

fn disc(radius: f32) -> Shape {
    shape(ShapeKind::Disc, radius)
}

const NOTHING_EXPOSED: Exposed = Exposed {
    intensity: false,
    color: false,
    size: false,
    rate: false,
};

const ALL_EXPOSED: Exposed = Exposed {
    intensity: true,
    color: true,
    size: true,
    rate: true,
};

/// An emitter that gives all its particles at once, then nothing.
fn blast(name: &str, count: u32) -> Emitter {
    Emitter {
        name: name.to_owned(),
        max_particles: count,
        rate: 0.0,
        burst: count,
        duration_s: 0.1,
        loops: false,
        ..Emitter::default()
    }
}

impl Effect {
    /// A wood fire: flames, sparks and smoke.
    pub fn campfire() -> Self {
        let flames = Emitter {
            name: "Flames".to_owned(),
            max_particles: 300,
            rate: 120.0,
            offset: [0.0, 0.1, 0.0],
            shape: disc(0.24),
            spread_deg: 12.0,
            lifetime_s: [0.4, 1.0],
            speed: [0.3, 0.9],
            size_m: [0.16, 0.32],
            buoyancy: 2.6,
            drag: 1.2,
            turbulence: Turbulence {
                strength: 2.5,
                scale_m: 0.35,
            },
            size_over_life: vec![[0.0, 0.7], [0.25, 1.0], [1.0, 0.2]],
            opacity_over_life: vec![[0.0, 0.0], [0.15, 0.6], [0.7, 0.28], [1.0, 0.0]],
            color_over_life: vec![
                [0.0, 1.0, 0.7, 0.25],
                [0.35, 1.0, 0.34, 0.04],
                [1.0, 0.45, 0.025, 0.0],
            ],
            wind: 0.25,
            intensity: 1.9,
            stretch_s: 0.14,
            sprite: Sprite::Puff,
            ..Emitter::default()
        };
        let sparks = Emitter {
            name: "Sparks".to_owned(),
            max_particles: 100,
            rate: 14.0,
            offset: [0.0, 0.25, 0.0],
            shape: disc(0.2),
            spread_deg: 30.0,
            lifetime_s: [0.8, 2.0],
            speed: [0.8, 2.2],
            size_m: [0.01, 0.02],
            buoyancy: 1.0,
            drag: 0.6,
            turbulence: Turbulence {
                strength: 3.0,
                scale_m: 0.6,
            },
            wind: 0.4,
            collision: Collision::Bounce,
            on_objects: true,
            opacity_over_life: vec![[0.0, 1.0], [0.7, 1.0], [1.0, 0.0]],
            color_over_life: vec![[0.0, 1.0, 0.6, 0.2], [1.0, 1.0, 0.25, 0.03]],
            intensity: 12.0,
            stretch_s: 0.04,
            sprite: Sprite::Disc,
            distance_m: 80.0,
            ..Emitter::default()
        };
        let smoke = Emitter {
            name: "Smoke".to_owned(),
            max_particles: 120,
            rate: 9.0,
            offset: [0.0, 0.8, 0.0],
            shape: disc(0.15),
            spread_deg: 10.0,
            lifetime_s: [4.0, 7.0],
            speed: [0.5, 0.9],
            size_m: [0.4, 0.6],
            spin_deg: [-30.0, 30.0],
            buoyancy: 0.45,
            drag: 0.4,
            turbulence: Turbulence {
                strength: 0.5,
                scale_m: 1.5,
            },
            wind: 1.0,
            size_over_life: vec![[0.0, 0.8], [1.0, 3.5]],
            opacity_over_life: vec![[0.0, 0.0], [0.15, 0.3], [0.6, 0.18], [1.0, 0.0]],
            color_over_life: vec![[0.0, 0.16, 0.15, 0.14], [1.0, 0.4, 0.4, 0.42]],
            blend: Blend::Alpha,
            lit: true,
            sprite: Sprite::Puff,
            casts_shadow: true,
            distance_m: 400.0,
            ..Emitter::default()
        };
        // The smoke is drawn first, behind what shines.
        Self {
            emitters: vec![smoke, flames, sparks],
            warmup_s: 7.0,
            light: Some(EffectLight {
                color: [1.0, 0.48, 0.16],
                intensity: 14.0,
                range_m: 14.0,
                offset: [0.0, 0.7, 0.0],
                flicker: 0.25,
                fade_s: 0.0,
            }),
            exposed: NOTHING_EXPOSED,
        }
    }
}

fn chimney_smoke() -> Effect {
    let smoke = Emitter {
        name: "Smoke".to_owned(),
        max_particles: 160,
        rate: 14.0,
        shape: disc(0.18),
        spread_deg: 7.0,
        lifetime_s: [7.0, 10.0],
        speed: [0.9, 1.4],
        size_m: [0.35, 0.55],
        spin_deg: [-20.0, 20.0],
        buoyancy: 0.3,
        drag: 0.25,
        turbulence: Turbulence {
            strength: 0.4,
            scale_m: 2.0,
        },
        wind: 1.0,
        size_over_life: vec![[0.0, 0.8], [0.4, 2.5], [1.0, 6.0]],
        opacity_over_life: vec![[0.0, 0.0], [0.08, 0.4], [0.5, 0.2], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.22, 0.21, 0.2], [1.0, 0.5, 0.5, 0.52]],
        blend: Blend::Alpha,
        lit: true,
        sprite: Sprite::Puff,
        casts_shadow: true,
        distance_m: 600.0,
        ..Emitter::default()
    };
    Effect {
        emitters: vec![smoke],
        warmup_s: 10.0,
        light: None,
        exposed: ALL_EXPOSED,
    }
}

fn sparks() -> Effect {
    let sparks = Emitter {
        name: "Sparks".to_owned(),
        max_particles: 400,
        rate: 4.0,
        burst: 60,
        duration_s: 1.6,
        spread_deg: 75.0,
        lifetime_s: [0.5, 1.3],
        speed: [1.5, 5.5],
        size_m: [0.008, 0.018],
        gravity: 9.8,
        drag: 0.4,
        collision: Collision::Bounce,
        on_objects: true,
        opacity_over_life: vec![[0.0, 1.0], [0.6, 1.0], [1.0, 0.0]],
        color_over_life: vec![
            [0.0, 0.85, 0.92, 1.0],
            [0.3, 1.0, 0.75, 0.3],
            [1.0, 1.0, 0.2, 0.02],
        ],
        intensity: 16.0,
        stretch_s: 0.035,
        sprite: Sprite::Disc,
        distance_m: 100.0,
        ..Emitter::default()
    };
    Effect {
        emitters: vec![sparks],
        warmup_s: 0.0,
        light: Some(EffectLight {
            color: [0.75, 0.84, 1.0],
            intensity: 3.0,
            range_m: 5.0,
            offset: [0.0, 0.1, 0.0],
            flicker: 1.0,
            fade_s: 0.0,
        }),
        exposed: ALL_EXPOSED,
    }
}

fn dust() -> Effect {
    let dust = Emitter {
        name: "Dust".to_owned(),
        max_particles: 600,
        rate: 12.0,
        per_metre: 8.0,
        offset: [0.0, 0.15, 0.0],
        shape: shape(ShapeKind::Cone, 0.6),
        spread_deg: 75.0,
        lifetime_s: [1.5, 3.0],
        speed: [0.3, 1.1],
        inherit: 0.15,
        size_m: [0.3, 0.6],
        spin_deg: [-40.0, 40.0],
        gravity: 0.05,
        drag: 1.4,
        turbulence: Turbulence {
            strength: 0.6,
            scale_m: 1.0,
        },
        wind: 0.6,
        collision: Collision::Slide,
        size_over_life: vec![[0.0, 0.6], [0.3, 1.6], [1.0, 2.8]],
        spin_over_life: vec![[0.0, 1.0], [1.0, 0.2]],
        opacity_over_life: vec![[0.0, 0.0], [0.1, 0.35], [0.5, 0.18], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.33, 0.26, 0.17], [1.0, 0.45, 0.38, 0.28]],
        blend: Blend::Alpha,
        lit: true,
        sprite: Sprite::Puff,
        casts_shadow: true,
        distance_m: 300.0,
        ..Emitter::default()
    };
    Effect {
        emitters: vec![dust],
        warmup_s: 2.0,
        light: None,
        exposed: ALL_EXPOSED,
    }
}

fn explosion() -> Effect {
    let ring = Emitter {
        name: "Ring".to_owned(),
        offset: [0.0, 0.15, 0.0],
        spread_deg: 0.0,
        lifetime_s: [0.9, 0.9],
        speed: [0.0, 0.0],
        size_m: [1.5, 1.5],
        size_over_life: vec![[0.0, 1.0], [0.3, 6.0], [1.0, 10.0]],
        opacity_over_life: vec![[0.0, 0.5], [0.3, 0.25], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.5, 0.42, 0.3]],
        blend: Blend::Alpha,
        facing: Facing::Flat,
        lit: true,
        sprite: Sprite::Puff,
        distance_m: 600.0,
        ..blast("Ring", 1)
    };
    let smoke = Emitter {
        offset: [0.0, 0.6, 0.0],
        shape: shape(ShapeKind::Sphere, 0.8),
        lifetime_s: [2.5, 4.5],
        speed: [1.0, 5.0],
        size_m: [0.9, 1.6],
        spin_deg: [-25.0, 25.0],
        buoyancy: 0.9,
        drag: 2.2,
        turbulence: Turbulence {
            strength: 1.0,
            scale_m: 1.5,
        },
        wind: 1.0,
        collision: Collision::Slide,
        size_over_life: vec![[0.0, 0.5], [0.2, 1.5], [1.0, 2.8]],
        opacity_over_life: vec![[0.0, 0.0], [0.08, 0.6], [0.5, 0.35], [1.0, 0.0]],
        color_over_life: vec![
            [0.0, 0.25, 0.12, 0.05],
            [0.2, 0.08, 0.07, 0.07],
            [1.0, 0.3, 0.3, 0.31],
        ],
        blend: Blend::Alpha,
        lit: true,
        sprite: Sprite::Puff,
        casts_shadow: true,
        distance_m: 600.0,
        ..blast("Smoke", 60)
    };
    let fire = Emitter {
        offset: [0.0, 0.6, 0.0],
        shape: shape(ShapeKind::Sphere, 0.5),
        lifetime_s: [0.35, 0.85],
        speed: [2.0, 9.0],
        size_m: [0.8, 1.5],
        spin_deg: [-60.0, 60.0],
        buoyancy: 2.0,
        drag: 4.5,
        size_over_life: vec![[0.0, 0.4], [0.2, 1.2], [1.0, 1.6]],
        opacity_over_life: vec![[0.0, 1.0], [0.3, 0.8], [1.0, 0.0]],
        color_over_life: vec![
            [0.0, 1.0, 0.85, 0.5],
            [0.3, 1.0, 0.4, 0.06],
            [1.0, 0.25, 0.04, 0.01],
        ],
        intensity: 5.0,
        sprite: Sprite::Puff,
        distance_m: 600.0,
        ..blast("Fireball", 90)
    };
    let embers = Emitter {
        offset: [0.0, 0.5, 0.0],
        shape: shape(ShapeKind::Sphere, 0.3),
        lifetime_s: [0.8, 2.2],
        speed: [6.0, 18.0],
        size_m: [0.025, 0.06],
        gravity: 9.8,
        drag: 0.5,
        collision: Collision::Bounce,
        on_objects: true,
        opacity_over_life: vec![[0.0, 1.0], [0.7, 1.0], [1.0, 0.0]],
        color_over_life: vec![[0.0, 1.0, 0.7, 0.3], [1.0, 1.0, 0.2, 0.02]],
        intensity: 14.0,
        stretch_s: 0.04,
        sprite: Sprite::Disc,
        distance_m: 300.0,
        ..blast("Embers", 120)
    };
    let debris = Emitter {
        offset: [0.0, 0.5, 0.0],
        shape: shape(ShapeKind::Sphere, 0.5),
        lifetime_s: [2.0, 4.0],
        speed: [4.0, 13.0],
        size_m: [0.08, 0.28],
        spin_deg: [-540.0, 540.0],
        gravity: 9.8,
        drag: 0.25,
        collision: Collision::Bounce,
        bounce: 0.3,
        size_over_life: vec![[0.0, 1.0], [0.85, 1.0], [1.0, 0.0]],
        spin_over_life: vec![[0.0, 1.0], [0.5, 0.5], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.17, 0.13, 0.09]],
        facing: Facing::Solid,
        lit: true,
        casts_shadow: true,
        distance_m: 400.0,
        ..blast("Debris", 45)
    };
    Effect {
        emitters: vec![ring, smoke, fire, embers, debris],
        warmup_s: 0.0,
        light: Some(EffectLight {
            color: [1.0, 0.55, 0.2],
            intensity: 120.0,
            range_m: 30.0,
            offset: [0.0, 1.5, 0.0],
            flicker: 0.2,
            fade_s: 0.8,
        }),
        exposed: ALL_EXPOSED,
    }
}

fn fountain() -> Effect {
    let jet = Emitter {
        name: "Jet".to_owned(),
        max_particles: 1500,
        rate: 700.0,
        shape: disc(0.05),
        spread_deg: 10.0,
        lifetime_s: [1.4, 1.7],
        speed: [6.0, 7.0],
        size_m: [0.03, 0.06],
        gravity: 9.8,
        drag: 0.1,
        wind: 0.15,
        collision: Collision::Die,
        on_objects: true,
        opacity_over_life: vec![[0.0, 0.8], [0.8, 0.5], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.7, 0.82, 0.9]],
        blend: Blend::Alpha,
        lit: true,
        stretch_s: 0.03,
        sprite: Sprite::Disc,
        distance_m: 200.0,
        ..Emitter::default()
    };
    let mist = Emitter {
        name: "Mist".to_owned(),
        max_particles: 60,
        rate: 14.0,
        offset: [0.0, 1.6, 0.0],
        shape: shape(ShapeKind::Sphere, 0.4),
        lifetime_s: [1.5, 2.5],
        speed: [0.1, 0.5],
        size_m: [0.4, 0.7],
        gravity: 0.2,
        drag: 0.5,
        wind: 0.8,
        size_over_life: vec![[0.0, 0.6], [1.0, 2.0]],
        opacity_over_life: vec![[0.0, 0.0], [0.3, 0.1], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.75, 0.8, 0.85]],
        blend: Blend::Alpha,
        lit: true,
        sprite: Sprite::Puff,
        ..Emitter::default()
    };
    Effect {
        emitters: vec![mist, jet],
        warmup_s: 2.0,
        light: None,
        exposed: ALL_EXPOSED,
    }
}

/// A box of `size` metres around the camera, its middle `up` above it.
fn around_camera(name: &str, size: [f32; 3], up: f32) -> Emitter {
    Emitter {
        name: name.to_owned(),
        space: Space::Camera,
        offset: [0.0, up, 0.0],
        shape: Shape {
            kind: ShapeKind::Box,
            radius: 0.5,
            size,
        },
        spread_deg: 0.0,
        ..Emitter::default()
    }
}

/// Only how much of it falls is for an entity to change.
const RATE_EXPOSED: Exposed = Exposed {
    intensity: false,
    color: false,
    size: false,
    rate: true,
};

fn rain() -> Effect {
    let drops = Emitter {
        max_particles: 12_000,
        rate: 7_000.0,
        lifetime_s: [1.4, 1.9],
        speed: [-9.5, -8.0],
        size_m: [0.007, 0.011],
        gravity: 9.8,
        drag: 1.1,
        wind: 1.0,
        collision: Collision::Die,
        on_objects: true,
        opacity_over_life: vec![[0.0, 0.0], [0.08, 0.45], [1.0, 0.45]],
        color_over_life: vec![[0.0, 0.62, 0.68, 0.76]],
        blend: Blend::Alpha,
        lit: true,
        stretch_s: 0.035,
        sprite: Sprite::Soft,
        ..around_camera("Drops", [28.0, 14.0, 28.0], 3.0)
    };
    let splashes = Emitter {
        name: "Splashes".to_owned(),
        born_from: "Drops".to_owned(),
        on_hit: true,
        burst: 3,
        spread_deg: 65.0,
        lifetime_s: [0.12, 0.28],
        speed: [0.5, 1.5],
        size_m: [0.008, 0.016],
        gravity: 9.8,
        opacity_over_life: vec![[0.0, 0.55], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.7, 0.75, 0.82]],
        blend: Blend::Alpha,
        lit: true,
        distance_m: 60.0,
        ..Emitter::default()
    };
    Effect {
        emitters: vec![drops, splashes],
        warmup_s: 2.0,
        light: None,
        exposed: RATE_EXPOSED,
    }
}

fn snow() -> Effect {
    let flakes = Emitter {
        max_particles: 10_000,
        rate: 1_100.0,
        lifetime_s: [6.0, 9.0],
        speed: [-1.1, -0.7],
        size_m: [0.022, 0.045],
        gravity: 1.0,
        drag: 1.0,
        turbulence: Turbulence {
            strength: 0.7,
            scale_m: 2.5,
        },
        wind: 1.0,
        collision: Collision::Die,
        on_objects: true,
        opacity_over_life: vec![[0.0, 0.0], [0.1, 0.85], [0.85, 0.85], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.9, 0.92, 0.96]],
        blend: Blend::Alpha,
        lit: true,
        sprite: Sprite::Soft,
        ..around_camera("Flakes", [30.0, 14.0, 30.0], 3.0)
    };
    Effect {
        emitters: vec![flakes],
        warmup_s: 8.0,
        light: None,
        exposed: RATE_EXPOSED,
    }
}

fn fireflies() -> Effect {
    let flies = Emitter {
        max_particles: 300,
        rate: 30.0,
        lifetime_s: [5.0, 9.0],
        speed: [0.05, 0.25],
        size_m: [0.025, 0.04],
        drag: 1.0,
        turbulence: Turbulence {
            strength: 1.2,
            scale_m: 1.2,
        },
        wind: 0.1,
        collision: Collision::Slide,
        // They blink.
        opacity_over_life: vec![
            [0.0, 0.0],
            [0.15, 1.0],
            [0.3, 0.05],
            [0.5, 1.0],
            [0.65, 0.05],
            [0.85, 1.0],
            [1.0, 0.0],
        ],
        color_over_life: vec![[0.0, 0.7, 1.0, 0.25]],
        intensity: 5.0,
        sprite: Sprite::Soft,
        distance_m: 60.0,
        spread_deg: 180.0,
        ..around_camera("Flies", [24.0, 3.0, 24.0], -0.3)
    };
    Effect {
        emitters: vec![flies],
        warmup_s: 6.0,
        light: None,
        exposed: RATE_EXPOSED,
    }
}

fn fireworks() -> Effect {
    let rockets = Emitter {
        name: "Rockets".to_owned(),
        max_particles: 8,
        rate: 0.8,
        spread_deg: 14.0,
        lifetime_s: [1.5, 1.9],
        speed: [25.0, 30.0],
        size_m: [0.14, 0.18],
        gravity: 9.8,
        drag: 0.15,
        color_over_life: vec![[0.0, 1.0, 0.75, 0.4]],
        opacity_over_life: vec![[0.0, 1.0], [1.0, 1.0]],
        intensity: 10.0,
        stretch_s: 0.04,
        sprite: Sprite::Disc,
        distance_m: 900.0,
        ..Emitter::default()
    };
    let stars = Emitter {
        name: "Stars".to_owned(),
        born_from: "Rockets".to_owned(),
        burst: 160,
        spread_deg: 180.0,
        lifetime_s: [1.3, 2.4],
        speed: [6.0, 12.0],
        size_m: [0.09, 0.16],
        gravity: 2.5,
        drag: 1.2,
        wind: 0.4,
        opacity_over_life: vec![[0.0, 1.0], [0.6, 0.9], [1.0, 0.0]],
        color_over_life: vec![
            [0.0, 1.0, 0.95, 0.85],
            [0.15, 1.0, 0.35, 0.25],
            [0.6, 0.35, 0.4, 1.0],
            [1.0, 0.15, 0.1, 0.4],
        ],
        intensity: 14.0,
        stretch_s: 0.03,
        sprite: Sprite::Disc,
        distance_m: 900.0,
        ..Emitter::default()
    };
    Effect {
        emitters: vec![rockets, stars],
        warmup_s: 0.0,
        light: None,
        exposed: ALL_EXPOSED,
    }
}

fn trail() -> Effect {
    let ribbon = Emitter {
        name: "Ribbon".to_owned(),
        max_particles: 600,
        rate: 30.0,
        per_metre: 3.0,
        lifetime_s: [1.5, 1.5],
        speed: [0.0, 0.0],
        size_m: [0.25, 0.25],
        turbulence: Turbulence {
            strength: 0.3,
            scale_m: 1.5,
        },
        wind: 0.3,
        size_over_life: vec![[0.0, 1.0], [1.0, 0.2]],
        opacity_over_life: vec![[0.0, 0.9], [1.0, 0.0]],
        color_over_life: vec![[0.0, 0.4, 0.75, 1.0], [1.0, 0.1, 0.2, 0.8]],
        intensity: 4.0,
        facing: Facing::Ribbon,
        distance_m: 400.0,
        ..Emitter::default()
    };
    Effect {
        emitters: vec![ribbon],
        warmup_s: 0.0,
        light: None,
        exposed: ALL_EXPOSED,
    }
}
