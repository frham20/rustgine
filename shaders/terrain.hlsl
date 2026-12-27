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

// The ground at a place of the world, with a unit normal: its materials, their relief
// and their colour. A pixel shader calls it outside any branch, as it takes the
// derivatives of `world`.
GBuffer terrainSurface(float3 world, float3 n) {
    float footprint = max(length(ddx(world.xz)), length(ddy(world.xz)));
    float range = distance(camera.xyz, world);
    GeologySurface ground = groundSurfaceAt(world, n, distantHillside(world, n, footprint),
                                            0.94 * smoothstep(140, 750, range), true);
    return materialSample(ground.color, ground.normal, 0, ground.roughness, MATERIAL_MATTE_GROUND);
}

GBuffer terrain_ps(TerrainVertex input) {
    float2 uv = input.world.xz * mapExtent.x + 0.5;
    float3 n = normalize(unpackGroundNormal(terrainNormals.Sample(landformSampler, uv)));
    return terrainSurface(input.world, n);
}
