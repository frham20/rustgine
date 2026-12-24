// The ground around the road, which its shoulders go into.
#include "terrain.hlsl"

// `RoadVertex` of src/roads/mesh.rs.
struct Vertex {
    float3 p : POSITION;
    float3 n : NORMAL;
    // How far inside the edge of the deck it is, in metres, or on the shoulder minus the share of
    // it that lies between. Then how much of the surface is gravel, and how much is dirt.
    float3 surface : TEXCOORD;
    uint section : SECTION;
};

// `LiftSection` of src/roads/mesh.rs.
struct Section {
    float3 middle;
    float share;
    float2 across;
    uint2 pad;
};
StructuredBuffer<Section> sections : register(t2);

struct RoadPixel {
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float3 surface : TEXCOORD;
};

// The ground of the distance is simplified and can stand over the deck, or leave it in the
// air. A road is lifted over it a whole section at a time, so that it never leans, and its
// sides go down into it.

// How far over the drawn ground a lifted deck is. Under the exact ground there is at least
// `CLEAR_M` of carve.rs, which is more, so nothing is lifted there.
static const float OVER_GROUND = 0.04;
// How far the lower edge of the sides is under the drawn ground.
static const float INTO_GROUND = 0.3;

// Whether the ground is drawn from all its samples up to `reach` metres around a place.
bool groundIsExact(float2 xz, float reach) {
    float away = max(distance(xz, camera.xz), terrainLod.y) + reach + 2 * terrainParams.x;
    return away < MORPH_START * levelReach(0);
}

// The least height that brings one section over the ground.
float sectionLift(Section s) {
    if (groundIsExact(s.middle.xz, length(s.across))) return 0;
    float ground = -1e9;
    for (int i = -2; i <= 2; ++i) ground = max(ground, groundHeight(s.middle.xz + 0.5 * i * s.across));
    return max(0, ground + OVER_GROUND - s.middle.y);
}

float roadLift(Section s) {
    // Exactly the same for the intersection and for the ends of the roads that touch it.
    float own = s.share < 1 ? sectionLift(s) : 0;
    if (s.share <= 0) return own;
    float pad = 0;
    for (uint i = 0; i < s.pad.y; ++i) pad = max(pad, sectionLift(sections[s.pad.x + i]));
    return max(own, s.share * pad);
}

float4 projectRoad(Vertex v) {
    float3 world = v.p;
    world.y += roadLift(sections[v.section]);
    bool side = v.surface.x < -1.25;
    if (side && !groundIsExact(world.xz, 0)) world.y = min(world.y, groundHeight(world.xz) - INTO_GROUND);
    return projectView(world);
}

RoadPixel road_vs(Vertex v) {
    RoadPixel o;
    o.position = projectRoad(v);
    o.world = v.p;
    o.normal = v.n;
    o.surface = v.surface;
    return o;
}

// The colour of a tile of the ground, and how light each place is beside the whole.
float4 roadTile(uint layer, float repeat, float2 xz, float2 dx, float2 dy) {
    const float3 luma = float3(0.2126, 0.7152, 0.0722);
    float3 color = terrainTiles.SampleGrad(terrainSampler, float3(xz / repeat, layer), dx / repeat, dy / repeat).rgb;
    float3 mean = terrainTiles.SampleLevel(terrainSampler, float3(0.5, 0.5, layer), 9).rgb;
    return float4(color, dot(color, luma) / max(dot(mean, luma), 0.001));
}

GBuffer road_ps(RoadPixel input) {
    float3 n = normalize(input.normal);
    float2 xz = input.world.xz;
    float2 dx = ddx(xz), dy = ddy(xz);
    float footprint = max(length(dx), length(dy));
    float inside = input.surface.x;
    float gravelShare = saturate(input.surface.y), dirtShare = saturate(input.surface.z);
    float broad = filteredMottling(xz * 0.11 + 31, footprint * 0.11);
    float ragged = filteredMottling(xz * 1.7 + 5, footprint * 1.7) - 0.5;
    float fine = filteredMottling(xz * 6.3, footprint * 6.3) - 0.5;

    // Where the wheels run: one track along each edge.
    float track = smoothstep(0.5, 1.0, inside) * (1 - smoothstep(1.5, 2.1, inside));

    float4 grit = roadTile(9, 0.9, xz, dx, dy);
    float3 asphalt = float3(0.066, 0.066, 0.069) * lerp(0.55, 1.45, saturate(0.5 * grit.w));
    asphalt *= lerp(0.86, 1.12, broad) * lerp(1, 1.12, track);

    float4 stones = roadTile(11, 1.5, xz, dx, dy);
    float4 earth = roadTile(8, 1.9, xz, dx, dy);
    float3 gravel = stones.rgb * lerp(0.95, 1.25, broad);
    gravel = lerp(gravel, 0.9 * earth.rgb, 0.45 * track);
    float3 dirt = earth.rgb * lerp(0.75, 1.1, broad) * lerp(1, 0.8, track);

    // The surfaces go into each other along a ragged line.
    float mixed = 0.5 * ragged + 0.3 * fine;
    float loose = smoothstep(0.4, 0.6, gravelShare + dirtShare + mixed);
    float soil = smoothstep(0.4, 0.6, dirtShare / max(gravelShare + dirtShare, 0.001) + mixed);
    float3 deck = lerp(asphalt, lerp(gravel, dirt, soil), loose);
    float roughness = lerp(0.82, 0.94, loose);

    // The deck crumbles into the shoulder, and the shoulder goes into the ground around it.
    float edge = inside + 0.22 * ragged + 0.12 * fine;
    float shoulder = 1 - smoothstep(-0.1, 0.06, edge);
    float3 side = lerp(gravel * 0.9, dirt, dirtShare);
    float3 color = lerp(deck, side, shoulder);
    roughness = lerp(roughness, 0.95, shoulder);
    GBuffer ground = terrainSurface(input.world, n);
    float natural = 1 - smoothstep(-0.95, -0.35, inside + 0.5 * ragged + 0.35 * fine);
    color = lerp(color, ground.albedoMetal.rgb, natural);
    roughness = lerp(roughness, ground.normalRoughMaterial.z, natural);
    float3 normal = normalize(lerp(n, unpackNormal(ground.normalRoughMaterial.xy), natural));
    bool hard = loose + shoulder + natural < 0.5;
    return materialSample(color, normal, 0, roughness, hard ? MATERIAL_STANDARD : MATERIAL_MATTE_GROUND);
}
