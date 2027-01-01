//! The growth and the mesh of a shrub: stems that rise together from a patch of ground and
//! bend, carrying branches, branches that carry twigs, and on the twigs cards of leaves,
//! flowers and fruits.
//!
//! As a broadleaf, the whole shrub is grown first and meshed after, so that every level of
//! detail is the same shrub. An outline bounds the stems and the branches.

use super::{
    growth::{arrangement, card, course, leaving, stem, tubes, Bunch, Crown, Stem, GOLDEN_ANGLE},
    leaf,
    model::{any_perpendicular, assemble, Detail, Part, TreeMesh},
    params::{
        ShrubParams, BLUEBERRY_LEAF, BLUE_BERRIES, CATKIN_FLOWER, CLUSTER_FLOWER, DOGWOOD_LEAF,
        NEEDLE_FOLIAGE, RED_CONE, RED_HIPS, ROSE_FLOWER, ROSE_LEAF, SUMAC_LEAF, WHITE_BERRIES,
        WILLOW_LEAF,
    },
    texture::Random,
};
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

/// How the card of one kind of foliage is made and how many a twig carries.
struct Foliage {
    /// The length of a card, as a multiple of the length of a leaf: the picture of the
    /// foliage is drawn for it.
    card: f32,
    /// The width of a card, as a multiple of its length.
    width: f32,
    /// The cards of a twig at full density.
    cards: f32,
}

fn foliage(shape: u32) -> Foliage {
    let (card, width, cards) = match shape {
        NEEDLE_FOLIAGE => (12.0, 0.5, 6.0),
        WILLOW_LEAF => (3.6, 1.0, 5.0),
        DOGWOOD_LEAF => (3.4, 1.0, 5.0),
        BLUEBERRY_LEAF => (4.5, 1.0, 5.0),
        ROSE_LEAF => (2.0, 1.0, 5.0),
        SUMAC_LEAF => (1.15, 1.0, 6.0),
        _ => (4.0, 1.0, 5.0),
    };
    Foliage { card, width, cards }
}

/// A card of a flower or of a fruit.
struct Accent {
    bunch: Bunch,
    flower: bool,
}

#[derive(Default)]
struct Shrub {
    stems: Vec<Stem>,
    branches: Vec<Stem>,
    twigs: Vec<Stem>,
    leaves: Vec<Bunch>,
    accents: Vec<Accent>,
}

/// The outline of the shrub, which stands on the ground. It is drawn in by about the
/// size of a card of foliage, which reaches beyond the wood that carries it.
fn outline(p: &ShrubParams) -> Crown {
    let card = p.leaf_size_cm / 100.0 * foliage(p.leaf_shape).card;
    let top = (p.height_m - 0.4 * card).max(0.6 * p.height_m);
    let radius = p.spread * p.height_m * 0.5;
    Crown {
        foot: 0.0,
        widest: p.widest * top,
        top,
        radius: (radius - 0.6 * card).max(0.6 * radius),
        lean: Vec3::ZERO,
        height: p.height_m,
    }
}

/// A point that is not under the ground.
fn grounded(point: Vec3) -> Vec3 {
    Vec3::new(point.x, point.y.max(0.01), point.z)
}

