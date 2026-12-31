//! What rivers do to the relief: they cut valleys, carry the rock down, and go through the
//! rims of shallow basins.

use super::{
    super::hydrology::{drainage, edges, Drainage, NEIGHBOURS},
    Field, Random, Rock,
};
use rayon::prelude::*;
use std::f32::consts::SQRT_2;

pub(in crate::terrain) const LAKE_AREA_M2: f32 = 20_000.0;
/// The deepest gorge that rivers cut through the rim of a basin.
pub(super) const MAX_BREACH_M: f32 = 30.0;
/// The slope of the banks along those cuts, where the rock is not a cliff.
const BANK_SLOPE: f32 = 0.3;

/// What the rivers do in one step.
pub(super) struct River {
    pub erodibility: f32,
    pub deposition: f32,
    /// The deepest gorge that they have had the time to cut.
    pub breach: f32,
    pub water: f32,
}

/// A sample as the rivers cut it.
#[derive(Clone, Copy)]
struct Bed {
    receiver: u32,
    /// How fast it goes down to the height below it. 0 where no river cuts.
    factor: f32,
    height: f32,
}

/// A sample as the rivers carry rock over it.
#[derive(Clone, Copy)]
struct Stream {
    receiver: u32,
    area: f32,
    eroded: f32,
    /// What comes from upstream.
    load: f32,
}

impl Stream {
    fn dropped(&self, river: &River) -> f32 {
        (self.load * river.deposition / self.area).min(self.load)
    }
}

/// One implicit step of the stream power law with deposition: each sample moves
/// towards the one that it drains into, faster where more water passes, and the
/// removed rock travels downstream until the river drops it.
pub(super) fn carve(field: &mut Field, rock: &Rock, river: &River) {
    let n = field.n;
    let mut flow = drainage(&field.z, n as u32);
    // Noise leaves closed basins everywhere, and talus can dam a gorge again.
    breach(field, &mut flow, rock, river);
    let area = flow.accumulate();
    let before = field.z.clone();
    let z = &mut field.z;

    // Downstream first, so that each sample sees the new height below it. The passes jump all
    // over the map, so what they need of a sample is kept together.
    let mut beds: Vec<Bed> = (z.par_iter().zip(&flow.receiver).enumerate())
        .map(|(c, (&height, &receiver))| {
            let r = receiver as usize;
            let factor = if r == c || flow.filled[c] > height {
                0.0
            } else {
                let diagonal = r.abs_diff(c) != 1 && r.abs_diff(c) != n;
                let distance = if diagonal { SQRT_2 } else { 1.0 };
                river.erodibility * rock.erodibility[c] * area[c].sqrt() / distance
            };
            Bed {
                receiver,
                factor,
                height,
            }
        })
        .collect();
    for &c in &flow.order {
        let bed = beds[c as usize];
        let below = beds[bed.receiver as usize].height;
        if bed.factor == 0.0 || bed.height <= below {
            continue;
        }
        let lowered = (bed.height + bed.factor * below) / (1.0 + bed.factor);
        // Rivers stop cutting under the water of a lake.
        beds[c as usize].height = lowered.max(bed.height.min(river.water - 3.0));
    }

    // Upstream first, to carry the sediment down. A river drops part of its
    // load on the way; a hollow keeps all that reaches it.
    let hollows = Hollows::find(&flow, &before, n);
    let mut trapped = vec![0.0f32; hollows.count()];
    let mut streams: Vec<Stream> = (beds.par_iter().enumerate())
        .map(|(c, bed)| Stream {
            receiver: bed.receiver,
            area: area[c],
            eroded: before[c] - bed.height,
            load: 0.0,
        })
        .collect();
    for &c in flow.order.iter().rev() {
        let stream = streams[c as usize];
        if let Some(hollow) = hollows.of(c as usize) {
            trapped[hollow] += stream.load;
            continue;
        }
        let dropped = stream.dropped(river);
        if stream.receiver != c {
            streams[stream.receiver as usize].load += stream.load + stream.eroded - dropped;
        }
    }
    (z.par_iter_mut().zip(&mut field.sediment))
        .zip(beds.par_iter().zip(&streams))
        .enumerate()
        .for_each(|(c, ((z, sediment), (bed, stream)))| {
            *z = bed.height;
            if hollows.of(c).is_none() {
                let dropped = stream.dropped(river);
                *z += dropped;
                Field::settle(sediment, dropped - stream.eroded);
            }
        });
    // What a hollow traps settles flat in its deepest part.
    let mut beds = Vec::new();
    for (hollow, volume) in trapped.into_iter().enumerate() {
        let members = hollows.members(hollow);
        beds.clear();
        beds.extend(members.iter().map(|&i| z[i]));
        beds.sort_unstable_by(f32::total_cmp);
        let level = fill_level(&beds, volume).min(flow.filled[members[0]]);
        for &i in members {
            let raise = (level - z[i]).max(0.0);
            z[i] += raise;
            field.sediment[i] += raise;
        }
    }

    // The edges are the outlets. They follow the ground inside them down, so
    // that the map does not end in a rim.
    for (edge, inner) in edges(n) {
        z[edge] = z[edge].min(z[inner]);
    }
}

