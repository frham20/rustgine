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

// Bright along the lines where noise crosses its middle, and its mean where a pixel
// is too wide to tell.
float foamRidges(float2 p) {
    float weight = noiseWeight(length(fwidth(p)));
    return lerp(0.68, 1 - abs(2 * mottling(p) - 1), weight);
}

// Foam that covers the share `cover` of the water around `seen`, torn into lace where a
// pixel can tell.
float lacedFoam(float cover, float2 seen) {
    // Each octave of the lace is turned its own way, and all are bent, so that the
    // lattice of the noise does not show.
    float2 bent = seen + 0.9 * (float2(mottling(seen * 0.7), mottling(seen * 0.7 + 31.5)) - 0.5);
    float2 turned = float2(0.8 * bent.x - 0.6 * bent.y, 0.6 * bent.x + 0.8 * bent.y);
    float2 across = float2(0.28 * bent.x - 0.96 * bent.y, 0.96 * bent.x + 0.28 * bent.y);
    float lace = 0.45 * foamRidges(turned * 0.45) + 0.35 * foamRidges(across * 1.3)
               + 0.2 * foamRidges(bent * 4.1);
    // The thinner the foam, the fewer places of the lace hold any, and the fainter.
    float threshold = 0.98 - 0.5 * cover;
    float torn = smoothstep(threshold - 0.1, threshold + 0.2, lace)
               * saturate(4 * cover) * (0.45 + 0.45 * cover);
    return lerp(0.6 * cover, torn, noiseWeight(1.3 * length(fwidth(seen))));
}

// How far above the sea the swash of its waves keeps the shore wet, in metres.
float swashReach() { return 0.15 + 0.35 * oceanState.w; }

// How wet the sea keeps the ground at `world`: the shore that its waves wash. Only a sea
// with waves wets it: `waterTint.w` is 2 for open water, and `oceanState` is empty
// without waves.
float seaWetness(float3 world) {
    if (waterTint.w < 1.5 || oceanState.z <= 0) return 0;
    float above = world.y - lakeLevel;
    float reach = swashReach();
    [branch] if (above < -1 || above > reach + 0.3) return 0;
    float ragged = 0.25 * (mottling(world.xz * 0.6) - 0.5);
    return smoothstep(-0.8, -0.05, above) * (1 - smoothstep(reach - 0.08, reach + 0.08, above + ragged));
}

Texture2DArray<float4> landforms : register(t16);
SamplerState landformSampler : register(s3);

// The water and its banks are in the last channel; the others are unused.
float4 landformsAt(float2 p, float2 dx, float2 dy) {
    float blend = smoothstep(mapExtent.z, mapExtent.w, max(abs(p.x), abs(p.y)));
    float4 inner = 0, outer = 0;
    float near = mapExtent.x, far = mapExtent.y;
    if (blend < 1) inner = landforms.SampleGrad(landformSampler, float3(p * near + 0.5, 0), dx * near, dy * near);
    if (blend > 0) outer = landforms.SampleGrad(landformSampler, float3(p * far + 0.5, 1), dx * far, dy * far);
    return lerp(inner, outer, blend);
}

// Ground under the water has no plants: none until this far above the waterline of
// the map.
static const float SHORE_WET_M = 0.3;

float3 meadowBladeColor(float variation) {
    return lerp(float3(0.024, 0.068, 0.016), float3(0.103, 0.175, 0.038), variation);
}

// The colour of a meadow seen from too far for its blades: the middle of their palette,
// shaded by one another.
static const float3 MEADOW_CANOPY_COLOR = float3(0.0432, 0.0826, 0.0184);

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

