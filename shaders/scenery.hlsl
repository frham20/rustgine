#include "lighting.hlsli"
#include "gbuffer.hlsli"
#include "terrain_materials.hlsli"
#include "aerial.hlsli"
#include "geology.hlsli"

struct Vertex { float3 p : POSITION; float3 n : NORMAL; };
// The vertex of a tree of the forest. A needle card has the coordinates that cut it out of the
// picture of a spray; every other vertex has a negative `uv` and a colour of its own.
struct TreeVertex { float3 p : POSITION; float3 n : NORMAL; float2 uv : TEXCOORD; float occlusion : OCCLUSION; float3 color : COLOR; };
struct Surface {
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float3 base : COLOR;
    // The place on a card of needles, negative elsewhere.
    float2 uv : TEXCOORD;
};

// The albedo and the coverage of a spray of needles.
Texture2D<float4> needleCards : register(t20);
// The tree seen from the side: the picture of its crossed cards.
Texture2D<float4> billboardCards : register(t21);
static const float NEEDLE_COVERAGE = 0.5;

cbuffer SceneryDraw : register(b1) { uint drawFlags; } // Low bits: camera, shadow. Higher bits: level of detail, 0 for the mesh.
StructuredBuffer<float4> trees : register(t2);
// The trees to draw: where the list of the level starts in the one of the view, which the culling fills
// with the indices of the trees that it keeps at this level.
StructuredBuffer<uint> treeList : register(t14);
cbuffer ForestDraw : register(b2) { uint firstTree; }

Surface projectSurface(float3 world, float3 normal, float3 base) {
    Surface o;
    o.world = world;
    o.normal = normal;
    o.base = base;
    o.uv = float2(-1, -1);
    uint pass = drawFlags & 3;
    o.position = pass == 1 ? mul(lightProjection[shadowSlice], float4(world, 1)) : projectView(world);
    return o;
}

Surface land_vs(Vertex v) {
    return projectSurface(v.p, v.n, 0);
}

// A meadow that wears its own material, as the terrain shows it from far: its mean
// colour with the green of the blades over the share of it that grass grows on.
float3 farMeadow(float variation, float grass) {
    float blades = grassOff != 0 || !layerGrass(LAYER_MEADOW) ? 0 : 0.58 * grass;
    float3 color = lerp(layerMean(LAYER_MEADOW), meadowCanopyColor(variation), blades);
    return tintMeadow(color, grassParams.yzw);
}

GeologySurface mountainSurface(Surface input) {
    float3 n = normalize(input.normal);
    float mountain = smoothstep(lakeLevel + 315, lakeLevel + 835, input.world.y) + 0.7 * (1 - n.y);
    float2 grainUV = input.world.xz * 0.0045;
    float grain = filteredMottling(grainUV, max(length(ddx(grainUV)),length(ddy(grainUV))));
    float3 green = float3(0.043, 0.083, 0.043), stony = float3(0.24, 0.23, 0.195);
    // The vista takes the colours of the materials that the map gave its ground.
    [branch] if (layerOwn(LAYER_MEADOW)) green = farMeadow(0.5, 1);
    [branch] if (layerOwn(LAYER_ROCK)) stony = layerMean(LAYER_ROCK);
    float3 base = lerp(green, stony, smoothstep(0.25, 0.85, mountain + 0.18 * grain));
    base *= 0.8 + 0.4 * grain;
    float rock = smoothstep(0.48, 0.90, mountain);
    // Start from the terrain's palette at the edge of the map, so that its border
    // does not show.
    float footprint = max(length(ddx(input.world.xz)), length(ddy(input.world.xz)));
    float beyond = length(max(abs(input.world.xz) - mapExtent.w, 0));
    float join = 1 - smoothstep(600, 2500, beyond);
    // The share that wears materials of the map, whose colour holds down to the water.
    float chosenShare = 0;
    if (join > 0) {
        TerrainMaterials material = terrainMaterials(input.world, n, footprint);
        float3 edge = distantHillside(input.world, n, footprint);
        [branch] if (groundOwn & 15) {
            float4 shares = float4(material.meadow, material.organic, material.mineral, material.rock);
            float3 chosen = 0;
            float share = 0;
            for (uint layer = 0; layer < 4; ++layer) {
                if (!layerOwn(layer)) continue;
                float3 mean;
                [branch] if (layer == LAYER_MEADOW) {
                    mean = farMeadow(meadowVariation(input.world.xz, footprint), meadowCoverage(material));
                } else {
                    mean = layerMean(layer);
                }
                chosen += shares[layer] * mean;
                share += shares[layer];
            }
            // The broad variation of the ground, as terrain.hlsl has it.
            chosen *= lerp(0.78, 1.12, filteredMottling(input.world.xz * 0.007 + 7, footprint * 0.007));
            edge = edge * saturate(1 - share) + chosen;
            chosenShare = saturate(share) * join;
        }
        base = lerp(base, edge, join);
        rock = lerp(rock, material.rock, join);
    }
    base = lerp(SUBMERGED_GROUND, base, max(dryGround(input.world.y), chosenShare));
    GroundCover ground = (GroundCover)0;
    ground.color = base;
    ground.roughness = 0.92;
    ground.rock = rock;
    ground.keep = 1;
    return geologySurface(input.world, n, ground, (GroundPaint)0);
}

GBuffer land_ps(Surface input) {
    GeologySurface s = mountainSurface(input);
    return materialSample(s.color, s.normal, 0, s.roughness, MATERIAL_MATTE_GROUND);
}

