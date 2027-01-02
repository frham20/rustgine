//! The passes that the renderer records into a frame.

use super::{
    grass_looks,
    layout::BUFFER_COUNT,
    ocean::Ocean,
    layout::{
        BLOOM_RTV, BLOOM_SRV, CLOUD_DISTANCE_RTV, CLOUD_FRESH_RTV, CLOUD_LIMIT_RTV,
        CLOUD_NOISE_SRV, CLOUD_PAST_SRV, CLOUD_RTV, CLOUD_SHADOW_RTV, CLOUD_SHADOW_SIZE,
        CLOUD_SHADOW_SRV, CLOUD_SRV, COLOR_COPY_SRV, COLOR_RTV, COLOR_SRV, DEPTH_DSV,
        DEPTH_READ_DSV, GBUFFER_RTV, GBUFFER_SRV, GOD_RAYS_DIVISOR, GOD_RAYS_RTV, GOD_RAYS_SRV,
        GRASS_PICTURES, GRASS_PICTURES_SRV, GROUND_PAINT_SRV, GROUND_PICTURES, GROUND_PICTURES_SRV,
        HORIZON_RTV, HORIZON_SIZE, HORIZON_SRV, LANDFORMS_SRV, MOVING_SHADOW_DSV, OCEAN_SRV,
        PARTICLE_SHADOW_CLEAR, PARTICLE_SHADOW_RTV, REACTIVE_RTV, SAMPLE_STATE, SHADOW_DSV,
        SHADOW_SRV, TERRAIN_TEXTURES_SRV, UPSCALED_SRV, WATER_RTV, WATER_SRV, SEA_DSV, SEA_RTV,
    },
    particles::{EffectFrame, Particles, Surroundings},
    presenter::Display,
    scenery,
    shared::Shared,
    targets::Targets,
    timing::Section,
    world::World,
    RenderMode, WIREFRAME_BACKGROUND,
};
use crate::{
    camera::Camera,
    gpu::*,
    grass::GrassGround,
    pipeline::{
        SurfacePass, CASCADE_ROOT, CLOUD_HISTORY_ROOT, CLOUD_SHADOW_ROOT, GRASS_PICTURES_ROOT,
        GROUND_PAINT_ROOT, GROUND_PICTURES_ROOT, HORIZON_ROOT, LANDFORMS_ROOT, OCEAN_ROOT,
        PASS_CONSTANT_ROOT,
        TERRAIN_TEXTURES_ROOT, WATER_CLOUDS_ROOT, WATER_SURFACE_ROOT,
    },
    profiler::{self, Bypass},
    scene::{
        Animation, Frame, ModelInstance, SceneLight, MOVING_SHADOW_SIZE, PARTICLE_SHADOW_SIZE,
        SHADOW_CASCADES,
    },
    terrain::vista::VistaKind,
    AppResult,
};
use std::slice;
use windows::Win32::Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*};

const CASCADE_ZONES: [&str; SHADOW_CASCADES] = ["Cascade 0", "Cascade 1", "Cascade 2", "Cascade 3"];

impl World {
    /// Draws the shadows of the cascades of `draw`, or only clears them unless `cast`.
    unsafe fn shadow_pass(&self, gpu: &Shared, draw: [bool; SHADOW_CASCADES], cast: bool) {
        let list = &gpu.list;
        transition(
            list,
            &self.shadow,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
        );
        gpu.viewport(gpu.shadow_size, gpu.shadow_size);
        let layers = SHADOW_CASCADES;
        for cascade in (0..layers).filter(|&cascade| draw[cascade]) {
            let _zone = gpu.timing.zone(list, CASCADE_ZONES[cascade]);
            let depth = self.dsv.cpu(SHADOW_DSV + cascade);
            list.OMSetRenderTargets(0, None, false, Some(&depth));
            list.ClearDepthStencilView(depth, D3D12_CLEAR_FLAG_DEPTH, SHADOW_DEPTH_CLEAR, 0, &[]);
            list.SetGraphicsRoot32BitConstant(CASCADE_ROOT, cascade as u32, 0);
            if cast {
                self.scene.draw_shadow(list, &self.srv, cascade);
            }
        }
        transition(
            list,
            &self.shadow,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            SAMPLE_STATE,
        );
    }

