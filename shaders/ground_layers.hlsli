// The look of the layers of the ground that wear their own instead of the one of the
// program: the pictures of their materials, in the table of the frame, and
// `groundLayers`. Include it after `terrainSampler`.
#pragma once
#include "ground_paint.hlsli"

Texture2D<float4> groundColors[16] : register(t32);
Texture2D<float4> groundNormals[16] : register(t48);
Texture2D<float4> groundRoughness[16] : register(t64);

// The flags of a layer, as those of a material of a model.
static const uint GROUND_HAS_COLOR = 1;
static const uint GROUND_HAS_NORMAL = 2;
static const uint GROUND_HAS_ROUGHNESS = 4;
static const uint GROUND_GREEN_DOWN = 16;
static const uint GROUND_ROUGHNESS_CHANNEL = 8;

struct LayerSample {
    float3 color;
    float roughness;
    // What its relief takes from the normal of the ground.
    float3 gradient;
};

// The pictures of a layer at `uv`, and the slope of their relief: up the picture and
// along it. Two copies, each shifted by another amount every few repeats, go into each
// other, so that it does not show that they repeat.
void layerPictures(uint layer, float2 uv, float2 dx, float2 dy,
                   out float3 color, out float roughness, out float2 slope) {
    float4 look = groundLayers[2 * layer], maps = groundLayers[2 * layer + 1];
    uint bits = asuint(maps.w);
    color = look.rgb;
    roughness = look.a;
    slope = 0;
    if ((bits & (GROUND_HAS_COLOR | GROUND_HAS_NORMAL | GROUND_HAS_ROUGHNESS)) == 0) return;
    float shift = mottling(uv * 0.27) * 8;
    float at = floor(shift), blend = shift - at;
    float2 first = uv + frac(sin(float2(3, 7) * at));
    float2 second = uv + frac(sin(float2(3, 7) * (at + 1)));
    float3 one = 1, other = 1;
    if (bits & GROUND_HAS_COLOR) {
        one = groundColors[NonUniformResourceIndex(layer)].SampleGrad(terrainSampler, first, dx * textureDetail.x, dy * textureDetail.x).rgb;
        other = groundColors[NonUniformResourceIndex(layer)].SampleGrad(terrainSampler, second, dx * textureDetail.x, dy * textureDetail.x).rgb;
    }
    // Where the two differ most, the one that is ahead wins sooner: less of a blur.
    blend = smoothstep(0.2, 0.8, blend - 0.1 * dot(one - other, 1));
    color *= lerp(one, other, blend);
    if (bits & GROUND_HAS_ROUGHNESS) {
        uint channel = (bits >> GROUND_ROUGHNESS_CHANNEL) & 3;
        float4 texel = lerp(
            groundRoughness[NonUniformResourceIndex(layer)].SampleGrad(terrainSampler, first, dx * textureDetail.x, dy * textureDetail.x),
            groundRoughness[NonUniformResourceIndex(layer)].SampleGrad(terrainSampler, second, dx * textureDetail.x, dy * textureDetail.x), blend);
        roughness *= texel[channel];
    }
    if (bits & GROUND_HAS_NORMAL) {
        float2 bump = lerp(
            groundNormals[NonUniformResourceIndex(layer)].SampleGrad(terrainSampler, first, dx * textureDetail.x, dy * textureDetail.x).rg,
            groundNormals[NonUniformResourceIndex(layer)].SampleGrad(terrainSampler, second, dx * textureDetail.x, dy * textureDetail.x).rg,
            blend) * 2 - 1;
        if (bits & GROUND_GREEN_DOWN) bump.y = -bump.y;
        slope = bump * (maps.z / max(sqrt(saturate(1 - dot(bump, bump))), 0.25));
    }
}

// A layer laid flat on the ground: its pictures run along +X, their tops toward -Z.
LayerSample layerFlat(uint layer, float2 xz, float2 dx, float2 dy) {
    float2 repeats = groundLayers[2 * layer + 1].xy;
    LayerSample s;
    float2 slope;
    layerPictures(layer, xz * repeats, dx * repeats, dy * repeats, s.color, s.roughness, slope);
    s.roughness = clamp(s.roughness, 0.05, 1);
    s.gradient = float3(-slope.x, 0, slope.y);
    return s;
}

// A layer laid on the three planes of the world, as slopes and cliffs take it: the
// pictures stand upright on the sides. `w` is the share of each plane.
LayerSample layerTriplanar(uint layer, float3 p, float3 dx, float3 dy, float3 w) {
    float2 repeats = groundLayers[2 * layer + 1].xy;
    LayerSample s = (LayerSample)0;
    float total = 0;
    float3 color;
    float roughness;
    float2 slope;
    [branch] if (w.x > 0.02) {
        float2 flip = float2(1, -1) * repeats;
        layerPictures(layer, p.zy * flip, dx.zy * flip, dy.zy * flip, color, roughness, slope);
        s.color += w.x * color;
        s.roughness += w.x * roughness;
        s.gradient -= w.x * float3(0, slope.y, slope.x);
        total += w.x;
    }
    [branch] if (w.y > 0.02) {
        layerPictures(layer, p.xz * repeats, dx.xz * repeats, dy.xz * repeats, color, roughness, slope);
        s.color += w.y * color;
        s.roughness += w.y * roughness;
        s.gradient -= w.y * float3(slope.x, 0, -slope.y);
        total += w.y;
    }
    [branch] if (w.z > 0.02) {
        float2 flip = float2(1, -1) * repeats;
        layerPictures(layer, p.xy * flip, dx.xy * flip, dy.xy * flip, color, roughness, slope);
        s.color += w.z * color;
        s.roughness += w.z * roughness;
        s.gradient -= w.z * float3(slope.x, slope.y, 0);
        total += w.z;
    }
    s.color /= total;
    s.roughness = clamp(s.roughness / total, 0.05, 1);
    s.gradient /= total;
    return s;
}

// The colour of a layer from so far that its pictures are not seen: their mean.
float3 layerMean(uint layer) {
    float3 color = groundLayers[2 * layer].rgb;
    if (asuint(groundLayers[2 * layer + 1].w) & GROUND_HAS_COLOR) {
        color *= groundColors[NonUniformResourceIndex(layer)].SampleLevel(terrainSampler, 0.5, 16).rgb;
    }
    return color;
}

// How much of each plane of the world a surface of unit normal `n` is seen on.
float3 planeShares(float3 n) {
    float3 w = pow(abs(n), 4);
    return w / dot(w, 1.0.xxx);
}