// The levels of a tree, as in `drawFlags >> 2`: the three levels of detail of the tree, two
// crossed cards that wear a picture of it, and one triangle that always faces the camera.
static const uint CARDS_LOD = 3;
static const uint FACING_LOD = 4;

Surface forest_vs(TreeVertex v, uint instance : SV_InstanceID) {
    float4 tree = trees[treeList[firstTree + instance]];
    float seed = frac(tree.w * 13.198);
    bool bark = dot(v.n, v.n) > 2;
    uint lod = drawFlags >> 2;
    float2 forward;
    if (lod == FACING_LOD) {
        float2 facing = (drawFlags & 3) == 1 ? sun.xz : camera.xz - tree.xz;
        forward = normalize(facing + float2(0.00001, 0));
    } else {
        // The other levels stand as the tree does, so that a change of level does not turn it.
        float angle = seed * 6.283185;
        forward = float2(sin(angle), cos(angle));
    }
    float2 right = float2(forward.y, -forward.x);
    float width = 0.86 + 0.36 * frac(seed * 73.17);
    if (lod < CARDS_LOD && !bark) width *= 1 + 0.13 * sin(26 * v.p.y + 31 * seed);
    float3 world = tree.xyz;
    world.xz += tree.w * width * (right * v.p.x + forward * v.p.z);
    world.y += tree.w * v.p.y;
    float2 radial = right * v.n.x + forward * v.n.z;
    float3 n = normalize(float3(radial.x, v.n.y, radial.y));
    float3 color = v.color * lerp(0.9, 1.1, seed);
    if (lod == FACING_LOD) color *= lerp(0.7, 1.2, saturate(v.p.y));
    // A tree that is a few pixels wide takes the colour of the canopy that the ground wears.
    float cover = 0;
    if (lod >= CARDS_LOD) {
        float crownPixels = 0.37 * width * tree.w * terrainParams.z / max(1, distance(camera.xyz, tree.xyz));
        cover = canopyBlend(crownPixels);
        color = lerp(color, CANOPY_COLOR, cover);
        n = normalize(lerp(n, float3(0,1,0), 0.85 * cover));
    }
    if (v.uv.x >= 0) {
        // The picture gives the colour of a card; the shade inside the crown dims it (the same shade
        // that src/trees/billboard.rs bakes into the crossed cards). The
        // crossed cards leave the blend with the canopy to the pixel shader.
        color = lod < CARDS_LOD ? float3(1, 1, 1) * lerp(0.45, 1.15, v.occlusion) * lerp(0.9, 1.1, seed)
                                : float3(cover, lerp(0.9, 1.1, seed), 0);
    }
    Surface o = projectSurface(world, n, color);
    o.uv = v.uv;
    return o;
}

// The samples are taken outside the branches, which need the derivatives of the coordinates; only
// a card is cut out of them.
GBuffer forest_ps(Surface input) {
    float4 needles = needleCards.Sample(terrainSampler, input.uv);
    float4 board = billboardCards.Sample(terrainSampler, input.uv);
    bool crossed = (drawFlags >> 2) == CARDS_LOD;
    float4 texel = crossed ? board : needles;
    float3 base = input.base;
    if (input.uv.x >= 0) {
        clip(texel.a - NEEDLE_COVERAGE);
        base = crossed ? lerp(texel.rgb * base.y, CANOPY_COLOR, base.x) : base * texel.rgb;
    }
    return materialSample(base, normalize(input.normal), 0, 0.94, MATERIAL_MATTE_GROUND);
}

void forest_shadow_ps(Surface input) {
    float4 needles = needleCards.Sample(terrainSampler, input.uv);
    float4 board = billboardCards.Sample(terrainSampler, input.uv);
    float4 texel = (drawFlags >> 2) == CARDS_LOD ? board : needles;
    if (input.uv.x >= 0) clip(texel.a - NEEDLE_COVERAGE);
}

// The normal stores the depth of the bed, then 0 for the water plane, 1 for a
// lake above it or 2 to 3 for a river and its foam. The surface is drawn over
// the scene without hiding it, so that the lighting can see the bed under it:
// this writes the normal of the ripples, the distance along the view and the kind.
Surface lake_vs(Vertex v) { return projectSurface(v.p, float3(0,1,0), v.n); }

float4 lake_ps(Surface input) : SV_Target {
    float2 p = input.world.xz;
    float time = grassParams.x * 0.65;
    float dist = distance(input.world, camera.xyz);
    float detail = 1 - smoothstep(90, 760, dist);
    float4 phase = float4(dot(p,float2(0.064,0.093)), dot(p,float2(-0.055,0.081)),
                          dot(p,float2(0.83,0.22)), dot(p,float2(0.49,-0.63)));
    // Fade each wave out as its projected period shrinks from about 50 to 12 pixels:
    // sampled sparsely, a regular wave shows as bands across the distance.
    float4 resolved = 1 - smoothstep(0.12, 0.5, fwidth(phase));
    float2 ripple = resolved.xy * float2(0.014 * sin(phase.x + time), 0.011 * cos(phase.y - time));
    ripple += detail * resolved.zw * float2(0.019 * cos(phase.z + time*2), 0.012 * sin(phase.w - time*2));
    float3 n = normalize(float3(ripple.x, 1, ripple.y));
    return float4(n.x, n.z, input.position.w, input.base.y);
}
