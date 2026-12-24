// The ground as it is drawn, for any stage of any shader that draws or places
// something on it. Bindings: the frame constants (b0) and the table of the two
// textures below, t3 and t4, which `TERRAIN_SURFACE_ROOT` binds for the graphics
// pipelines. `groundSurface` also takes the sampler s3 of their root signature.
#pragma once
#include "lighting.hlsli"
#include "terrain_materials.hlsli"

// The height of every sample of the map, and the horizontal part of the unit normal
// of every cell, averaged down its mips.
Texture2D<float> terrainHeights : register(t3);
Texture2D<float2> terrainNormals : register(t4);

// Quads along each side of a patch of the quadtree, as `PATCH_CELLS` in quadtree.rs.
static const uint PATCH_CELLS = 32;
// The share of the reach of a level where its heights start to turn into those of
// the next one, as `MORPH_START` in quadtree.rs.
static const float MORPH_START = 0.7;

// The quadtree covers a square that may be larger than the map. Past the edge, the
// last heights go on, and the drawing is clipped.
float sampleHeight(int2 p) {
    return terrainHeights.Load(int3(clamp(p, 0, int(terrainGrid.x)), 0));
}

float2 samplePosition(int2 p) { return (float2(p) - 0.5 * terrainGrid.x) * terrainParams.x; }

float2 gridPlace(float2 xz) { return xz / terrainParams.x + 0.5 * terrainGrid.x; }

// The distance up to which patches of a level are drawn.
float levelReach(uint level) { return terrainLod.x * float(1u << level); }

// The height of a sample as a patch of `level` draws it. The sample must be a vertex
// of the level. With the distance, those that the next level leaves out slide onto
// its triangles: the middle of an edge, or of the diagonal, between two that it keeps.
float drawnHeight(int2 p, uint level) {
    float own = sampleHeight(p);
    int2 odd = (p >> level) & 1;
    if (level >= terrainGrid.y || all(odd == 0)) return own;
    float away = max(distance(samplePosition(p), camera.xz), terrainLod.y);
    float slide = saturate((away / levelReach(level) - MORPH_START) / (1 - MORPH_START));
    if (slide <= 0) return own;
    int2 side = odd << level;
    return lerp(own, 0.5 * (sampleHeight(p - side) + sampleHeight(p + side)), slide);
}

// The level of the patch that covers a place, as `Lod::splits` decides in quadtree.rs.
uint groundLevel(float2 xz) {
    float2 p = clamp(gridPlace(xz), 0, float(terrainGrid.x));
    for (uint level = terrainGrid.y; level > 0; --level) {
        float cells = float(PATCH_CELLS << level);
        float2 lo = (floor(p / cells) * cells - 0.5 * terrainGrid.x) * terrainParams.x;
        float2 hi = lo + cells * terrainParams.x;
        float2 away = max(max(lo - camera.xz, camera.xz - hi), 0);
        if (max(length(away), terrainLod.y) >= levelReach(level - 1)) return level;
    }
    return 0;
}

// The height of the triangle that is drawn at a place of the map.
float groundHeight(float2 xz) {
    uint level = groundLevel(xz);
    float2 p = clamp(gridPlace(xz), 0, float(terrainGrid.x)) / float(1u << level);
    int2 cell = int2(p);
    float2 t = p - cell;
    // Every quad is cut from its first corner to the opposite one.
    int2 corner = t.x > t.y ? int2(1, 0) : int2(0, 1);
    float a = drawnHeight(cell << level, level);
    float b = drawnHeight((cell + corner) << level, level);
    float c = drawnHeight((cell + 1) << level, level);
    return a + max(t.x, t.y) * (b - a) + min(t.x, t.y) * (c - b);
}

float3 unpackGroundNormal(float2 xz) { return float3(xz.x, sqrt(max(1 - dot(xz, xz), 1e-4)), xz.y); }

// The drawn height at a place, then the unit normal of the ground there. The normal
// comes from the finest samples and does not depend on the level.
float4 groundSurface(float2 xz) {
    float2 n = terrainNormals.SampleLevel(landformSampler, xz * mapExtent.x + 0.5, 0);
    return float4(groundHeight(xz), unpackGroundNormal(n));
}
