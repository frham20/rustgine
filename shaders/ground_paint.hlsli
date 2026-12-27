// The layers of the ground as the constants of the frame hold them, and where the brush
// painted them over the ground: a layer and how much of the ground it covers for each
// texel of a square over the map, as `src/terrain/paint.rs` keeps them.
#pragma once
#include "terrain_materials.hlsli"

Texture2D<uint2> groundPaintMap : register(t80);

// The looks, as `GroundConstants` of `src/scene.rs` numbers them: those of the program,
// then a plain colour and a material.
static const uint LOOK_MEADOW = 0;
static const uint LOOK_FOREST_FLOOR = 1;
static const uint LOOK_EARTH = 2;
static const uint LOOK_ROCK = 3;
static const uint LOOK_SCREE = 4;
static const uint LOOK_SNOW = 5;

// The layers, each at its slot, whatever its place in the stack.
static const uint GROUND_LAYERS = 16;
static const uint GROUND_VECTORS = 6;

float4 layerData(uint slot, uint at) { return groundLayers[GROUND_VECTORS * slot + at]; }
uint layerLook(uint slot) { return uint(layerData(slot, 5).w); }
bool layerGrass(uint slot) { return (groundGrass >> slot) & 1; }

// The biomes of the layers, whose grass each has its own.
static const uint MAX_BIOMES = 8;
static const uint NO_BIOME = 15;
uint layerBiome(uint slot) {
    uint bits = slot < 8 ? groundBiomesLow : groundBiomesHigh;
    return (bits >> (4 * (slot % 8))) & 15;
}
// The linear scale of the colour of the grass of a layer.
float3 layerGrassColor(uint slot) {
    uint biome = layerBiome(slot);
    return biome == NO_BIOME ? float3(1, 1, 1) : grassBiomes[2 * biome].rgb;
}

struct GroundPaint {
    float coverage; // The share of the ground that is painted, by any layer,
    uint4 slots;    // the layers under the pixel, and
    float4 weights; // the share of each.
};

// The paint at a place of the map, seen with `footprint` metres to a pixel.
GroundPaint groundPaintAt(float2 xz, float footprint) {
    GroundPaint paint = (GroundPaint)0;
    [branch] if (groundPaintSide == 0) return paint;
    float side = terrainGrid.x * terrainParams.x;
    float2 uv = xz / side + 0.5;
    if (any(uv < 0) || any(uv > 1)) return paint;
    // A coarser mip once a pixel covers several texels, so that painted edges do not sparkle.
    float texels = footprint * groundPaintSide / side;
    uint level = min(uint(log2(max(texels, 1))), firstbithigh(groundPaintSide));
    int size = max(groundPaintSide >> level, 1u);
    float2 place = uv * size - 0.5;
    int2 first = int2(floor(place));
    float2 f = place - first;
    [unroll] for (uint i = 0; i < 4; ++i) {
        int2 corner = int2(i & 1, i >> 1);
        uint2 texel = groundPaintMap.Load(int3(clamp(first + corner, 0, size - 1), level));
        float2 share = float2(corner.x ? f.x : 1 - f.x, corner.y ? f.y : 1 - f.y);
        float weight = share.x * share.y * texel.y / 255.0;
        if (weight <= 0) continue;
        paint.coverage += weight;
        // The first place that holds this layer, or that holds none yet.
        bool placed = false;
        [unroll] for (uint k = 0; k < 4; ++k) {
            if (!placed && (paint.weights[k] == 0 || paint.slots[k] == texel.x)) {
                paint.slots[k] = texel.x;
                paint.weights[k] += weight;
                placed = true;
            }
        }
    }
    return paint;
}