/// Connected areas that water has to fill before it can leave.
pub(in crate::terrain) struct Hollows {
    label: Vec<u32>,
    cells: Vec<usize>,
    /// Where each hollow starts in `cells`, and the end of the last one.
    starts: Vec<usize>,
}

impl Hollows {
    const NONE: u32 = u32::MAX;

    pub(in crate::terrain) fn find(flow: &Drainage, z: &[f32], n: usize) -> Self {
        // Films of less than a centimetre do not count as water.
        let under = |i: usize| flow.filled[i] > z[i] + 0.01;
        let mut label = vec![Self::NONE; z.len()];
        let mut cells = Vec::new();
        let mut starts = vec![0];
        for first in 0..z.len() {
            if label[first] != Self::NONE || !under(first) {
                continue;
            }
            let hollow = starts.len() as u32 - 1;
            let mut visited = cells.len();
            label[first] = hollow;
            cells.push(first);
            while visited < cells.len() {
                let i = cells[visited];
                visited += 1;
                // A hollow never touches the edge, so every neighbour exists.
                for (dx, dz) in NEIGHBOURS {
                    let j = (i as isize + dz * n as isize + dx) as usize;
                    if label[j] == Self::NONE && under(j) {
                        label[j] = hollow;
                        cells.push(j);
                    }
                }
            }
            starts.push(cells.len());
        }
        Self {
            label,
            cells,
            starts,
        }
    }

    pub(in crate::terrain) fn count(&self) -> usize {
        self.starts.len() - 1
    }

    pub(in crate::terrain) fn of(&self, i: usize) -> Option<usize> {
        (self.label[i] != Self::NONE).then_some(self.label[i] as usize)
    }

    pub(in crate::terrain) fn members(&self, hollow: usize) -> &[usize] {
        &self.cells[self.starts[hollow]..self.starts[hollow + 1]]
    }
}

/// The level up to which `volume` fills the sorted `beds`.
fn fill_level(beds: &[f32], volume: f32) -> f32 {
    let mut below = 0.0f64;
    for (count, &bed) in beds.iter().enumerate() {
        below += f64::from(bed);
        let level = (below + f64::from(volume)) / (count + 1) as f64;
        if beds
            .get(count + 1)
            .is_none_or(|&next| level <= f64::from(next))
        {
            return level as f32;
        }
    }
    f32::MIN
}

