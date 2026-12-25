// Where the brush painted layers over the ground: a layer and how much of the ground it
// covers for each texel of a square over the map, as `src/terrain/paint.rs` keeps them.
#pragma once
#include "terrain_materials.hlsli"

Texture2D<uint2> groundPaintMap : register(t80);

// The layers of the ground by their places, as `src/terrain/ground.rs` has them.
static const uint LAYER_MEADOW = 0;
static const uint LAYER_FOREST_FLOOR = 1;
static const uint LAYER_EARTH = 2;
static const uint LAYER_ROCK = 3;
static const uint LAYER_SCREE = 4;
static const uint LAYER_SNOW = 5;
static const uint AUTOMATIC_LAYERS = 6;

bool layerOwn(uint layer) { return (groundOwn >> layer) & 1; }
bool layerGrass(uint layer) { return (groundGrass >> layer) & 1; }

struct GroundPaint {
    float coverage;  // The share of the ground that is painted, by any layer:
    float4 families; // meadow, forest floor, earth and rock,
    float2 deposits; // scree and snow,
    float extra;     // and the paint layers together.
    float grass;     // The share that is painted with a layer that grass grows on.
    uint4 layers;    // The paint layers under the pixel, and
    float4 weights;  // the share of each.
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
        uint layer = texel.x;
        paint.coverage += weight;
        if (layerGrass(layer)) paint.grass += weight;
        if (layer < LAYER_SCREE) {
            paint.families[layer] += weight;
        } else if (layer < AUTOMATIC_LAYERS) {
            paint.deposits[layer - LAYER_SCREE] += weight;
        } else {
            paint.extra += weight;
            // The first place that holds this layer, or that holds none yet.
            bool placed = false;
            [unroll] for (uint k = 0; k < 4; ++k) {
                if (!placed && (paint.weights[k] == 0 || paint.layers[k] == layer)) {
                    paint.layers[k] = layer;
                    paint.weights[k] += weight;
                    placed = true;
                }
            }
        }
    }
    return paint;
}

// The share of the ground that grass grows on: `placed` as the ground has it, then
// what the paint covers it with.
float grassCoverage(float placed, GroundPaint paint, float y) {
    float own = layerGrass(LAYER_MEADOW) ? placed : 0;
    return own * (1 - paint.coverage) + paint.grass * dryGround(y);
}
