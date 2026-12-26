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
    return terrainTiles.SampleGrad(terrainSampler, float3(uv, layer), dx * textureDetail.x, dy * textureDetail.x).rgb;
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
    GroundPaint paint = groundPaintAt(xz, footprint);
    // The blades grow where the ground places them, then where it is painted.
    float grass = grassCoverage(meadowCoverage(material), paint, world.y);
    GroundCover ground = (GroundCover)0;
    ground.keep = 1;
    // The share of what is left to the ground that the paint placed, by automatic layers.
    float paintedShare = 0;
    [branch] if (paint.coverage > 0) {
        // The paint layers go over the rest at the end: what is under them shares the whole
        // of the ground.
        float under = 1.0 / max(1 - paint.extra, 1e-3);
        ground.keep = saturate((1 - paint.coverage) * under);
        float4 painted = paint.families * under;
        ground.deposits = paint.deposits * under;
        material.meadow = material.meadow * ground.keep + painted.x;
        material.organic = material.organic * ground.keep + painted.y;
        material.mineral = material.mineral * ground.keep + painted.z;
        material.rock = material.rock * ground.keep + painted.w;
        paintedShare = saturate(dot(painted, 1.0.xxxx) + dot(ground.deposits, 1.0.xx));
    }
    float dry = dryGround(world.y);
    bool ownMeadow = layerOwn(LAYER_MEADOW), ownFloor = layerOwn(LAYER_FOREST_FLOOR);
    bool ownEarth = layerOwn(LAYER_EARTH), ownRock = layerOwn(LAYER_ROCK);
    // What was painted as scree or snow lies over the rest (geologySurface), and the
    // materials under it make up the whole of what they give, not their share alone:
    // or a half-painted place would be darker than both.
    float laid = max(1 - ground.deposits.x - ground.deposits.y, 1e-3);
    // A rock of the map's own is laid by the geology, over all of its share.
    float others = ownRock ? max(laid - material.rock, 1e-3) : laid;

    // The layers that keep the look of the program, then those that wear their own.
    float3 base = 0, own = 0;
    float ownShare = 0, ownRoughness = 0;
    if (material.organic > 0.0) {
        [branch] if (ownFloor) {
            LayerSample floorLayer = layerFlat(LAYER_FOREST_FLOOR, xz, dx, dy);
            own += material.organic * floorLayer.color;
            ownRoughness += material.organic * floorLayer.roughness;
            ground.gradient += material.organic * floorLayer.gradient;
            ownShare += material.organic;
        } else {
            float variation = filteredMottling(xz * 0.069 + float2(75, 29), footprint * 0.069);
            float litter = 1.45 * variation + 0.45 * (1.0 - material.moisture) - 0.25;
            base += material.organic * sampleFamily(4, litter, 1.7, xz, dx, dy);
        }
    }
    if (material.mineral > 0.0) {
        [branch] if (ownEarth) {
            LayerSample earth = layerFlat(LAYER_EARTH, xz, dx, dy);
            own += material.mineral * earth.color;
            ownRoughness += material.mineral * earth.roughness;
            ground.gradient += material.mineral * earth.gradient;
            ownShare += material.mineral;
        } else {
            float variation = filteredMottling(xz * 0.058 + float2(34, 12), footprint * 0.058);
            float gravel = 1.4 * variation + 0.42 * material.slope - 0.24;
            // Under the water, the sand and the gravel only: not the compacted earth.
            gravel = lerp(lerp(0.34, 1.0, saturate(gravel)), gravel, dry);
            base += material.mineral * sampleFamily(8, gravel, 1.35, xz, dx, dy);
        }
    }
    if (material.rock > 0.0 && !ownRock) {
        float variation = filteredMottling(xz * 0.034 + float2(8, 56), footprint * 0.034);
        // Under the water, the limestone and the shale only: not the lichen.
        float stone = 1.5 * variation - 0.25;
        stone = lerp(min(stone, 0.30), stone, dry);
        base += material.rock * sampleFamily(12, stone, 3.6, xz, dx, dy);
    }

    // Retain broad color variation past the distance where the texture mips average out.
    float broadVariation = lerp(0.78, 1.12, filteredMottling(xz * 0.007 + 7, footprint * 0.007));
    base *= broadVariation;
    own *= broadVariation;
    if (material.meadow > 0.0) {
        float variation = meadowVariation(xz, footprint);
        float3 meadow;
        LayerSample grown = (LayerSample)0;
        [branch] if (ownMeadow) {
            grown = layerFlat(LAYER_MEADOW, xz, dx, dy);
            meadow = grown.color;
        } else {
            float dry = 0.55 * (1.0 - material.moisture) + 1.3 * variation - 0.30;
            meadow = sampleFamily(0, dry, 2.0, xz, dx, dy);
        }
        // Give the surface the same meadow palette as the blades as their coverage thins.
        float distanceBlend = smoothstep(8.0, 38.0, distance(camera.xyz, world));
        // This blend stands for the blades at a distance, and goes with them.
        float canopy = grassOff != 0 ? 0 : grass;
        float3 canopyColor = meadowCanopyColor(variation);
        float3 meadowBase = lerp(meadow, canopyColor, 0.58 * distanceBlend * canopy) * broadVariation;
        float3 tinted = material.meadow * tintMeadow(meadowBase, grassParams.yzw);
        if (ownMeadow) {
            own += tinted;
            ownRoughness += material.meadow * grown.roughness;
            ground.gradient += material.meadow * grown.gradient;
            ownShare += material.meadow;
        } else {
            base += tinted;
        }
    }
    float4 builtIn = float4(ownMeadow ? 0 : material.meadow, ownFloor ? 0 : material.organic,
                            ownEarth ? 0 : material.mineral, ownRock ? 0 : material.rock);
    float roughness = dot(builtIn, float4(0.97, 0.98, 0.94, 0.91)) + ownRoughness;
    // Distant slopes resolve into forest floor and broad rock faces as the
    // individual tile variations become too small to distinguish. What the map chose
    // or painted keeps its own look, which the mips of its pictures average.
    float range = distance(camera.xyz, world);
    float chosenShare = ownShare + (ownRock ? material.rock : 0);
    base = lerp(base, distantHillside(world, n, footprint) * saturate(laid - chosenShare),
                0.94 * smoothstep(140, 750, range) * (1 - paintedShare));
    ground.color = (base + own) / others;
    ground.roughness = roughness / others;
    ground.gradient /= others;
    ground.rock = material.rock / laid;
    GeologySurface geology = geologySurface(world, n, ground, paint);
    return materialSample(geology.color, geology.normal, 0, geology.roughness, MATERIAL_MATTE_GROUND);
}

GBuffer terrain_ps(TerrainVertex input) {
    float2 uv = input.world.xz * mapExtent.x + 0.5;
    float3 n = normalize(unpackGroundNormal(terrainNormals.Sample(landformSampler, uv)));
    return terrainSurface(input.world, n);
}
