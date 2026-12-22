//! The passes that the renderer records into a frame.

use super::{
    layout::{
        BLOOM_RTV, BLOOM_SRV, CLOUD_NOISE_SRV, CLOUD_RTV, CLOUD_SHADOW_RTV, CLOUD_SHADOW_SIZE,
        CLOUD_SHADOW_SRV, CLOUD_SRV, COLOR_COPY_SRV, COLOR_RTV, COLOR_SRV, DEPTH_DSV,
        DETAIL_SLOPES_SRV, GBUFFER_RTV, GBUFFER_SRV, GOD_RAYS_DIVISOR, GOD_RAYS_RTV, GOD_RAYS_SRV,
        LANDFORMS_SRV, SAMPLE_STATE, SHADOW_DSV, SHADOW_SRV, TERRAIN_TEXTURES_SRV, WATER_RTV,
        WATER_SRV,
    },
    scenery,
    targets::Targets,
    RenderMode, Renderer, WIREFRAME_BACKGROUND,
};
use crate::{
    camera::Camera,
    capture::{GpuMark, SceneTimer},
    gpu::*,
    pipeline::{
        SurfacePass, CASCADE_ROOT, CLOUD_SHADOW_ROOT, LANDFORMS_ROOT, PASS_CONSTANT_ROOT,
        TERRAIN_TEXTURES_ROOT, WATER_CLOUDS_ROOT, WATER_SURFACE_ROOT,
    },
    scene::{Animation, Frame, ModelInstance, SceneLight, SHADOW_CASCADES},
    terrain::vista::VistaKind,
    AppResult,
};
use std::slice;
use windows::Win32::{
    Foundation::RECT,
    Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D12::*},
};

