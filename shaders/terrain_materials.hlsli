#pragma once

float terrainHash(float2 lattice) {
    float3 p = frac(float3(lattice.xyx) * float3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return frac((p.x + p.y) * p.z);
}

float mottling(float2 p) {
    const float2 axis = float2(1, 0);
    float2 lattice = floor(p);
    float2 f = frac(p);
    f = f * f * (3 - 2 * f);
    return lerp(lerp(terrainHash(lattice), terrainHash(lattice + axis), f.x),
                lerp(terrainHash(lattice + axis.yx), terrainHash(lattice + 1), f.x), f.y);
}

// Footprint in procedural lattice cells per pixel. Unresolved octaves converge
// to their spatial mean, including on surfaces viewed at a grazing angle.
float noiseWeight(float cells) { return 1 - smoothstep(0.30, 1.25, cells); }
float filteredMottling(float2 p, float cells) { return lerp(0.5, mottling(p), noiseWeight(cells)); }

Texture2DArray<float4> landforms : register(t16);
SamplerState landformSampler : register(s3);

// Shelter, scree sources, forest canopy, then water and its banks.
float4 landformsAt(float2 p, float2 dx, float2 dy) {
    float blend = smoothstep(mapExtent.z, mapExtent.w, max(abs(p.x), abs(p.y)));
    float4 inner = 0, outer = 0;
    float near = mapExtent.x, far = mapExtent.y;
    if (blend < 1) inner = landforms.SampleGrad(landformSampler, float3(p * near + 0.5, 0), dx * near, dy * near);
    if (blend > 0) outer = landforms.SampleGrad(landformSampler, float3(p * far + 0.5, 1), dx * far, dy * far);
    return lerp(inner, outer, blend);
}

static const float3 CANOPY_COLOR = float3(0.033,0.073,0.040);
float canopyBlend(float crownPixels) { return 1 - smoothstep(0.8, 4.0, crownPixels); }

// Ground under the water has no plants. This is the share of the ground that is dry
// enough for them, from the waterline of the map up: none until 0.3 m above it, all of
// it from 4.5 m.
static const float SHORE_WET_M = 0.3;
float dryGround(float y) { return smoothstep(lakeLevel + SHORE_WET_M, lakeLevel + 4.5, y); }
// What a bed looks like from afar, once its sand and gravel are too small to see.
static const float3 SUBMERGED_GROUND = float3(0.24, 0.215, 0.165);

float3 meadowBladeColor(float variation) {
    return lerp(float3(0.024, 0.068, 0.016), float3(0.103, 0.175, 0.038), variation);
}

float meadowVariation(float2 xz, float footprint) {
    return filteredMottling(xz * 0.051 + float2(14, 91), footprint * 0.051);
}

float3 meadowCanopyColor(float variation) {
    return meadowBladeColor(lerp(0.25, 0.75, variation)) * 0.68;
}

float3 tintMeadow(float3 base, float3 scale) {
    [branch] if (all(scale == 1.0)) return base;

    const float3 luma = float3(0.2126, 0.7152, 0.0722);
    float luminance = dot(base, luma);
    float3 tinted = base * scale;
    float tintedLuminance = dot(tinted, luma);
    if (tintedLuminance <= 0.0) return luminance.xxx;

    tinted *= luminance / tintedLuminance;
    float peak = max(tinted.r, max(tinted.g, tinted.b));
    // Reduce saturation at constant luminance if a channel would clip in the G-buffer.
    if (peak > 1.0) {
        tinted = lerp(luminance.xxx, tinted, (1.0 - luminance) / (peak - luminance));
    }
    return tinted;
}

// The colour that slopes take once the individual tiles are too small to see.
float3 distantHillside(float3 world, float3 n, float footprint) {
    float2 xz = world.xz;
    float timber = 1 - smoothstep(lakeLevel + 350, lakeLevel + 510, world.y);
    float grain = filteredMottling(xz * 0.004, footprint * 0.004);
    float3 rock = lerp(float3(0.15,0.155,0.145), float3(0.31,0.30,0.255), grain);
    float bare = smoothstep(0.32, 0.78, length(n.xz) + 0.45 * (1 - timber));
    float3 hillside = lerp(float3(0.086, 0.141, 0.042), rock, bare);
    hillside = lerp(hillside, float3(0.030,0.068,0.039), timber * (1 - bare) * 0.86);
    hillside = lerp(SUBMERGED_GROUND, hillside, dryGround(world.y));
    return hillside * (0.86 + 0.25 * grain);
}
