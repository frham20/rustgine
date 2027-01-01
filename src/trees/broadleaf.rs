//! The growth and the mesh of a broadleaf tree: trunks that carry on or fork into limbs,
//! limbs that carry branches, branches that carry twigs, and bunches of leaves on the
//! twigs, each a textured card.
//!
//! The whole tree is grown first and meshed after, so that every level of detail is the
//! same tree. The crown has an outline that the limbs and branches grow up to.

use super::{
    growth::{arrangement, card, course, leaving, reach, stem, tubes, Bunch, Crown, Stem},
    model::{any_perpendicular, assemble, Detail, Part, TreeMesh},
    params::BroadleafParams,
    texture::Random,
};
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

/// The length of the card of a bunch of leaves, as a multiple of the length of a leaf:
/// the picture of the bunch is drawn for it.
const BUNCH_LENGTH: f32 = 5.0;

#[derive(Default)]
struct Tree {
    trunks: Vec<Stem>,
    limbs: Vec<Stem>,
    branches: Vec<Stem>,
    twigs: Vec<Stem>,
    bunches: Vec<Bunch>,
}

/// The outline of the crown of a broadleaf.
fn crown_of(p: &BroadleafParams, lean: Vec3) -> Crown {
    let foot = p.crown_start * p.height_m;
    let top = p.height_m * 0.97;
    Crown {
        foot,
        widest: foot + p.crown_widest * (top - foot),
        top,
        radius: p.crown_width * p.height_m * 0.5,
        lean,
        height: p.height_m,
    }
}

impl Tree {
    fn grow(p: &BroadleafParams) -> (Self, Crown) {
        let mut random = Random::new(p.seed);
        let h = p.height_m;
        let lean_angle = random.next() * TAU;
        let lean = Vec3::new(lean_angle.cos(), 0.0, lean_angle.sin()) * p.lean * h;
        let crown = crown_of(p, lean);
        let mut tree = Self::default();

        let stems = p.stems;
        let share = (stems as f32).powf(-0.4);
        let base_radius = p.base_radius_m * share;
        let top = crown.foot + p.leader.max(0.05) * (crown.top - crown.foot);
        // How much the trunk thins near its end: to a point when it leads to the top of
        // the tree, less when limbs take over from it.
        let fining = 0.4 + 0.5 * p.leader.powi(3);
        let flare_reach = base_radius * 8.0 + 0.5;
        let radius = |y: f32| {
            let flare = (1.0 - y / flare_reach).max(0.0);
            let end = ((y / top - 0.6) / 0.4).clamp(0.0, 1.0);
            (base_radius
                * (1.0 - p.taper * y / h)
                * (1.0 - fining * end * end)
                * (1.0 + p.flare * 2.5 * flare * flare))
                .max(0.015)
        };

        for trunk in 0..stems {
            let around = trunk as f32 * TAU / stems as f32 + lean_angle;
            // The trunks of a clump part as they rise.
            let apart = if stems > 1 {
                Vec3::new(around.cos(), 0.0, around.sin())
            } else {
                Vec3::ZERO
            };
            let phase = [random.next() * TAU, random.next() * TAU];
            let spine = |y: f32| {
                let t = y / h;
                let wind = p.sinuosity * 0.035 * h * t.min(0.6);
                crown.axis(y)
                    + apart * (base_radius * 0.7 + h * 0.14 * t.powf(0.8))
                    + Vec3::new(
                        wind * (t * 9.0 + phase[0]).sin(),
                        0.0,
                        wind * (t * 7.0 + phase[1]).sin(),
                    )
            };
            let rings = ((top / 0.7) as usize).clamp(8, 48);
            let mut line = Stem {
                points: (0..=rings)
                    .map(|i| spine(top * i as f32 / rings as f32))
                    .collect(),
                radii: (0..=rings)
                    .map(|i| radius(top * i as f32 / rings as f32))
                    .collect(),
            };
            // Closes the end.
            line.points.push(spine(top + radius(top) * 2.0));
            line.radii.push(0.004);

            // The limbs of this trunk.
            let limbs = p.limbs / stems + u32::from(trunk < p.limbs % stems);
            let turn = random.next() * TAU;
            for limb in 0..limbs {
                let (around, place) = arrangement(p.opposite == 1, limb, limbs);
                let u = (place + random.signed() * 0.35 / limbs as f32).clamp(0.0, 1.0);
                let y = crown.foot + (top - crown.foot) * u.powf(0.9) * 0.96;
                let azimuth = turn + around + random.signed() * 0.5;
                let out = Vec3::new(azimuth.cos(), 0.0, azimuth.sin()) + apart * 0.5;
                // Limbs high in the crown rise more steeply.
                let angle = (p.limb_angle_deg * (1.0 - 0.75 * u.powf(1.6))
                    + random.signed() * (5.0 + 8.0 * p.gnarl))
                    .to_radians();
                let direction =
                    out.normalize_or(Vec3::X) * angle.sin() + Vec3::Y * angle.cos().max(0.0);
                let shape = course(&mut random, direction, 9, p.upward * 1.3, p.gnarl);
                let start = spine(y);
                let longest = (crown.radius * 1.6).max(crown.top - y) * 1.2;
                let length = (reach(&crown, start, &shape, longest)
                    * (0.82 + 0.22 * random.next()))
                .max(0.5);
                let thickness = 0.012 + 0.012 * (1.0 - p.leader);
                let root = (0.008 + length * thickness * share).min(radius(y) * 0.75);
                tree.limbs
                    .push(stem(start, &shape, length, root.max(0.012), 0.008));
                tree.ramify(p, &crown, &mut random, tree.limbs.len() - 1, length);
            }
            // Twigs at the tip of the trunk.
            tree.twigs_of(p, &mut random, &line, 0.86, p.twigs + 2);
            tree.trunks.push(line);
        }
        (tree, crown)
    }