    /// Draws the shadows of the models that move into their own map.
    unsafe fn moving_shadow_pass(&self, gpu: &Shared) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "Shadows of what moves");
        transition(
            list,
            &self.moving_shadow,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
        );
        gpu.viewport(MOVING_SHADOW_SIZE, MOVING_SHADOW_SIZE);
        let depth = self.dsv.cpu(MOVING_SHADOW_DSV);
        list.OMSetRenderTargets(0, None, false, Some(&depth));
        list.ClearDepthStencilView(depth, D3D12_CLEAR_FLAG_DEPTH, SHADOW_DEPTH_CLEAR, 0, &[]);
        // Its projection follows those of the cascades.
        list.SetGraphicsRoot32BitConstant(CASCADE_ROOT, SHADOW_CASCADES as u32, 0);
        self.scene.models.shadows(list, &self.srv, SHADOW_CASCADES);
        transition(
            list,
            &self.moving_shadow,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            SAMPLE_STATE,
        );
    }

    /// Draws the clouds of the frame. With `reuse`, one texel in four is marched and
    /// the others come from those of the last frame.
    unsafe fn cloud_pass(&self, gpu: &Shared, targets: &Targets, reuse: bool) {
        let list = &gpu.list;
        let clouds = &targets.clouds;
        let divisor = gpu.cloud_quality.resolution_divisor;
        let [width, height] = targets.size;
        let size = [width, height].map(|side| side.div_ceil(divisor));
        let _zone = gpu.timing.zone(list, "Clouds");
        list.SetGraphicsRootDescriptorTable(TERRAIN_TEXTURES_ROOT, self.srv.gpu(CLOUD_NOISE_SRV));
        // The depth, where the clouds stop when they are seen from above.
        list.SetGraphicsRootDescriptorTable(7, self.srv.gpu(GBUFFER_SRV));
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        if reuse {
            for (current, past) in [
                (&clouds.color, &clouds.past),
                (&clouds.limits, &clouds.past_limits),
            ] {
                transition(
                    list,
                    current,
                    SAMPLE_STATE,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                );
                transition(list, past, SAMPLE_STATE, D3D12_RESOURCE_STATE_COPY_DEST);
                list.CopyResource(past, current);
                transition(
                    list,
                    current,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    SAMPLE_STATE,
                );
                transition(list, past, D3D12_RESOURCE_STATE_COPY_DEST, SAMPLE_STATE);
            }
            let marched = [&clouds.fresh, &clouds.fresh_distances];
            for texture in marched {
                transition(
                    list,
                    texture,
                    SAMPLE_STATE,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                );
            }
            let targets_of_march = [
                self.rtv.cpu(CLOUD_FRESH_RTV),
                self.rtv.cpu(CLOUD_DISTANCE_RTV),
            ];
            list.OMSetRenderTargets(2, Some(targets_of_march.as_ptr()), false, None);
            let [half_width, half_height] = size.map(|side| side.div_ceil(2));
            gpu.viewport(half_width, half_height);
            list.SetPipelineState(&gpu.pipes.clouds_fresh);
            drew();
            list.DrawInstanced(3, 1, 0, 0);
            for texture in marched {
                transition(
                    list,
                    texture,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    SAMPLE_STATE,
                );
            }
            list.SetGraphicsRootDescriptorTable(CLOUD_HISTORY_ROOT, self.srv.gpu(CLOUD_PAST_SRV));
        }
        let pictures = [&clouds.color, &clouds.limits];
        for picture in pictures {
            transition(
                list,
                picture,
                SAMPLE_STATE,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );
        }
        let targets_of_picture = [self.rtv.cpu(CLOUD_RTV), self.rtv.cpu(CLOUD_LIMIT_RTV)];
        list.OMSetRenderTargets(2, Some(targets_of_picture.as_ptr()), false, None);
        gpu.viewport(size[0], size[1]);
        list.SetPipelineState(if reuse {
            &gpu.pipes.clouds_reuse
        } else {
            &gpu.pipes.clouds
        });
        drew();
        list.DrawInstanced(3, 1, 0, 0);
        for picture in pictures {
            transition(
                list,
                picture,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                SAMPLE_STATE,
            );
        }
        gpu.viewport(width, height);
    }

    unsafe fn cloud_shadow_pass(&self, gpu: &Shared, scenery: &scenery::Landscape) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "Cloud shadows");
        transition(
            list,
            &self.cloud_shadow,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        gpu.viewport(CLOUD_SHADOW_SIZE, CLOUD_SHADOW_SIZE);
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(CLOUD_SHADOW_RTV)), false, None);
        list.SetGraphicsRootDescriptorTable(TERRAIN_TEXTURES_ROOT, self.srv.gpu(CLOUD_NOISE_SRV));
        list.SetPipelineState(scenery.cloud_shadow());
        list.SetGraphicsRoot32BitConstant(1, CLOUD_SHADOW_SIZE, 0);
        drew();
        list.DrawInstanced(3, 1, 0, 0);
        transition(
            list,
            &self.cloud_shadow,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
    }

    /// Marches the air at the horizon into its table, for the frame.
    unsafe fn horizon_pass(&self, gpu: &Shared) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "Air at the horizon");
        transition(
            list,
            &self.horizon,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        let [width, height] = HORIZON_SIZE;
        gpu.viewport(width, height);
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(HORIZON_RTV)), false, None);
        list.SetPipelineState(&gpu.pipes.horizon_table);
        drew();
        list.DrawInstanced(3, 1, 0, 0);
        transition(
            list,
            &self.horizon,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
    }

    /// Marches the air for the beams of sunlight at a fraction of the scene's
    /// size, then lays them over the lit scene.
    unsafe fn god_ray_passes(&self, gpu: &Shared, targets: &Targets) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "God rays");
        let [width, height] = targets.size;
        transition(
            list,
            &targets.god_rays,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(GOD_RAYS_RTV)), false, None);
        gpu.viewport(
            width.div_ceil(GOD_RAYS_DIVISOR),
            height.div_ceil(GOD_RAYS_DIVISOR),
        );
        list.SetPipelineState(&gpu.pipes.god_rays_march);
        drew();
        list.DrawInstanced(3, 1, 0, 0);
        transition(
            list,
            &targets.god_rays,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
        gpu.viewport(width, height);
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(COLOR_RTV)), false, None);
        list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(GOD_RAYS_SRV));
        list.SetPipelineState(&gpu.pipes.god_rays);
        drew();
        list.DrawInstanced(3, 1, 0, 0);
    }

    /// Binds what the passes of the scene share, after the root signature, whatever was
    /// bound before.
    unsafe fn bind_scene(&self, gpu: &Shared, frame_index: usize) {
        let list = &gpu.list;
        list.SetGraphicsRootSignature(&gpu.pipes.root);
        list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
        list.SetGraphicsRootConstantBufferView(
            0,
            self.slots[frame_index].constants.GetGPUVirtualAddress(),
        );
        list.SetGraphicsRoot32BitConstant(CASCADE_ROOT, 0, 0);
        list.SetGraphicsRootDescriptorTable(LANDFORMS_ROOT, self.srv.gpu(LANDFORMS_SRV));
        list.SetGraphicsRootDescriptorTable(OCEAN_ROOT, self.srv.gpu(OCEAN_SRV));
        list.SetGraphicsRootDescriptorTable(
            GROUND_PICTURES_ROOT,
            self.srv
                .gpu(GROUND_PICTURES_SRV + frame_index * GROUND_PICTURES),
        );
        list.SetGraphicsRootDescriptorTable(GROUND_PAINT_ROOT, self.srv.gpu(GROUND_PAINT_SRV));
        list.SetGraphicsRootDescriptorTable(
            GRASS_PICTURES_ROOT,
            self.srv
                .gpu(GRASS_PICTURES_SRV + frame_index * GRASS_PICTURES),
        );
        self.scene.terrain.bind(list);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    }

    unsafe fn lighting_pass(&self, gpu: &Shared, targets: &Targets, beams: bool) {
        let list = &gpu.list;
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(COLOR_RTV)), false, None);
        for attachment in &targets.gbuffer {
            transition(
                list,
                attachment,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                SAMPLE_STATE,
            );
        }
        list.SetGraphicsRootDescriptorTable(3, self.srv.gpu(SHADOW_SRV));
        list.SetGraphicsRootDescriptorTable(7, self.srv.gpu(GBUFFER_SRV));
        list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(CLOUD_SRV));
        list.SetGraphicsRootDescriptorTable(WATER_SURFACE_ROOT, self.srv.gpu(WATER_SRV));
        list.SetPipelineState(&gpu.pipes.lighting);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        drew();
        list.DrawInstanced(3, 1, 0, 0);
        if self.scene.scenery.has_water() {
            self.water_pass(gpu, targets);
        }
        if beams {
            self.god_ray_passes(gpu, targets);
        }
        transition(
            list,
            &targets.depth,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
        );
    }

    /// Draws the surface of the water into its own target, over the scene that
    /// the water lets through. The lighting reads it to tint what lies under the water.
    /// A sea with waves writes what they moved beside it, and hides itself with a depth of
    /// its own.
    unsafe fn water_surface_pass(&self, gpu: &Shared, targets: &Targets, frame_index: usize) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "Water surface");
        transition(
            list,
            &targets.water,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        let water = self.rtv.cpu(WATER_RTV);
        list.ClearRenderTargetView(water, &[0.0; 4], None);
        let mut depth = self.dsv.cpu(DEPTH_DSV);
        // What the sea wrote at another frame is cleared even when it is flat again.
        if let Some(sea) = &targets.sea {
            let moved = self.rtv.cpu(SEA_RTV);
            transition(
                list,
                &sea.moved,
                SAMPLE_STATE,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );
            list.ClearRenderTargetView(moved, &[0.0; 4], None);
            if let Some(ocean) = self.ocean.as_ref().filter(|_| self.scene.scenery.waves()) {
                targets.start_sea(list);
                depth = self.dsv.cpu(SEA_DSV);
                let both = [water, moved];
                list.OMSetRenderTargets(2, Some(both.as_ptr()), false, Some(&depth));
                list.SetPipelineState(self.scene.scenery.sea_pipeline());
                ocean.draw(list, frame_index);
            }
            transition(
                list,
                &sea.moved,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                SAMPLE_STATE,
            );
        }
        list.OMSetRenderTargets(1, Some(&water), false, Some(&depth));
        self.scene.draw_water(list);
        transition(
            list,
            &targets.water,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
    }

    /// Gives the water its own colour: what it lets through, what it mirrors and
    /// the foam. The scene is copied first, as it cannot be read and written at
    /// once.
    unsafe fn water_pass(&self, gpu: &Shared, targets: &Targets) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "Water");
        transition(
            list,
            &targets.color,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        );
        transition(
            list,
            &targets.color_copy,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        );
        list.CopyResource(&targets.color_copy, &targets.color);
        transition(
            list,
            &targets.color,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        transition(
            list,
            &targets.color_copy,
            D3D12_RESOURCE_STATE_COPY_DEST,
            SAMPLE_STATE,
        );
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(COLOR_RTV)), false, None);
        list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(COLOR_COPY_SRV));
        list.SetGraphicsRootDescriptorTable(WATER_CLOUDS_ROOT, self.srv.gpu(CLOUD_SRV));
        list.SetPipelineState(&gpu.pipes.water_pass);
        drew();
        list.DrawInstanced(3, 1, 0, 0);
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn scene_pass(
        &self,
        gpu: &Shared,
        targets: &Targets,
        frame_index: usize,
        mode: RenderMode,
        frame: &Frame,
        glass: bool,
        particles: bool,
    ) {
        // Below the horizon, the Sun draws no beams.
        let beams = frame.god_rays.samples > 0 && frame.sun[1] > 0.015;
        let list = &gpu.list;
        transition(
            list,
            &targets.color,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        gpu.viewport(targets.size[0], targets.size[1]);
        let color = self.rtv.cpu(COLOR_RTV);
        let depth = self.dsv.cpu(DEPTH_DSV);
        list.ClearDepthStencilView(depth, D3D12_CLEAR_FLAG_DEPTH, CAMERA_DEPTH_CLEAR, 0, &[]);
        let base_pass = if mode == RenderMode::WireframeOnly {
            list.ClearRenderTargetView(color, &WIREFRAME_BACKGROUND, None);
            // Write solid depth so hidden edges stay out of the wireframe.
            list.OMSetRenderTargets(0, None, false, Some(&depth));
            SurfacePass::Depth
        } else {
            for attachment in &targets.gbuffer {
                transition(
                    list,
                    attachment,
                    SAMPLE_STATE,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                );
            }
            // The clear value marks uncovered pixels as sky. Lighting reads albedo only on geometry.
            list.ClearRenderTargetView(self.rtv.cpu(GBUFFER_RTV + 1), &[0.0; 4], None);
            list.OMSetRenderTargets(
                GBUFFER_FORMATS.len() as u32,
                Some(&self.rtv.cpu(GBUFFER_RTV)),
                true,
                Some(&depth),
            );
            list.SetGraphicsRootDescriptorTable(
                TERRAIN_TEXTURES_ROOT,
                self.srv.gpu(TERRAIN_TEXTURES_SRV),
            );
            SurfacePass::Geometry
        };
        // The ground goes last: what stands on it hides much of it, and a hidden pixel is then
        // not shaded. The marks of the roads need the depth of the ground alone, so while
        // they are shown it goes first.
        if self.keeps_ground {
            self.scene.draw_ground(list, base_pass);
            targets.keep_ground(list);
        }
        self.scene.draw_objects(list, &self.srv, base_pass);
        gpu.timing.split(list, Section::Objects);
        if let Some(grass) = (self.scene.grass.as_ref()).filter(|_| self.grass_shown()) {
            grass.draw(list, frame_index, base_pass);
        }
        gpu.timing.split(list, Section::Grass);
        if !self.keeps_ground {
            self.scene.draw_ground(list, base_pass);
        }
        gpu.timing.split(list, Section::Ground);
        if mode != RenderMode::WireframeOnly {
            if self.scene.scenery.has_water() {
                self.water_surface_pass(gpu, targets, frame_index);
            }
            // The clouds and the lighting read the depth; the lighting pass
            // gives it back.
            transition(
                list,
                &targets.depth,
                D3D12_RESOURCE_STATE_DEPTH_WRITE,
                SAMPLE_STATE,
            );
            if gpu.effects.clouds && !Bypass::Clouds.on() {
                self.cloud_pass(gpu, targets, frame.reuses_clouds());
            }
        }
        gpu.timing.split(list, Section::Clouds);
        if mode != RenderMode::WireframeOnly {
            self.lighting_pass(gpu, targets, beams);
            if glass {
                let _zone = gpu.timing.zone(list, "Glass");
                self.glass_pass(gpu, targets);
                // The pass leaves a root signature of its own; the wireframe and the passes
                // of the picture need that of the scene again.
                self.bind_scene(gpu, frame_index);
            }
            if particles {
                let _zone = gpu.timing.zone(list, "Particles");
                self.particle_pass(gpu, targets, frame_index, glass);
                self.bind_scene(gpu, frame_index);
            }
        }
        if mode != RenderMode::Normal {
            let _zone = gpu.timing.zone(list, "Wireframe");
            list.OMSetRenderTargets(1, Some(&color), false, Some(&depth));
            self.scene.draw_ground(list, SurfacePass::Wireframe);
            self.scene
                .draw_objects(list, &self.srv, SurfacePass::Wireframe);
            if let Some(grass) = (self.scene.grass.as_ref()).filter(|_| self.grass_shown()) {
                grass.draw(list, frame_index, SurfacePass::Wireframe);
            }
        }
        transition(
            list,
            &targets.color,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
        gpu.timing.split(list, Section::Lighting);
    }

    /// Draws the particles over the lit scene and what is seen through, under the depth
    /// of the scene, which only the rocks write. The mask of the upscaling keeps what the
    /// transparent surfaces wrote in it, if they were drawn.
    unsafe fn particle_pass(
        &self,
        gpu: &Shared,
        targets: &Targets,
        frame_index: usize,
        glass: bool,
    ) {
        let (Some(particles), Some(reactive)) = (&self.particles, &targets.reactive) else {
            return;
        };
        let list = &gpu.list;
        transition(
            list,
            reactive,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        // The vertex shader lights each particle and puts the air in front of it.
        let lit_by = [
            &self.shadow,
            &self.moving_shadow,
            &self.cloud_shadow,
            &self.horizon,
        ];
        for resource in lit_by {
            transition(list, resource, SAMPLE_STATE, SAMPLE_STATE | SRV);
        }
        let views = [self.rtv.cpu(COLOR_RTV), self.rtv.cpu(REACTIVE_RTV)];
        if !glass {
            list.ClearRenderTargetView(views[1], &[0.0; 4], None);
        }
        gpu.viewport(targets.size[0], targets.size[1]);
        let constants = self.slots[frame_index].constants.GetGPUVirtualAddress();
        // The rocks first, which write the depth that the others are behind or before.
        let depth = self.dsv.cpu(DEPTH_DSV);
        list.OMSetRenderTargets(2, Some(views.as_ptr()), false, Some(&depth));
        particles.draw_solid(list, frame_index, constants, &self.srv);
        // The pixel shader reads the depth that the particles are tested against.
        let read_depth = D3D12_RESOURCE_STATE_DEPTH_READ | SAMPLE_STATE;
        transition(
            list,
            &targets.depth,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            read_depth,
        );
        let depth = self.dsv.cpu(DEPTH_READ_DSV);
        list.OMSetRenderTargets(2, Some(views.as_ptr()), false, Some(&depth));
        particles.draw(list, frame_index, constants, &self.srv);
        transition(
            list,
            &targets.depth,
            read_depth,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
        );
        for resource in lit_by {
            transition(list, resource, SAMPLE_STATE | SRV, SAMPLE_STATE);
        }
        transition(
            list,
            reactive,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
    }

    /// Counts the births of the effects and moves their particles. Returns whether there
    /// is something to draw.
    unsafe fn move_particles(
        &mut self,
        gpu: &Shared,
        i: usize,
        frame: &Frame,
        effects: EffectFrame<'_>,
    ) -> AppResult<bool> {
        let shown = gpu.effects.particles && !Bypass::Particles.on();
        let effects = if shown {
            effects
        } else {
            EffectFrame::default()
        };
        if self.particles.is_none() {
            // Nothing is made until a scene has an effect.
            if effects.instances.is_empty() {
                return Ok(false);
            }
            self.particles = Some(Particles::new(&gpu.device, self.slots.len())?);
        }
        let Some(particles) = &mut self.particles else {
            return Ok(false);
        };
        let _zone = gpu.timing.zone(&gpu.list, "Particles: motion");
        // What the last frame of this view saw, for the particles to collide with: its
        // depth is still there.
        let seen = (self.seen_depth).zip(self.targets.as_ref());
        let depth = seen.map(|(_, targets)| &targets.depth);
        if let Some(depth) = depth {
            transition(&gpu.list, depth, D3D12_RESOURCE_STATE_DEPTH_WRITE, SRV);
        }
        let around = Surroundings {
            frame,
            constants: self.slots[i].constants.GetGPUVirtualAddress(),
            heap: &self.srv,
            terrain: &self.scene.terrain,
            seen: seen.map(|(seen, _)| seen),
        };
        let moved = particles.simulate(&gpu.device, &gpu.list, i, around, effects);
        if let Some(depth) = depth {
            transition(&gpu.list, depth, SRV, D3D12_RESOURCE_STATE_DEPTH_WRITE);
        }
        Ok(moved?)
    }

    /// Draws the particles that cast shadows into their map, as the Sun sees them.
    unsafe fn particle_shadow_pass(&self, gpu: &Shared, i: usize) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "Particles: shadows");
        transition(
            list,
            &self.particle_shadow,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        let view = self.rtv.cpu(PARTICLE_SHADOW_RTV);
        gpu.viewport(PARTICLE_SHADOW_SIZE, PARTICLE_SHADOW_SIZE);
        list.OMSetRenderTargets(1, Some(&view), false, None);
        list.ClearRenderTargetView(view, &PARTICLE_SHADOW_CLEAR, None);
        if let Some(particles) = &self.particles {
            let constants = self.slots[i].constants.GetGPUVirtualAddress();
            particles.draw_shadows(list, i, constants, &self.srv);
            // It took the bindings of the scene.
            self.bind_scene(gpu, i);
        }
        transition(
            list,
            &self.particle_shadow,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
    }

    /// Whether the grass is drawn: not while a layer of the ground is lit up, nor while
    /// the profiler does without it.
    fn grass_shown(&self) -> bool {
        self.ground_highlight.is_none() && !Bypass::Grass.on()
    }

    /// The view of the scene as the picture is made of it: upscaled, or as it was drawn.
    fn picture_source(&self) -> usize {
        match self.upscaling {
            Some(_) => UPSCALED_SRV,
            None => COLOR_SRV,
        }
    }

    /// Spreads the bright parts of the scene down a chain of half sizes and
    /// back up, leaving their sum in the first level.
    unsafe fn bloom_pass(&self, gpu: &Shared, targets: &Targets) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "Bloom");
        let levels = targets.bloom_sizes.len();
        let draw = |level: usize, source: usize, pipeline| {
            let [width, height] = targets.bloom_sizes[level];
            transition_level(
                list,
                &targets.bloom,
                level as u32,
                SAMPLE_STATE,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            );
            list.OMSetRenderTargets(1, Some(&self.rtv.cpu(BLOOM_RTV + level)), false, None);
            gpu.viewport(width, height);
            list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(source));
            list.SetGraphicsRoot32BitConstant(PASS_CONSTANT_ROOT, width | height << 16, 0);
            list.SetPipelineState(pipeline);
            drew();
            list.DrawInstanced(3, 1, 0, 0);
            transition_level(
                list,
                &targets.bloom,
                level as u32,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                SAMPLE_STATE,
            );
        };
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        for level in 0..levels {
            let source = match level {
                0 => self.picture_source(),
                _ => BLOOM_SRV + level - 1,
            };
            draw(level, source, &gpu.pipes.bloom_down);
        }
        for level in (0..levels - 1).rev() {
            draw(level, BLOOM_SRV + level + 1, &gpu.pipes.bloom_up);
        }
    }

    /// Records the scene into the scene targets, for `record_output` to tone
    /// map, on the open command list of frame slot `i`. Returns whether the next
    /// frame of the same view may differ: the ground has just changed, a shadow
    /// cascade still lags, or a model is still being loaded.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn record_scene(
        &mut self,
        gpu: &Shared,
        i: usize,
        display: Display,
        camera: &Camera,
        animation: Animation,
        exposure: f32,
        mode: RenderMode,
        fps: [u32; 4],
        lights: &[SceneLight],
        models: &[ModelInstance],
        effects: EffectFrame<'_>,
    ) -> AppResult<bool> {
        let preparing = profiler::zone("Prepare the scene");
        let grass_shown = self.grass_shown();
        let slot = &mut self.slots[i];
        let mut frame = Frame::new(
            self.targets.as_ref().unwrap().size,
            camera,
            animation,
            exposure,
            display.hdr,
            display.levels.scene_white,
            display.levels.peak,
        );
        if let Some(upscaling) = &mut self.upscaling {
            upscaling.jitter(&mut frame);
        }
        let lod = self.scene.terrain.lod(camera.eye, gpu.terrain_detail);
        frame.set_terrain(self.scene.terrain.constants(), &lod);
        frame.fps_hud = fps;
        frame.cloud_quality = gpu.cloud_quality;
        frame.god_rays = gpu.god_rays;
        // The shaders take zero samples to mean that there is nothing to do.
        let clouds = gpu.effects.clouds && !Bypass::Clouds.on();
        if !clouds {
            frame.cloud_quality.view_steps = 0;
            frame.cloud_quality.light_steps = 0;
            frame.cloud_quality.shadow_steps = 0;
        }
        if !gpu.effects.god_rays || gpu.god_rays.intensity <= 0.0 || Bypass::GodRays.on() {
            frame.god_rays.samples = 0;
        }
        frame.set_look(gpu.look);
        self.lights_skipped = if gpu.effects.lights && !Bypass::Lights.on() {
            frame.set_lights(lights)
        } else {
            0
        };
        let drift = self
            .cloud_drift
            .advance(animation.cloud_wind(), &gpu.clouds);
        frame.set_clouds(&gpu.clouds, drift);
        let open = self.scene.terrain.map().vista.kind == VistaKind::Water;
        let sight = frame.sight();
        let camera_view = frame.camera_view();
        self.scene
            .scenery
            .see_water(&gpu.device, i, open, &sight, (&lod, &camera_view))?;
        self.scene
            .roads
            .see(&sight, glam::Vec3::from_slice(&frame.camera[..3]));
        frame.set_water(gpu.water, self.scene.scenery.has_water(), open);
        // Whether the sea of this frame has waves.
        let waves = open && gpu.ocean.enabled && !Bypass::Ocean.on();
        self.scene.scenery.set_waves(waves);
        frame.ground = self.scene.ground.prepare(
            &gpu.device,
            &self.srv,
            i,
            &self.scene.terrain.map().ground,
            &self.scene.models,
        );
        if let Some(slot) = self.ground_highlight {
            frame.ground.highlight = u32::from(slot);
        }
        frame.configure_scenery(gpu.shadow_size);
        let casters = gpu.effects.particles
            && mode != RenderMode::WireframeOnly
            && !Bypass::Particles.on()
            && !Bypass::Shadows.on()
            && (effects.instances.iter()).any(|instance| instance.effect.casts_shadow());
        if casters {
            frame.set_particle_shadow();
        }
        let marches = clouds && mode != RenderMode::WireframeOnly;
        let past = self.cloud_past.filter(|_| marches);
        let next_past = frame.reuse_clouds(past);
        self.cloud_past = marches.then_some(next_past);
        // What casts the shadows changed: the models that stand still, the levels of the
        // ground after an edit, or the forest. A view that moves changes none of it.
        let see_through = gpu.transparency.enabled && !Bypass::Transparency.on();
        self.scene.models.set_see_through(see_through);
        let shown = self.scene.models.show(models, &frame);
        let renewed = self.scene.terrain.renewed(&lod);
        let forest_renewed = self.scene.scenery.forest_renewed(&self.scene.models);
        if shown.standing || renewed || forest_renewed {
            self.shadows.redraw();
        }
        // No cascade is drawn, so what they hold matches nothing.
        let shadows = mode != RenderMode::WireframeOnly && frame.sun[1] > 0.0;
        if !shadows {
            self.shadows.redraw();
        }
        let mut shadow_plan = self.shadows.plan(&mut frame, gpu.shadow_size);
        // To do without the shadows, the cascades are cleared and nothing is drawn in
        // them; all of them are drawn again once they are wanted.
        let unshadowed = shadows && Bypass::Shadows.on();
        if unshadowed {
            self.shadows.redraw();
            shadow_plan.draw = [false; SHADOW_CASCADES];
            shadow_plan.behind = false;
        }
        if shadow_plan.draw.contains(&true) {
            profiler::event("Shadow cascades drawn again", || {
                let cause = if shown.standing {
                    "the models that stand still changed"
                } else if renewed {
                    "the ground changed"
                } else if forest_renewed {
                    "the forest changed"
                } else {
                    "the view or the Sun moved"
                };
                let drawn = (0..SHADOW_CASCADES)
                    .filter(|&cascade| shadow_plan.draw[cascade])
                    .map(|cascade| cascade.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("Cascades {drawn}: {cause}.")
            });
        }
        // What moves is drawn again when it or its box changed.
        let layer = shown.layer.filter(|_| shadows && !unshadowed);
        frame.set_moving_shadow(layer.as_ref());
        let draw_moving = layer.is_some() && (shown.moved || layer != self.moving_drawn);
        self.moving_drawn = layer;
        if let Some(grass) = &self.scene.grass {
            frame.grass_biomes = grass.settings.biomes();
            frame.grass_off = u32::from(
                !grass.settings.enabled || self.ground_highlight.is_some() || Bypass::Grass.on(),
            );
            frame.grass_species = grass_looks::prepare(
                &gpu.device,
                &self.srv,
                i,
                &grass.settings.looks,
                &self.scene.models,
            );
        }
        let transparency = gpu.transparency;
        let size = self.targets.as_ref().unwrap().size;
        frame.transparency_room = [transparency.quality.room(size), 0, 0, 0];
        // What the waves of this frame will hold, which the constants tell.
        if waves {
            if self.ocean.is_none() {
                self.ocean = Some(Ocean::new(&gpu.device, &self.srv, BUFFER_COUNT)?);
            }
            let ocean = self.ocean.as_mut().expect("made above");
            let depth_m = self.scene.terrain.map().vista.depth_m;
            let time = animation.ocean_time();
            let sea = ocean.prepare(i, &gpu.ocean, depth_m, time)?;
            let map = self.scene.terrain.map();
            let shore = ocean.prepare_shore(i, map, self.scene.scenery.edge())?;
            let eye = glam::Vec3::from_slice(&frame.camera[..3]);
            let curvature = gpu.look.drop_per_square_metre();
            // No wave goes much farther from rest than the significant height.
            let amplitude = gpu.ocean.significant_height() + 1.0;
            ocean.choose(
                i,
                (eye, map.water_level, curvature),
                amplitude,
                &|low, high| sight.sees_box(low, high),
            )?;
            frame.set_ocean(&gpu.ocean, sea.current, sea.fine_variance, shore);
        }
        upload(&slot.constants, slice::from_ref(&frame))?;
        if let Some(upscaling) = &self.upscaling {
            let over = frame.over_picture(upscaling.picture);
            upload(&slot.over_constants, slice::from_ref(&over))?;
        }
        let list = &gpu.list;
        self.scene.models.prepare(
            &gpu.device,
            list,
            i,
            &frame,
            gpu.shadow_size,
            shadow_plan.draw,
        )?;
        drop(preparing);
        let _recording = profiler::zone("Record the passes");
        gpu.timing.start(list);
        // The compute shaders below read the ground through it.
        list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
        let terrain_changed =
            self.scene
                .terrain
                .prepare(&gpu.device, i, &frame, &lod, shadow_plan.draw)?;
        if terrain_changed {
            profiler::event("Terrain prepared again", || {
                "Its heights or its levels changed.".into()
            });
        }
        let scenery = &mut self.scene.scenery;
        scenery.prepare_forest_draws(
            list,
            slot.constants.GetGPUVirtualAddress(),
            &frame,
            &self.scene.models,
        );
        gpu.timing.split(list, Section::Forest);
        scenery.anchor_trees(
            list,
            slot.constants.GetGPUVirtualAddress(),
            &self.scene.terrain,
            terrain_changed,
        );
        gpu.timing.split(list, Section::Terrain);
        if let Some(grass) = (self.scene.grass.as_mut()).filter(|_| grass_shown) {
            grass.prepare(
                &gpu.device,
                list,
                i,
                slot.constants.GetGPUVirtualAddress(),
                GrassGround {
                    terrain: &self.scene.terrain,
                    roads: self.scene.roads.cover(),
                },
            )?;
        }
        if let Some(ocean) = self.ocean.as_mut().filter(|_| waves) {
            let _zone = gpu.timing.zone(list, "Waves of the sea");
            ocean.record(list, &gpu.pipes.ocean, &self.srv);
        }
        gpu.timing.stop(list, Section::GrassGeneration);
        // The world drawn before this one leaves tables of its own heap, which the same root
        // signature would keep. No query may be open while the state is cleared, so the
        // next section opens after it.
        list.ClearState(None);
        gpu.timing.start(list);
        self.bind_scene(gpu, i);
        if shadows {
            if unshadowed {
                self.shadow_pass(gpu, [true; SHADOW_CASCADES], false);
            } else if shadow_plan.draw.contains(&true) {
                self.shadow_pass(gpu, shadow_plan.draw, true);
            }
            if draw_moving {
                self.moving_shadow_pass(gpu);
            }
            // Down to the horizon: the glitter on the water goes by it too.
            if frame.cloud_quality.shadow_steps > 0 {
                self.cloud_shadow_pass(gpu, &self.scene.scenery);
            }
        }
        // The pass of the transparent surfaces only runs while one of them is drawn, and
        // costs nothing otherwise.
        let glass = mode != RenderMode::WireframeOnly
            && (self.scene.models.glass_in_view()
                || self.scene.scenery.has_glass(&self.scene.models));
        if glass {
            let targets = self.targets.as_mut().unwrap();
            targets.need_glass(&gpu.device, &self.rtv, &self.srv, transparency.quality)?;
        }
        if waves && mode != RenderMode::WireframeOnly {
            let targets = self.targets.as_mut().unwrap();
            targets.need_sea(&gpu.device, &self.rtv, &self.dsv, &self.srv)?;
        }
        let particles =
            self.move_particles(gpu, i, &frame, effects)? && mode != RenderMode::WireframeOnly;
        if frame.shades_by_particles() {
            self.particle_shadow_pass(gpu, i);
        }
        if particles {
            let targets = self.targets.as_mut().unwrap();
            targets.need_reactive(&gpu.device, &self.rtv)?;
        }
        let list = &gpu.list;
        let targets = self.targets.as_ref().unwrap();
        list.SetGraphicsRootDescriptorTable(CLOUD_SHADOW_ROOT, self.srv.gpu(CLOUD_SHADOW_SRV));
        if mode != RenderMode::WireframeOnly {
            self.horizon_pass(gpu);
        }
        list.SetGraphicsRootDescriptorTable(HORIZON_ROOT, self.srv.gpu(HORIZON_SRV));
        gpu.timing.split(list, Section::Shadows);
        self.scene_pass(gpu, targets, i, mode, &frame, glass, particles);
        self.seen_depth = Some(frame.view_projection);
        let picture = targets.picture;
        if self.upscaling.is_some() {
            let _zone = gpu.timing.zone(list, "Upscaling");
            let reactive = glass || particles;
            self.upscale(gpu, i, &frame, camera, reactive, gpu.upscale.sharpness)?;
        }
        // What follows draws the picture, at its size.
        let constants = match self.upscaling {
            Some(_) => &self.slots[i].over_constants,
            None => &self.slots[i].constants,
        };
        let constants = constants.GetGPUVirtualAddress();
        let dof = gpu.dof.enabled
            && self.depth_of_field
            && mode == RenderMode::Normal
            && !Bypass::DepthOfField.on();
        if dof {
            let _zone = gpu.timing.zone(list, "Depth of field");
            self.depth_of_field_passes(gpu, camera.lens.near_m)?;
        }
        // Both took the list's bindings.
        if dof || self.upscaling.is_some() {
            list.SetGraphicsRootSignature(&gpu.pipes.root);
            list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
            list.SetGraphicsRootConstantBufferView(0, constants);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        }
        let targets = self.targets.as_ref().unwrap();
        let bloom = gpu.look.bloom > 0.0 && mode != RenderMode::WireframeOnly;
        if bloom {
            self.bloom_pass(gpu, targets);
        }
        // The output adds the levels that it is told of.
        let levels = if bloom { targets.bloom_sizes.len() } else { 0 };
        list.SetGraphicsRoot32BitConstant(PASS_CONSTANT_ROOT, levels as u32, 0);
        gpu.viewport(picture[0], picture[1]);
        let accumulating = (self.upscaling.as_ref()).is_some_and(|upscaling| !upscaling.settled());
        let loading = self.scene.models.loading()
            || (self.particles.as_ref()).is_some_and(Particles::loading);
        Ok(accumulating || terrain_changed || shadow_plan.behind || loading)
    }

    /// Tone maps the recorded scene into a target of its size, in the format of
    /// the swap chain of the window that shows it.
    pub(super) unsafe fn record_output(
        &self,
        gpu: &Shared,
        hdr: bool,
        target: D3D12_CPU_DESCRIPTOR_HANDLE,
    ) {
        let list = &gpu.list;
        let _zone = gpu.timing.zone(list, "Tone map");
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.SetPipelineState(if hdr { &gpu.pipes.hdr } else { &gpu.pipes.sdr });
        list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(self.picture_source()));
        list.SetGraphicsRootDescriptorTable(WATER_SURFACE_ROOT, self.srv.gpu(BLOOM_SRV));
        drew();
        list.DrawInstanced(3, 1, 0, 0);
    }
}
