#include "terrain_surface.hlsli"
#include "gbuffer.hlsli"
#include "aerial.hlsli"
#include "geology.hlsli"

cbuffer TerrainPass : register(b1) { uint projectionPass; }

// A patch of the quadtree: its column and its row among the patches of its level, 10
// bits each, its level, 4 bits, then which of its sides meet a coarser patch: the
// left, the right, the near and the far one. `Lod::pack` in quadtree.rs writes it.
StructuredBuffer<uint> terrainPatches : register(t7);

struct TerrainVertex {
    float4 position : SV_Position;
    float3 world : WORLD;
};

struct TerrainOutput {
    TerrainVertex vertex;
    float2 inside : SV_ClipDistance; // Cuts what the quadtree has past the edge of the map.
};

TerrainOutput terrain_vs(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {
    uint packed = terrainPatches[instance];
    uint level = (packed >> 20) & 15;
    int2 place = int2(vertex % (PATCH_CELLS + 1), vertex / (PATCH_CELLS + 1));
    bool4 coarser = (packed >> uint4(24, 25, 26, 27)) & 1;
    // Along a coarser patch, use only the vertices that it has too.
    if ((place.x == 0 && coarser.x) || (place.x == int(PATCH_CELLS) && coarser.y)) place.y &= ~1;
    if ((place.y == 0 && coarser.z) || (place.y == int(PATCH_CELLS) && coarser.w)) place.x &= ~1;
    int2 p = (int2(packed & 1023, (packed >> 10) & 1023) * int(PATCH_CELLS) + place) << level;
    float2 xz = samplePosition(p);
    float3 world = float3(xz.x, drawnHeight(p, level), xz.y);
    TerrainOutput output;
    output.vertex.world = world;
    output.vertex.position = projectionPass == 1 ? mul(lightProjection[shadowSlice], float4(world, 1))
                                                : projectView(world);
    output.inside = 0.5 * terrainGrid.x * terrainParams.x - xz;
    return output;
}

float3 sampleTile(uint layer, float2 uv, float2 dx, float2 dy) {
    // Give adjacent variants different orientations without changing a tile's projection as it blends.
    const float2x2 rotation = float2x2(0.8, -0.6, 0.6, 0.8);
    if ((layer & 1) != 0) {
        uv = mul(rotation, uv) + float2(0.37, 0.71);
        dx = mul(rotation, dx);
        dy = mul(rotation, dy);
    }
    return terrainTiles.SampleGrad(terrainSampler, float3(uv, layer), dx, dy).rgb;
}

float3 sampleFamily(uint firstLayer, float selector, float repeatMeters, float2 xz, float2 dx, float2 dy) {
    float blend = saturate(selector) * 3;
    uint variant = min(uint(blend), 2u);
    float t = smoothstep(0.0, 1.0, blend - variant);
    float2 uv = xz / repeatMeters;
    return lerp(sampleTile(firstLayer + variant, uv, dx / repeatMeters, dy / repeatMeters),
                sampleTile(firstLayer + variant + 1, uv, dx / repeatMeters, dy / repeatMeters), t);
}

// The ground at a place of the world, with a unit normal: its materials, their relief
// and their colour. A pixel shader calls it outside any branch, as it takes the
// derivatives of `world`.
GBuffer terrainSurface(float3 world, float3 n) {
    float2 xz = world.xz;
    // Calculate gradients before any material branches so mips stay stable at boundaries.
    float2 dx = ddx(xz), dy = ddy(xz);
    float footprint = max(length(dx), length(dy));
    TerrainMaterials material = terrainMaterials(world, n, footprint);
    float dry = dryGround(world.y);

    float3 base = 0;
    if (material.organic > 0.0) {
        float variation = filteredMottling(xz * 0.069 + float2(75, 29), footprint * 0.069);
        float litter = 1.45 * variation + 0.45 * (1.0 - material.moisture) - 0.25;
        base += material.organic * sampleFamily(4, litter, 1.7, xz, dx, dy);
    }
    if (material.mineral > 0.0) {
        float variation = filteredMottling(xz * 0.058 + float2(34, 12), footprint * 0.058);
        float gravel = 1.4 * variation + 0.42 * material.slope - 0.24;
        // Under the water, the sand and the gravel only: not the compacted earth.
        gravel = lerp(lerp(0.34, 1.0, saturate(gravel)), gravel, dry);
        base += material.mineral * sampleFamily(8, gravel, 1.35, xz, dx, dy);
    }
    if (material.rock > 0.0) {
        float variation = filteredMottling(xz * 0.034 + float2(8, 56), footprint * 0.034);
        // Under the water, the limestone and the shale only: not the lichen.
        float stone = 1.5 * variation - 0.25;
        stone = lerp(min(stone, 0.30), stone, dry);
        base += material.rock * sampleFamily(12, stone, 3.6, xz, dx, dy);
    }

    // Retain broad color variation past the distance where the texture mips average out.
    float broadVariation = lerp(0.78, 1.12, filteredMottling(xz * 0.007 + 7, footprint * 0.007));
    base *= broadVariation;
    if (material.meadow > 0.0) {
        float variation = meadowVariation(xz, footprint);
        float dry = 0.55 * (1.0 - material.moisture) + 1.3 * variation - 0.30;
        float3 meadow = sampleFamily(0, dry, 2.0, xz, dx, dy);
        // Give the surface the same meadow palette as the blades as their coverage thins.
        float distanceBlend = smoothstep(8.0, 38.0, distance(camera.xyz, world));
        // This blend stands for the blades at a distance, and goes with them.
        float canopy = grassOff != 0 ? 0 : meadowCoverage(material);
        float3 canopyColor = meadowCanopyColor(variation);
        float3 meadowBase = lerp(meadow, canopyColor, 0.58 * distanceBlend * canopy) * broadVariation;
        base += material.meadow * tintMeadow(meadowBase, grassParams.yzw);
    }
    float roughness = dot(float4(material.meadow, material.organic, material.mineral, material.rock),
                          float4(0.97, 0.98, 0.94, 0.91));
    // Distant slopes resolve into forest floor and broad rock faces as the
    // individual tile variations become too small to distinguish.
    float range = distance(camera.xyz, world);
    base = lerp(base, distantHillside(world, n, footprint), 0.94 * smoothstep(140, 750, range));
    GeologySurface geology = geologySurface(world, n, base, roughness, material.rock);
    return materialSample(geology.color, geology.normal, 0, geology.roughness, MATERIAL_MATTE_GROUND);
}

GBuffer terrain_ps(TerrainVertex input) {
    float2 uv = input.world.xz * mapExtent.x + 0.5;
    float3 n = normalize(unpackGroundNormal(terrainNormals.Sample(landformSampler, uv)));
    return terrainSurface(input.world, n);
}