    /// The branches of the limb `limb`, their twigs, and the twigs at its tip.
    fn ramify(
        &mut self,
        p: &BroadleafParams,
        crown: &Crown,
        random: &mut Random,
        limb: usize,
        length: f32,
    ) {
        let turn = random.next() * TAU;
        for branch in 0..p.side_branches {
            let (around, place) = arrangement(p.opposite == 1, branch, p.side_branches);
            let f = 0.16 + 0.82 * place;
            let (start, along, radius) = self.limbs[limb].at(f);
            let angle = (55.0 + random.signed() * 18.0f32).to_radians();
            let mut direction = leaving(along, angle, turn + around + random.signed() * 0.4);
            // Branches spread toward the light rather than straight up or down.
            direction.y = direction.y * 0.6 + 0.12;
            let rise = p.upward * 0.6 - p.droop * 0.5;
            let shape = course(random, direction, 4, rise, p.gnarl);
            let wanted = (length * (0.46 - 0.26 * f) + 0.35) * (0.7 + 0.6 * random.next());
            let fits = reach(crown, start, &shape, wanted).max(0.25);
            self.branches
                .push(stem(start, &shape, fits, radius * 0.6, 0.006));
            let last = self.branches.len() - 1;
            let line = Stem {
                points: self.branches[last].points.clone(),
                radii: self.branches[last].radii.clone(),
            };
            self.twigs_of(p, random, &line, 0.2, p.twigs);
        }
        let line = Stem {
            points: self.limbs[limb].points.clone(),
            radii: self.limbs[limb].radii.clone(),
        };
        self.twigs_of(p, random, &line, 0.8, 3);
    }

    /// `count` twigs along `parent` from the fraction `from` of its length on, each with
    /// its bunches of leaves.
    fn twigs_of(
        &mut self,
        p: &BroadleafParams,
        random: &mut Random,
        parent: &Stem,
        from: f32,
        count: u32,
    ) {
        let leaf = p.leaf_size_cm / 100.0;
        let turn = random.next() * TAU;
        for twig in 0..count {
            let (around, place) = arrangement(p.opposite == 1, twig, count);
            let f = from + (1.0 - from) * place;
            let (start, along, radius) = parent.at(f);
            let angle = (48.0 + random.signed() * 20.0f32).to_radians();
            let direction = leaving(along, angle, turn + around + random.signed() * 0.5);
            let shape = course(random, direction, 3, -p.droop * 3.2, p.gnarl);
            let length = (0.2 + leaf * 3.0 + p.droop * 0.55) * (0.65 + 0.7 * random.next());
            let root = (radius * 0.5).clamp(0.004, 0.012);
            let line = stem(start, &shape, length, root, 0.003);
            self.bunches_of(p, random, &line);
            self.twigs.push(line);
        }
    }

    fn bunches_of(&mut self, p: &BroadleafParams, random: &mut Random, twig: &Stem) {
        let count = (p.density * 6.0).round().max(1.0) as u32;
        let card = p.leaf_size_cm / 100.0 * BUNCH_LENGTH;
        for bunch in 0..count {
            // The last one ends the twig.
            let f = if bunch + 1 == count {
                0.92
            } else {
                0.12 + 0.8 * bunch as f32 / count as f32
            };
            let (base, along, _) = twig.at(f);
            let spread = Vec3::new(random.signed(), random.signed() * 0.4, random.signed());
            let flat = (along * 0.6 + spread).normalize_or(along);
            let hanging = (Vec3::NEG_Y + spread * 0.35 + along * 0.25).normalize_or(Vec3::NEG_Y);
            let axis = flat.lerp(hanging, p.leaf_hang).normalize_or(hanging);
            // Spread leaves face the sky, hanging ones any way round.
            let tilt = 0.6 * (1.0 - p.leaf_hang);
            let face = Vec3::new(
                random.signed(),
                tilt + 0.5 * random.signed(),
                random.signed(),
            );
            let across = axis
                .cross(face)
                .try_normalize()
                .unwrap_or_else(|| any_perpendicular(axis));
            self.bunches.push(Bunch {
                base,
                axis,
                across,
                length: card * (0.8 + 0.4 * random.next()),
                width: 1.0,
            });
        }
    }
}

