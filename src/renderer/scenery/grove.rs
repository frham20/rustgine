//! The copies of one model of the biomes, trees or bushes of the undergrowth: their
//! tiles, the instance buffer that holds them in order, and the stands, lists and draw
//! commands that culling fills.

use super::{
    forest::{stand_buffers, stands_of, Tile},
    FOREST_VIEW_COUNT,
};
use crate::profiler::memory::Category;
use crate::{
    gpu::{buffer, buffer_with_flags, label, transition, upload, upload_to_gpu_with_flags},
    pipeline::INDEXED_INSTANCE_STRIDE,
    renderer::models::MAX_PARTS,
    terrain::map::TerrainMap,
};
use windows::{core::Result, Win32::Graphics::Direct3D12::*};

/// Bytes of a tree in the instance buffer: its position and its height.
const TREE_BYTES: u64 = 16;

fn largest_of(forest: &[Tile]) -> f32 {
    forest
        .iter()
        .flat_map(|tile| &tile.trees)
        .fold(0.0, |largest, tree| largest.max(tree[3]))
}

pub(super) struct Grove {
    /// Every tile of the map, whose trees the instance buffer holds in order.
    pub(super) forest: Vec<Tile>,
    pub(super) instances: ID3D12Resource,
    pub(super) tree_count: u32,
    pub(super) stands: ID3D12Resource,
    pub(super) stand_count: u32,
    /// What culling counts for each stand, level and view, and where it places the stands.
    pub(super) counts: ID3D12Resource,
    /// The trees to draw: a list for each view, with the trees of each level one after the other.
    pub(super) lists: ID3D12Resource,
    /// The draw of each part of the model in each view, with room for as many parts as a model
    /// can have.
    pub(super) commands: ID3D12Resource,
    /// The largest of the heights of the trees, or of the scales of the copies of a model.
    pub(super) largest: f32,
    /// No copy is drawn past it, whatever the distances of the model.
    pub(super) reach: f32,
    /// Whether the copies stand on the ground that is drawn, which new ones do not yet.
    pub(super) anchored: bool,
    /// Whether culling has filled the lists and the commands, which then wait to be read by the
    /// draws. New ones have not been culled.
    pub(super) culled: bool,
}

impl Grove {
    pub(super) unsafe fn new(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        map: &TerrainMap,
        forest: Vec<Tile>,
    ) -> Result<Self> {
        let mut trees: Vec<[f32; 4]> = forest
            .iter()
            .flat_map(|tile| &tile.trees)
            .copied()
            .collect();
        let tree_count = trees.len() as u32;
        let stands = stands_of(map, &forest);
        let stand_count = stands.len() as u32;
        if trees.is_empty() {
            trees.push([0.0; 4]);
        }
        let instances = upload_to_gpu_with_flags(
            device,
            list,
            &trees,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            staging,
        )?;
        let buffers = stand_buffers(device, list, staging, stands, tree_count)?;
        let commands = buffer_with_flags(
            device,
            (MAX_PARTS * FOREST_VIEW_COUNT) as u64 * u64::from(INDEXED_INSTANCE_STRIDE),
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        )?;
        label(&instances, "Forest: trees", Category::Vegetation);
        label(&commands, "Forest: draw commands", Category::Vegetation);
        Ok(Self {
            largest: largest_of(&forest),
            forest,
            instances,
            tree_count,
            stands: buffers.stands,
            stand_count,
            counts: buffers.counts,
            lists: buffers.lists,
            commands,
            reach: f32::INFINITY,
            anchored: false,
            culled: false,
        })
    }

    /// Replaces the tiles of `scattered`, by their index. The trees of the others
    /// are copied from the old instance buffer on the GPU. Replaced buffers move
    /// to `staging`, since frames in flight may still read them.
    pub(super) unsafe fn replace_tiles(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        staging: &mut Vec<ID3D12Resource>,
        map: &TerrainMap,
        scattered: Vec<(usize, Tile)>,
    ) -> Result<()> {
        let old_counts: Vec<u64> = self
            .forest
            .iter()
            .map(|tile| tile.trees.len() as u64)
            .collect();
        let mut fresh = Vec::new();
        let mut changed = vec![false; self.forest.len()];
        for (i, tile) in scattered {
            fresh.extend_from_slice(&tile.trees);
            changed[i] = true;
            self.forest[i] = tile;
        }
        let tree_count: usize = self.forest.iter().map(|tile| tile.trees.len()).sum();
        let instances = buffer_with_flags(
            device,
            tree_count.max(1) as u64 * TREE_BYTES,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        )?;
        let source = buffer(
            device,
            fresh.len().max(1) as u64 * TREE_BYTES,
            D3D12_HEAP_TYPE_UPLOAD,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        upload(&source, &fresh)?;
        // Ranges of the new buffer, in trees: whether they are fresh, where they
        // come from, where they go and their length. Neighbours are joined.
        let mut copies: Vec<(bool, u64, u64, u64)> = Vec::new();
        let (mut old, mut new, mut staged) = (0, 0, 0);
        for ((tile, &old_count), &changed) in self.forest.iter().zip(&old_counts).zip(&changed) {
            let count = tile.trees.len() as u64;
            let from = if changed { staged } else { old };
            match copies.last_mut() {
                Some(last) if last.0 == changed && last.1 + last.3 == from => last.3 += count,
                _ if count > 0 => copies.push((changed, from, new, count)),
                _ => {}
            }
            old += old_count;
            new += count;
            if changed {
                staged += count;
            }
        }
        for &(fresh, from, to, count) in &copies {
            let from_buffer = if fresh { &source } else { &self.instances };
            list.CopyBufferRegion(
                &instances,
                to * TREE_BYTES,
                from_buffer,
                from * TREE_BYTES,
                count * TREE_BYTES,
            );
        }
        // With no tree left, nothing was copied and nothing reads the buffer.
        if !copies.is_empty() {
            transition(
                list,
                &instances,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            );
        }
        staging.push(source);
        staging.push(std::mem::replace(&mut self.instances, instances));
        let stands = stands_of(map, &self.forest);
        self.largest = largest_of(&self.forest);
        self.tree_count = tree_count as u32;
        self.stand_count = stands.len() as u32;
        let buffers = stand_buffers(device, list, staging, stands, self.tree_count)?;
        staging.push(std::mem::replace(&mut self.stands, buffers.stands));
        staging.push(std::mem::replace(&mut self.counts, buffers.counts));
        staging.push(std::mem::replace(&mut self.lists, buffers.lists));
        self.anchored = false;
        self.culled = false;
        Ok(())
    }
}
