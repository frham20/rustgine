// The water above the water level, lakes and rivers, drawn by the patches of the
// quadtree of the ground: the same vertices, levels and slide, at the height of the
// water. It meets the ground on the triangles that the ground is made of.
#include "terrain_surface.hlsli"

// The level and the kind of each vertex of the squares that hold water, as
// `Patches` in terrain/water/patches.rs lays them out.
StructuredBuffer<float2> waterVertices : register(t2);
// The patches to draw: each as `terrainPatches` in terrain.hlsl, then where its
// vertices start.
StructuredBuffer<uint2> waterPatches : register(t7);

// As in scenery.hlsl, whose `lake_ps` shades this surface.
struct Surface {
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float3 base : COLOR;
};

// The level of a vertex that no water comes near is under this.
static const float NO_WATER = -1e30;

float2 waterVertex(uint first, int2 place) {
    return waterVertices[first + place.y * (PATCH_CELLS + 1) + place.x];
}

Surface inland_vs(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {
    uint2 patch = waterPatches[instance];
    uint level = (patch.x >> 20) & 15;
    int2 place = int2(vertex % (PATCH_CELLS + 1), vertex / (PATCH_CELLS + 1));
    bool4 coarser = (patch.x >> uint4(24, 25, 26, 27)) & 1;
    // As `terrain_vs`.
    if ((place.x == 0 && coarser.x) || (place.x == int(PATCH_CELLS) && coarser.y)) place.y &= ~1;
    if ((place.y == 0 && coarser.z) || (place.y == int(PATCH_CELLS) && coarser.w)) place.x &= ~1;
    int2 p = (int2(patch.x & 1023, (patch.x >> 10) & 1023) * int(PATCH_CELLS) + place) << level;
    float2 xz = samplePosition(p);
    float2 own = waterVertex(patch.y, place);
    float height = own.x;
    // The slide of `drawnHeight`, between two vertices that the next level keeps.
    int2 odd = place & 1;
    if (level < terrainGrid.y && any(odd != 0)) {
        float away = max(distance(xz, camera.xz), terrainLod.y);
        float slide = saturate((away / levelReach(level) - MORPH_START) / (1 - MORPH_START));
        float a = waterVertex(patch.y, place - odd).x, b = waterVertex(patch.y, place + odd).x;
        if (a > NO_WATER && b > NO_WATER) height = lerp(height, 0.5 * (a + b), slide);
    }
    Surface o;
    o.world = float3(xz.x, height, xz.y);
    o.normal = float3(0, 1, 0);
    o.base = float3(0, own.y, 0);
    // A vertex without water drops its triangles: none of them has a wet corner.
    o.position = own.x > NO_WATER ? projectView(o.world) : asfloat(uint4(0x7fc00000, 0x7fc00000, 0x7fc00000, 0x7fc00000));
    return o;
}