/// What a level of detail keeps.
struct Level {
    trunk_sides: usize,
    limb_sides: usize,
    /// Zero for stems that are left out.
    branch_sides: usize,
    twig_sides: usize,
    trunk_stride: usize,
    limb_stride: usize,
    branch_stride: usize,
    /// One bunch in so many is kept, and grown by `bunch_growth` to stand for the
    /// others.
    bunch_stride: usize,
    bunch_growth: f32,
}

fn level(detail: Detail) -> Level {
    match detail {
        Detail::Full => Level {
            trunk_sides: 12,
            limb_sides: 6,
            branch_sides: 4,
            twig_sides: 3,
            trunk_stride: 1,
            limb_stride: 1,
            branch_stride: 1,
            bunch_stride: 1,
            bunch_growth: 1.0,
        },
        Detail::Reduced => Level {
            trunk_sides: 8,
            limb_sides: 4,
            branch_sides: 3,
            twig_sides: 0,
            trunk_stride: 2,
            limb_stride: 3,
            branch_stride: 4,
            bunch_stride: 2,
            bunch_growth: 1.35,
        },
        Detail::Low => Level {
            trunk_sides: 6,
            limb_sides: 3,
            branch_sides: 0,
            twig_sides: 0,
            trunk_stride: 4,
            limb_stride: 3,
            branch_stride: 4,
            bunch_stride: 5,
            bunch_growth: 2.0,
        },
    }
}

/// Grows the tree that `params` describe and meshes it at `detail`.
pub fn generate(params: &BroadleafParams, detail: Detail) -> TreeMesh {
    let p = params.clamped();
    let (tree, crown) = Tree::grow(&p);
    let level = level(detail);
    let mut bark = Part::default();
    let mut leaves = Part::default();

    tubes(
        &mut bark,
        &tree.trunks,
        level.trunk_sides,
        level.trunk_stride,
        &crown,
    );
    let branch_start = bark.indices.len();
    tubes(
        &mut bark,
        &tree.limbs,
        level.limb_sides,
        level.limb_stride,
        &crown,
    );
    tubes(
        &mut bark,
        &tree.branches,
        level.branch_sides,
        level.branch_stride,
        &crown,
    );
    tubes(&mut bark, &tree.twigs, level.twig_sides, 1, &crown);

    for bunch in tree.bunches.iter().step_by(level.bunch_stride) {
        let whole = [Vec2::ZERO, Vec2::ONE];
        card(&mut leaves, bunch, level.bunch_growth, &crown, whole);
    }

    let trunk_lines = tree.trunks.len();
    let skeleton = [&tree.trunks, &tree.limbs, &tree.branches, &tree.twigs]
        .into_iter()
        .flatten()
        .map(|stem| stem.points.clone())
        .collect();
    assemble(bark, leaves, branch_start, skeleton, trunk_lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every level is the same tree, lighter than the one before it, and the presets
    /// stay about the size that they say.
    #[test]
    fn the_presets_grow_at_every_level() {
        for params in [BroadleafParams::BIRCH, BroadleafParams::MAPLE] {
            let [full, reduced, low] =
                [Detail::Full, Detail::Reduced, Detail::Low].map(|d| generate(&params, d));
            assert!(full.triangle_count() > reduced.triangle_count());
            assert!(reduced.triangle_count() > low.triangle_count());
            assert_eq!(full.skeleton, low.skeleton);
            assert!((full.max.y - params.height_m).abs() < 0.2 * params.height_m);
            let width = params.crown_width * params.height_m;
            assert!((full.crown_diameter() - width).abs() < 0.35 * width);
            assert!(full.vertices.iter().all(|v| v.position.is_finite()));
            // A card shows its front to the side that it is lit from.
            for corners in full.indices[full.foliage_start..].as_chunks::<3>().0 {
                let [a, b, c] = [0, 1, 2].map(|i| full.vertices[corners[i] as usize]);
                let front = (b.position - a.position).cross(c.position - a.position);
                assert!(front.dot(a.normal) > 0.0);
            }
        }
    }
}
