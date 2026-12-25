#include "lighting.hlsli"
#include "gbuffer.hlsli"
#include "terrain_materials.hlsli"
#include "aerial.hlsli"
#include "geology.hlsli"

struct Vertex { float3 p : POSITION; float3 n : NORMAL; };
struct Surface {
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float3 base : COLOR;
};

cbuffer SceneryDraw : register(b1) { uint drawFlags; } // 0 for the camera, 1 for the shadows.

Surface projectSurface(float3 world, float3 normal, float3 base) {
    Surface o;
    o.world = world;
    o.normal = normal;
    o.base = base;
    o.position = drawFlags == 1 ? mul(lightProjection[shadowSlice], float4(world, 1)) : projectView(world);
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