impl Renderer {
    pub(super) unsafe fn viewport(&self, width: u32, height: u32) {
        self.list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: width as f32,
            Height: height as f32,
            MaxDepth: 1.0,
            ..Default::default()
        }]);
        self.list.RSSetScissorRects(&[RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        }]);
    }

    unsafe fn shadow_pass(&self, draw: [bool; SHADOW_CASCADES]) {
        let list = &self.list;
        transition(
            list,
            &self.shadow,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
        );
        self.viewport(self.shadow_size, self.shadow_size);
        let layers = SHADOW_CASCADES;
        for cascade in (0..layers).filter(|&cascade| draw[cascade]) {
            let depth = self.dsv.cpu(SHADOW_DSV + cascade);
            list.OMSetRenderTargets(0, None, false, Some(&depth));
            list.ClearDepthStencilView(depth, D3D12_CLEAR_FLAG_DEPTH, SHADOW_DEPTH_CLEAR, 0, &[]);
            list.SetGraphicsRoot32BitConstant(CASCADE_ROOT, cascade as u32, 0);
            self.scene.draw_shadow(list, &self.srv, cascade);
        }
        transition(
            list,
            &self.shadow,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            SAMPLE_STATE,
        );
    }

    unsafe fn cloud_pass(&self, targets: &Targets) {
        let list = &self.list;
        transition(
            list,
            &targets.clouds,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(CLOUD_RTV)), false, None);
        let divisor = self.cloud_quality.resolution_divisor;
        let [width, height] = targets.size;
        self.viewport(width.div_ceil(divisor), height.div_ceil(divisor));
        list.SetGraphicsRootDescriptorTable(TERRAIN_TEXTURES_ROOT, self.srv.gpu(CLOUD_NOISE_SRV));
        // The depth, where the clouds stop when they are seen from above.
        list.SetGraphicsRootDescriptorTable(7, self.srv.gpu(GBUFFER_SRV));
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        list.SetPipelineState(&self.pipes.clouds);
        list.DrawInstanced(3, 1, 0, 0);
        transition(
            list,
            &targets.clouds,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
        self.viewport(width, height);
    }

    unsafe fn cloud_shadow_pass(&self, scenery: &scenery::Landscape) {
        let list = &self.list;
        transition(
            list,
            &self.cloud_shadow,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        self.viewport(CLOUD_SHADOW_SIZE, CLOUD_SHADOW_SIZE);
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(CLOUD_SHADOW_RTV)), false, None);
        list.SetGraphicsRootDescriptorTable(TERRAIN_TEXTURES_ROOT, self.srv.gpu(CLOUD_NOISE_SRV));
        list.SetPipelineState(scenery.cloud_shadow());
        list.SetGraphicsRoot32BitConstant(1, CLOUD_SHADOW_SIZE, 0);
        list.DrawInstanced(3, 1, 0, 0);
        transition(
            list,
            &self.cloud_shadow,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
    }

    /// Marches the air for the beams of sunlight at a fraction of the scene's
    /// size, then lays them over the lit scene.
    unsafe fn god_ray_passes(&self, targets: &Targets) {
        let list = &self.list;
        let [width, height] = targets.size;
        transition(
            list,
            &targets.god_rays,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(GOD_RAYS_RTV)), false, None);
        self.viewport(
            width.div_ceil(GOD_RAYS_DIVISOR),
            height.div_ceil(GOD_RAYS_DIVISOR),
        );
        list.SetPipelineState(&self.pipes.god_rays_march);
        list.DrawInstanced(3, 1, 0, 0);
        transition(
            list,
            &targets.god_rays,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
        self.viewport(width, height);
        list.OMSetRenderTargets(1, Some(&self.rtv.cpu(COLOR_RTV)), false, None);
        list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(GOD_RAYS_SRV));
        list.SetPipelineState(&self.pipes.god_rays);
        list.DrawInstanced(3, 1, 0, 0);
    }

    unsafe fn lighting_pass(&self, targets: &Targets, beams: bool) {
        let list = &self.list;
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
        list.SetPipelineState(&self.pipes.lighting);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        list.DrawInstanced(3, 1, 0, 0);
        if self.scene.scenery.has_water() {
            self.water_pass(targets);
        }
        if beams {
            self.god_ray_passes(targets);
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
    unsafe fn water_surface_pass(&self, targets: &Targets) {
        let list = &self.list;
        transition(
            list,
            &targets.water,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        let water = self.rtv.cpu(WATER_RTV);
        list.ClearRenderTargetView(water, &[0.0; 4], None);
        list.OMSetRenderTargets(1, Some(&water), false, Some(&self.dsv.cpu(DEPTH_DSV)));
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
    unsafe fn water_pass(&self, targets: &Targets) {
        let list = &self.list;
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
        list.SetPipelineState(&self.pipes.water_pass);
        list.DrawInstanced(3, 1, 0, 0);
    }

    unsafe fn scene_pass(
        &self,
        targets: &Targets,
        frame_index: usize,
        mode: RenderMode,
        beams: bool,
        timer: Option<&SceneTimer>,
    ) {
        let list = &self.list;
        transition(
            list,
            &targets.color,
            SAMPLE_STATE,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        self.viewport(targets.size[0], targets.size[1]);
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
        self.scene.draw_surfaces(list, &self.srv, base_pass);
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::SurfacesReady);
        }
        if let Some(grass) = &self.scene.grass {
            grass.draw(list, frame_index, base_pass);
        }
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::GeometryReady);
        }
        if mode != RenderMode::WireframeOnly {
            if self.scene.scenery.has_water() {
                self.water_surface_pass(targets);
            }
            // The clouds and the lighting read the depth; the lighting pass
            // gives it back.
            transition(
                list,
                &targets.depth,
                D3D12_RESOURCE_STATE_DEPTH_WRITE,
                SAMPLE_STATE,
            );
            if self.effects.clouds {
                self.cloud_pass(targets);
            }
        }
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::CloudsReady);
        }
        if mode != RenderMode::WireframeOnly {
            self.lighting_pass(targets, beams);
        }
        if mode != RenderMode::Normal {
            list.OMSetRenderTargets(1, Some(&color), false, Some(&depth));
            self.scene
                .draw_surfaces(list, &self.srv, SurfacePass::Wireframe);
            if let Some(grass) = &self.scene.grass {
                grass.draw(list, frame_index, SurfacePass::Wireframe);
            }
        }
        transition(
            list,
            &targets.color,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            SAMPLE_STATE,
        );
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::SceneReady);
        }
    }

    /// Spreads the bright parts of the scene down a chain of half sizes and
    /// back up, leaving their sum in the first level.
    unsafe fn bloom_pass(&self, targets: &Targets) {
        let list = &self.list;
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
            self.viewport(width, height);
            list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(source));
            list.SetGraphicsRoot32BitConstant(PASS_CONSTANT_ROOT, width | height << 16, 0);
            list.SetPipelineState(pipeline);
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
                0 => COLOR_SRV,
                _ => BLOOM_SRV + level - 1,
            };
            draw(level, source, &self.pipes.bloom_down);
        }
        for level in (0..levels - 1).rev() {
            draw(level, BLOOM_SRV + level + 1, &self.pipes.bloom_up);
        }
        self.viewport(targets.size[0], targets.size[1]);
    }

    /// Records the scene into the scene targets, for `record_output` to tone
    /// map, on the open command list of frame slot `i`. Returns whether the
    /// terrain mesh is still changing or a model is still being loaded.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn record_scene(
        &mut self,
        i: usize,
        camera: &Camera,
        animation: Animation,
        exposure: f32,
        mode: RenderMode,
        fps: [u32; 4],
        lights: &[SceneLight],
        models: &[ModelInstance],
        timer: Option<&SceneTimer>,
    ) -> AppResult<bool> {
        let (levels, _) = self.hdr_levels();
        let slot = &mut self.slots[i];
        let mut frame = Frame::new(
            self.targets.as_ref().unwrap().size,
            camera,
            animation,
            exposure,
            self.output.hdr,
            levels.scene_white,
            levels.peak,
        );
        frame.set_terrain(self.scene.terrain.constants());
        frame.fps_hud = fps;
        frame.cloud_quality = self.cloud_quality;
        frame.god_rays = self.god_rays;
        // The shaders take zero samples to mean that there is nothing to do.
        if !self.effects.clouds {
            frame.cloud_quality.view_steps = 0;
            frame.cloud_quality.light_steps = 0;
            frame.cloud_quality.shadow_steps = 0;
        }
        if !self.effects.god_rays || self.god_rays.intensity <= 0.0 {
            frame.god_rays.samples = 0;
        }
        frame.set_look(self.look);
        self.lights_skipped = if self.effects.lights {
            frame.set_lights(lights)
        } else {
            0
        };
        let drift = self
            .cloud_drift
            .advance(animation.cloud_wind(), &self.clouds);
        frame.set_clouds(&self.clouds, drift);
        let open = self.scene.terrain.map().vista.kind == VistaKind::Water;
        self.scene.scenery.see_water(open, &frame.sight());
        frame.set_water(self.water, self.scene.scenery.has_water(), open);
        frame.configure_scenery(camera, self.shadow_size);
        let shadow_plan = self.far_shadows.plan(&mut frame);
        if let Some(grass) = &self.scene.grass {
            frame.grass[1..].copy_from_slice(&grass.settings.color_scale());
            frame.grass_off = u32::from(!grass.settings.enabled);
        }
        upload(&slot.constants, slice::from_ref(&frame))?;
        let list = &self.list;
        let drawn = &mut self.scene.models;
        if drawn.begin(&self.device, &self.queue, &self.srv, i, models)? {
            self.scenery_shadows_valid = false;
        }
        drawn.prepare(
            &self.device,
            list,
            i,
            &frame,
            self.shadow_size,
            shadow_plan.draw,
        )?;
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::Start);
        }
        let terrain_changed = self.scene.terrain.prepare(
            list,
            slot.constants.GetGPUVirtualAddress(),
            frame.terrain_lod_view(),
            &mut slot.lod_feedback,
        )?;
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::LodReady);
        }
        let scenery = &mut self.scene.scenery;
        let forest_draws_changed =
            scenery.prepare_forest_draws(list, slot.constants.GetGPUVirtualAddress(), &frame);
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::ForestReady);
        }
        // Tree selection and terrain LOD both affect shadow casters.
        if forest_draws_changed || terrain_changed || shadow_plan.behind {
            self.scenery_shadows_valid = false;
        }
        if terrain_changed {
            scenery.anchor_trees(
                list,
                slot.constants.GetGPUVirtualAddress(),
                &self.scene.terrain,
            );
        }
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::TerrainReady);
        }
        if let Some(grass) = &mut self.scene.grass {
            grass.prepare(
                &self.device,
                list,
                i,
                slot.constants.GetGPUVirtualAddress(),
                &self.scene.terrain,
            )?;
        }
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::GrassReady);
        }
        list.SetGraphicsRootSignature(&self.pipes.root);
        list.SetDescriptorHeaps(&[Some(self.srv.heap.clone())]);
        list.SetGraphicsRootConstantBufferView(0, slot.constants.GetGPUVirtualAddress());
        list.SetGraphicsRoot32BitConstant(CASCADE_ROOT, 0, 0);
        list.SetGraphicsRootDescriptorTable(
            crate::pipeline::DETAIL_SLOPES_ROOT,
            self.srv.gpu(DETAIL_SLOPES_SRV),
        );
        list.SetGraphicsRootDescriptorTable(LANDFORMS_ROOT, self.srv.gpu(LANDFORMS_SRV));
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        let targets = self.targets.as_ref().unwrap();
        if mode == RenderMode::WireframeOnly || frame.sun[1] <= 0.0 {
            // No cascade is drawn, so the held matrices match nothing.
            self.far_shadows.redraw();
        }
        if mode != RenderMode::WireframeOnly && frame.sun[1] > 0.0 {
            if !self.scenery_shadows_valid {
                self.shadow_pass(shadow_plan.draw);
                self.scenery_shadows_valid = true;
            }
            // Down to the horizon: the glitter on the water goes by it too.
            if frame.cloud_quality.shadow_steps > 0 {
                self.cloud_shadow_pass(&self.scene.scenery);
            }
        }
        list.SetGraphicsRootDescriptorTable(CLOUD_SHADOW_ROOT, self.srv.gpu(CLOUD_SHADOW_SRV));
        if let Some(timer) = timer {
            timer.mark(list, GpuMark::ShadowsReady);
        }
        // Below the horizon, the Sun draws no beams.
        let beams = frame.god_rays.samples > 0 && frame.sun[1] > 0.015;
        self.scene_pass(targets, i, mode, beams, timer);
        let bloom = self.look.bloom > 0.0 && mode != RenderMode::WireframeOnly;
        if bloom {
            self.bloom_pass(targets);
        }
        // The output adds the levels that it is told of.
        let levels = if bloom { targets.bloom_sizes.len() } else { 0 };
        list.SetGraphicsRoot32BitConstant(PASS_CONSTANT_ROOT, levels as u32, 0);
        Ok(terrain_changed || self.scene.models.loading())
    }

    /// Tone maps the recorded scene into a target of its size, in the format of
    /// the swap chain.
    pub(super) unsafe fn record_output(&self, target: D3D12_CPU_DESCRIPTOR_HANDLE) {
        let list = &self.list;
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.SetPipelineState(if self.output.hdr {
            &self.pipes.hdr
        } else {
            &self.pipes.sdr
        });
        list.SetGraphicsRootDescriptorTable(2, self.srv.gpu(COLOR_SRV));
        list.SetGraphicsRootDescriptorTable(WATER_SURFACE_ROOT, self.srv.gpu(BLOOM_SRV));
        list.DrawInstanced(3, 1, 0, 0);
    }
}