/// Cuts a falling channel from the bottom of each pit to lower ground, with
/// gentle banks except through cliffs. A basin that needs a deeper cut than the
/// river allows stays. `flow` stays valid, since channels follow its paths.
fn breach(field: &mut Field, flow: &mut Drainage, rock: &Rock, river: &River) {
    const FALL: f32 = 0.001;
    let (n, cell) = (field.n, field.cell);
    let z = &field.z;
    // A pit is inside the map and has no lower neighbour.
    let is_pit = |z: &[f32], i: usize| {
        NEIGHBOURS
            .iter()
            .all(|&(dx, dz)| z[(i as isize + dz * n as isize + dx) as usize] >= z[i])
    };
    // Basins near the outlets come first, so that the others drain into their
    // channels.
    let pits: Vec<usize> = flow
        .order
        .par_iter()
        .map(|&i| i as usize)
        .filter(|&i| flow.receiver[i] as usize != i && is_pit(z, i))
        .collect();
    let z = &mut field.z;
    let mut path = Vec::new();
    let mut channel = Vec::new();
    for pit in pits {
        if !is_pit(z, pit) {
            continue;
        }
        // Under the water level there is nothing to drain.
        let mut level = z[pit].max(river.water - 2.0);
        let mut c = pit;
        path.clear();
        while flow.receiver[c] as usize != c {
            c = flow.receiver[c] as usize;
            level -= FALL * cell;
            if z[c] <= level {
                break;
            }
            if z[c] - level > river.breach {
                path.clear();
                break;
            }
            path.push((c, level));
        }
        for &(c, level) in &path {
            let cut = z[c] - level;
            if cut > 0.0 {
                Field::settle(&mut field.sediment[c], -cut);
                z[c] = level;
                channel.push((c, cut));
            }
        }
    }
    if channel.is_empty() {
        return;
    }
    // Lay the banks back, without lowering any ground by more than the channel
    // beside it was cut.
    let before = z.clone();
    let mut next = 0;
    while next < channel.len() {
        let (c, cut) = channel[next];
        next += 1;
        let (x, row) = ((c % n) as isize, (c / n) as isize);
        for (k, (dx, dz)) in NEIGHBOURS.into_iter().enumerate() {
            let (nx, nz) = (x + dx, row + dz);
            if nx < 0 || nz < 0 || nx >= n as isize || nz >= n as isize {
                continue;
            }
            let i = nz as usize * n + nx as usize;
            let distance = if k < 4 { cell } else { cell * SQRT_2 };
            // Narrow slots would only show the grid. Cliffs keep theirs.
            let slope = if rock.softness[i] < 0.5 {
                rock.talus[i]
            } else {
                rock.talus[i].min(BANK_SLOPE)
            };
            let wall = (z[c] + slope * distance).max(before[i] - cut);
            // The margin ends the spreading over ground that is only just steep.
            if z[i] > wall + 0.05 {
                Field::settle(&mut field.sediment[i], wall - z[i]);
                z[i] = wall;
                channel.push((i, cut));
            }
        }
    }
    for &c in &flow.order {
        let c = c as usize;
        let r = flow.receiver[c] as usize;
        flow.filled[c] = if r == c {
            z[c]
        } else {
            z[c].max(flow.filled[r])
        };
    }
}

/// Fills the hollows that are too small to be lakes, with a slight fall towards
/// their outlet, so that water never stops outside a lake.
pub(super) fn fill_pits(field: &mut Field, rock: &Rock, river: &River, lake_depth: f32) {
    const FALL: f32 = 0.001;
    let n = field.n;
    let mut flow = drainage(&field.z, n as u32);
    breach(field, &mut flow, rock, river);
    let hollows = Hollows::find(&flow, &field.z, n);
    let mut lake = vec![false; field.z.len()];
    for hollow in 0..hollows.count() {
        let members = hollows.members(hollow);
        let depth = members
            .iter()
            .fold(0.0f32, |depth, &i| depth.max(flow.filled[i] - field.z[i]));
        let area = members.len() as f32 * field.cell * field.cell;
        if depth >= lake_depth && area >= LAKE_AREA_M2 {
            for &i in members {
                lake[i] = true;
            }
        }
    }

    for &c in &flow.order {
        let c = c as usize;
        let r = flow.receiver[c] as usize;
        if r == c || lake[c] || field.z[c] < river.water {
            continue;
        }
        // Uneven falls, so that rivers do not cross the flats in straight lines.
        let unevenness = (Random::new(c as u64).next() >> 40) as f32 / (1 << 24) as f32;
        let floor = field.z[r] + FALL * (0.2 + 1.6 * unevenness);
        if field.z[c] < floor {
            field.sediment[c] += floor - field.z[c];
            field.z[c] = floor;
        }
    }
}