/// The longest that a course from `start` may be for all of it to stay within the
/// outline, `longest` at most.
fn reach(crown: &Crown, start: Vec3, course: &[Vec3], longest: f32) -> f32 {
    let fits = |length: f32| {
        course
            .iter()
            .all(|&point| crown.holds(grounded(start + point * length)))
    };
    if fits(longest) {
        return longest;
    }
    let (mut low, mut high) = (0.0, longest);
    for _ in 0..14 {
        let middle = (low + high) * 0.5;
        if fits(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// A stem along a course, which lies on the ground where it would go under it.
fn grounded_stem(start: Vec3, course: &[Vec3], length: f32, radius: f32, tip: f32) -> Stem {
    let mut line = stem(start, course, length, radius, tip);
    for point in &mut line.points {
        *point = grounded(*point);
    }
    line
}

impl Shrub {
    fn grow(p: &ShrubParams) -> (Self, Crown) {
        let mut random = Random::new(p.seed);
        let crown = outline(p);
        let mut shrub = Self::default();
        let turn = random.next() * TAU;
        let foot = p.foot_radius_m.min(crown.radius * 0.7);

        for index in 0..p.stems {
            // Inner stems stand straighter, outer ones lean out.
            let out = ((index as f32 + 0.5) / p.stems as f32).sqrt();
            let azimuth = turn + index as f32 * GOLDEN_ANGLE + random.signed() * 0.35;
            let flat = Vec3::new(azimuth.cos(), 0.0, azimuth.sin());
            let start = flat * foot * out * (0.5 + 0.5 * random.next()) + Vec3::Y * 0.01;
            let angle = (p.stem_angle_deg * (0.2 + 0.8 * out)
                + random.signed() * (4.0 + 12.0 * p.gnarl))
                .clamp(0.0, 88.0)
                .to_radians();
            let direction = flat * angle.sin() + Vec3::Y * angle.cos();
            // Up toward the light, or bent over by the weight of the stem.
            let rise = (1.0 - p.arch) * 0.6 - p.arch * 2.6;
            let shape = course(&mut random, direction, 8, rise, p.gnarl);
            let longest = (crown.top + crown.radius) * 1.4;
            let length = (reach(&crown, start, &shape, longest) * (0.72 + 0.3 * random.next()))
                .max(p.height_m * 0.15);
            let radius = p.stem_radius_m * (0.7 + 0.6 * random.next());
            let line = grounded_stem(start, &shape, length, radius, (radius * 0.25).max(0.0025));
            shrub.ramify(p, &crown, &mut random, &line, length);
            shrub.stems.push(line);
        }
        (shrub, crown)
    }

    /// The branches of a stem, their twigs, and the twigs at its tip.
    fn ramify(
        &mut self,
        p: &ShrubParams,
        crown: &Crown,
        random: &mut Random,
        parent: &Stem,
        length: f32,
    ) {
        let turn = random.next() * TAU;
        for branch in 0..p.side_branches {
            let (around, place) = arrangement(false, branch, p.side_branches);
            let f = 0.2 + 0.74 * place;
            let (start, along, radius) = parent.at(f);
            let angle = (46.0 + random.signed() * 20.0f32).to_radians();
            let mut direction = leaving(along, angle, turn + around + random.signed() * 0.4);
            direction.y = direction.y * 0.7 + 0.2 - 0.3 * p.leaf_hang;
            let rise = 0.5 - 1.2 * p.arch - 0.8 * p.leaf_hang;
            let shape = course(random, direction, 4, rise, p.gnarl);
            let wanted = length * (0.5 - 0.28 * f) * (0.7 + 0.6 * random.next());
            let fits = reach(crown, start, &shape, wanted).max(p.height_m * 0.06);
            let root = (radius * 0.65).max(0.0025);
            let line = grounded_stem(start, &shape, fits, root, 0.002);
            self.twigs_of(p, crown, random, &line, 0.15, p.twigs);
            self.branches.push(line);
        }
        // A stem with no branch carries its twigs itself, farther down.
        let (from, count) = if p.side_branches == 0 {
            (0.35, p.twigs + 4)
        } else {
            (0.72, 3)
        };
        self.twigs_of(p, crown, random, parent, from, count);
    }

    /// `count` twigs along `parent` from the fraction `from` of its length on, each with
    /// its leaves, flowers and fruits.
    fn twigs_of(
        &mut self,
        p: &ShrubParams,
        crown: &Crown,
        random: &mut Random,
        parent: &Stem,
        from: f32,
        count: u32,
    ) {
        let leaf = p.leaf_size_cm / 100.0;
        let turn = random.next() * TAU;
        for twig in 0..count {
            let (around, place) = arrangement(false, twig, count);
            let f = from + (1.0 - from) * place;
            let (start, along, radius) = parent.at(f);
            let angle = (46.0 + random.signed() * 22.0f32).to_radians();
            let mut direction = leaving(along, angle, turn + around + random.signed() * 0.5);
            direction.y += 0.3 * (1.0 - p.leaf_hang);
            let shape = course(random, direction, 2, -2.0 * p.leaf_hang, p.gnarl);
            let length =
                (0.03 + 0.06 * p.height_m + 0.3 * leaf).min(0.5) * (0.65 + 0.7 * random.next());
            let root = (radius * 0.6).clamp(0.0015, 0.008);
            let line = grounded_stem(start, &shape, length, root, 0.0012);
            self.leaves_of(p, random, &line);
            self.accents_of(p, crown, random, &line);
            self.twigs.push(line);
        }
    }

    fn leaves_of(&mut self, p: &ShrubParams, random: &mut Random, twig: &Stem) {
        let shape = foliage(p.leaf_shape);
        let count = (p.density * shape.cards).round().max(1.0) as u32;
        let card = p.leaf_size_cm / 100.0 * shape.card;
        // Sumac holds its long leaves in a ring at the end of the twig.
        let ring = p.leaf_shape == SUMAC_LEAF;
        let turn = random.next() * TAU;
        for bunch in 0..count {
            let share = bunch as f32 / count as f32;
            // The last one ends the twig.
            let f = if bunch + 1 == count {
                0.94
            } else if ring {
                0.7 + 0.25 * share
            } else {
                0.08 + 0.84 * share
            };
            let (base, along, _) = twig.at(f);
            let spread = Vec3::new(random.signed(), random.signed() * 0.5, random.signed());
            let (axis, face) = if ring {
                let angle = turn + bunch as f32 * GOLDEN_ANGLE;
                let out = Vec3::new(angle.cos(), 0.0, angle.sin());
                let lift = 0.45 - 1.4 * p.leaf_hang + 0.25 * random.signed();
                (out + along * 0.25 + Vec3::Y * lift, Vec3::Y + spread * 0.35)
            } else {
                let flat = along * 0.6 + spread;
                let flat = if p.leaf_shape == NEEDLE_FOLIAGE {
                    flat + along * 0.4 + Vec3::Y * 0.5
                } else {
                    flat
                };
                let hanging = Vec3::NEG_Y + spread * 0.35 + along * 0.25;
                let axis = flat
                    .normalize_or(along)
                    .lerp(hanging.normalize_or(Vec3::NEG_Y), p.leaf_hang);
                let tilt = 0.7 * (1.0 - p.leaf_hang);
                let face = Vec3::new(
                    random.signed(),
                    tilt + 0.5 * random.signed(),
                    random.signed(),
                );
                (axis, face)
            };
            let axis = axis.normalize_or(Vec3::Y);
            let across = axis
                .cross(face)
                .try_normalize()
                .unwrap_or_else(|| any_perpendicular(axis));
            let length = card * (0.8 + 0.4 * random.next());
            // A card that hangs near the ground stops at it.
            let length = if axis.y < 0.0 {
                length.min((base.y / -axis.y).max(card * 0.3))
            } else {
                length
            };
            self.leaves.push(Bunch {
                base,
                axis,
                across,
                length,
                width: shape.width,
            });
        }
    }

    /// The flower or the fruit of a twig that ends toward the outside of the shrub.
    fn accents_of(&mut self, p: &ShrubParams, crown: &Crown, random: &mut Random, twig: &Stem) {
        let (tip, along, _) = twig.at(1.0);
        // Both are drawn whatever the shrub bears, so that asking for more flowers
        // does not move the rest.
        let rolls = [random.next(), random.next()];
        let size = 0.85 + 0.3 * random.next();
        let turn = random.signed() * 0.6;
        let outward = crown.outward(tip);
        if crown.depth(tip) < 0.55 {
            return;
        }
        let flower = rolls[0] < p.flowers;
        if !flower && rolls[1] >= p.fruits {
            return;
        }
        // Toward the outside, up, and a little aside.
        let side = outward.cross(Vec3::Y).normalize_or(Vec3::X);
        let facing = (outward + Vec3::Y * 0.8 + side * turn).normalize_or(Vec3::Y);
        // The direction up a card that faces `facing`.
        let upright = (Vec3::Y - facing * facing.y).normalize_or(side);
        let across = upright.cross(facing).normalize_or(side);
        let level = Vec3::new(outward.x, 0.0, outward.z).normalize_or(Vec3::X);
        // Where the middle of the card is, the way it goes, across it, its length, and
        // whether a second card crosses it.
        let (middle, axis, across, length, crossed) = match (flower, p.flower_shape, p.fruit_shape)
        {
            (true, CLUSTER_FLOWER, _) => {
                let across = level.cross(Vec3::Y).normalize_or(Vec3::X);
                (tip + Vec3::Y * 0.015, level, across, 0.14, true)
            }
            (true, ROSE_FLOWER, _) => (tip + facing * 0.02, upright, across, 0.085, false),
            (true, CATKIN_FLOWER, _) => {
                let axis = (along * 0.4 + Vec3::Y).normalize_or(Vec3::Y);
                (tip, axis, any_perpendicular(axis), 0.12, true)
            }
            (false, _, RED_CONE) => (
                tip + Vec3::Y * 0.11,
                Vec3::Y,
                any_perpendicular(Vec3::Y),
                0.26,
                true,
            ),
            (false, _, BLUE_BERRIES) => (tip + facing * 0.01, upright, across, 0.045, false),
            (false, _, WHITE_BERRIES) => (tip + facing * 0.015, upright, across, 0.075, false),
            (false, _, RED_HIPS) => (tip + facing * 0.01, upright, across, 0.065, false),
            _ => return,
        };
        let length = length * size;
        let mut push = |across: Vec3| {
            self.accents.push(Accent {
                bunch: Bunch {
                    base: middle - axis * length * 0.5,
                    axis,
                    across,
                    length,
                    width: 1.0,
                },
                flower,
            });
        };
        push(across);
        if crossed {
            push(axis.cross(across).normalize_or(across));
        }
    }
}

/// What a level of detail keeps.
struct Level {
    stem_sides: usize,
    /// Zero for stems that are left out.
    branch_sides: usize,
    twig_sides: usize,
    stem_stride: usize,
    branch_stride: usize,
    /// One card of leaves in so many is kept, and grown by `leaf_growth` to stand for
    /// the others.
    leaf_stride: usize,
    leaf_growth: f32,
    /// The same for flowers and fruits, which are counted by pairs of cards.
    accent_stride: usize,
    accent_growth: f32,
}

fn level(detail: Detail) -> Level {
    match detail {
        Detail::Full => Level {
            stem_sides: 5,
            branch_sides: 3,
            twig_sides: 3,
            stem_stride: 1,
            branch_stride: 1,
            leaf_stride: 1,
            leaf_growth: 1.0,
            accent_stride: 1,
            accent_growth: 1.0,
        },
        Detail::Reduced => Level {
            stem_sides: 3,
            branch_sides: 3,
            twig_sides: 0,
            stem_stride: 2,
            branch_stride: 4,
            leaf_stride: 2,
            leaf_growth: 1.3,
            accent_stride: 2,
            accent_growth: 1.3,
        },
        Detail::Low => Level {
            stem_sides: 3,
            branch_sides: 0,
            twig_sides: 0,
            stem_stride: 4,
            branch_stride: 4,
            leaf_stride: 5,
            leaf_growth: 1.8,
            accent_stride: 3,
            accent_growth: 1.5,
        },
    }
}

/// Grows the shrub that `params` describe and meshes it at `detail`.
pub fn generate(params: &ShrubParams, detail: Detail) -> TreeMesh {
    let p = params.clamped();
    let (shrub, crown) = Shrub::grow(&p);
    let level = level(detail);
    let mut bark = Part::default();
    let mut foliage = Part::default();

    tubes(
        &mut bark,
        &shrub.stems,
        level.stem_sides,
        level.stem_stride,
        &crown,
    );
    let branch_start = bark.indices.len();
    tubes(
        &mut bark,
        &shrub.branches,
        level.branch_sides,
        level.branch_stride,
        &crown,
    );
    // A twig is short: its two ends draw it.
    tubes(&mut bark, &shrub.twigs, level.twig_sides, 2, &crown);

    let leaves = leaf::shrub_leaves(p.leaf_shape);
    for bunch in shrub.leaves.iter().step_by(level.leaf_stride) {
        card(&mut foliage, bunch, level.leaf_growth, &crown, leaves);
    }
    for (index, accent) in shrub.accents.iter().enumerate() {
        // Keeps both cards of a crossed pair.
        if !(index / 2).is_multiple_of(level.accent_stride) {
            continue;
        }
        let cell: [Vec2; 2] = if accent.flower {
            leaf::FLOWER_CELL
        } else {
            leaf::FRUIT_CELL
        };
        card(
            &mut foliage,
            &accent.bunch,
            level.accent_growth,
            &crown,
            cell,
        );
    }

    let trunk_lines = shrub.stems.len();
    let skeleton = [&shrub.stems, &shrub.branches, &shrub.twigs]
        .into_iter()
        .flatten()
        .map(|stem| stem.points.clone())
        .collect();
    assemble(bark, foliage, branch_start, skeleton, trunk_lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trees::params::{TreeParams, FIRST_SHRUB_PRESET, PRESETS};

    /// Every level is the same shrub, lighter than the one before it, and the presets
    /// stay within the size that they say and above the ground.
    #[test]
    fn the_presets_grow_at_every_level() {
        for &(name, params) in &PRESETS[FIRST_SHRUB_PRESET..] {
            let TreeParams::Shrub(params) = params else {
                panic!("{name} is not a shrub");
            };
            let [full, reduced, low] =
                [Detail::Full, Detail::Reduced, Detail::Low].map(|d| generate(&params, d));
            assert!(full.triangle_count() < 20_000, "{name}");
            assert!(
                reduced.triangle_count() * 2 < full.triangle_count(),
                "{name}"
            );
            assert!(
                low.triangle_count() * 2 < reduced.triangle_count(),
                "{name}"
            );
            assert_eq!(full.skeleton, low.skeleton);
            let height = params.height_m;
            assert!(
                (full.max.y - height).abs() < 0.3 * height,
                "{name} {}",
                full.max.y
            );
            let width = params.spread * height;
            assert!(
                (full.crown_diameter() - width).abs() < 0.35 * width,
                "{name} {}",
                full.crown_diameter()
            );
            // Nothing but the edge of a card goes under the ground.
            assert!(full.min.y > -0.15 * height, "{name} {}", full.min.y);
            assert!(full.vertices.iter().all(|v| v.position.is_finite()));
        }
    }
}
