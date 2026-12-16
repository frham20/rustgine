#include "lighting.hlsli"

Texture2D<float4> sceneColor : register(t0);
Texture2D<float4> bloomSum : register(t18);
SamplerState clampSampler : register(s3);
cbuffer OutputPass : register(b1) { uint bloomLevels; }

// The share of the light that a lens at full bloom spreads.
static const float BLOOM_SHARE = 0.12;

// The thin star that the blades of an aperture draw around the Sun, only as
// far as its disk shows in the picture.
float3 sunRays(float2 pixel, float2 size) {
    if (lookLens.y <= 0 || sun.y <= 0) return 0;
    float4 clip = mul(viewProjection, float4(sun.xyz, 0));
    if (clip.w <= 0.05) return 0;
    float2 centre = (clip.xy / clip.w * float2(0.5, -0.5) + 0.5) * size;
    float disk = lookSky.x * terrainParams.z;
    float shows = 0;
    static const float2 taps[5] = {
        float2(0, 0), float2(0.6, 0), float2(-0.6, 0), float2(0, 0.6), float2(0, -0.6)
    };
    [unroll] for (uint i = 0; i < 5; ++i) {
        float2 at = centre + taps[i] * disk;
        if (all(at >= 0) && all(at < size)) {
            float3 seen = sceneColor.Load(int3(at, 0)).rgb;
            shows += 0.2 * saturate((dot(seen, float3(0.21, 0.72, 0.07)) - 6) / 40);
        }
    }
    if (shows <= 0) return 0;
    float2 offset = pixel - centre;
    float reach = length(offset) / size.y;
    float angle = atan2(offset.y, offset.x);
    float rays = pow(abs(cos(3 * angle - 0.8)), 260) * exp(-reach / 0.032)
               + 0.35 * pow(abs(cos(6 * angle + 0.5)), 80) * exp(-reach / 0.014);
    // Nothing is added inside the disk, which is white already.
    rays *= smoothstep(0.6 * disk, 1.6 * disk, length(offset));
    return float3(1.0, 0.86, 0.62) * (rays * shows * 5.0 * lookLens.y);
}

float4 wireframe_ps() : SV_Target {
    return float4(0.017, 0.125, 0.185, 0.76);
}

float4 output_vs(uint id : SV_VertexID) : SV_Position {
    float2 uv = float2((id << 1) & 2, id & 2);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}

// What a camera lens and its film add to the light: darker corners.
float lensVignette(float2 uv) {
    float corner = length(uv * 2 - 1) * 0.7071;
    return 1 - 0.65 * lookLens.z * smoothstep(0.35, 1.05, corner);
}

// Grain of film, about zero, that changes as the animation runs.
float filmGrain(float2 pixel) {
    uint2 at = uint2(pixel);
    uint hash = at.x * 1597334673u ^ at.y * 3812015801u ^ uint(grassParams.x * 977.0) * 2912667907u;
    hash *= 1274126177u;
    return (hash >> 8) / 16777215.0 - 0.5;
}

float3 srgb(float3 x) {
    return lerp(12.92 * x, 1.055 * pow(max(x, 0), 1.0 / 2.4) - 0.055, step(0.0031308, x));
}

// Pack the seven rows of each 5x7 glyph into two words.
#define GLYPH(a,b,c,d,e,f,g) uint2((a) | ((b) << 5) | ((c) << 10) | ((d) << 15) | ((e) << 20) | ((f) << 25), (g))
static const uint2 fpsFont[] = {
    GLYPH(14, 17, 19, 21, 25, 17, 14), // 0
    GLYPH( 4, 12,  4,  4,  4,  4, 14), // 1
    GLYPH(14, 17,  1,  2,  4,  8, 31), // 2
    GLYPH(30,  1,  1, 14,  1,  1, 30), // 3
    GLYPH( 2,  6, 10, 18, 31,  2,  2), // 4
    GLYPH(31, 16, 16, 30,  1,  1, 30), // 5
    GLYPH(14, 16, 16, 30, 17, 17, 14), // 6
    GLYPH(31,  1,  2,  4,  8,  8,  8), // 7
    GLYPH(14, 17, 17, 14, 17, 17, 14), // 8
    GLYPH(14, 17, 17, 15,  1,  1, 14), // 9
    GLYPH( 0,  0,  0,  0,  0,  0,  0), // Space
    GLYPH( 0,  0,  0, 14,  0,  0,  0), // Dash
    GLYPH(31, 16, 16, 30, 16, 16, 16), // F
    GLYPH(30, 17, 17, 30, 16, 16, 16), // P
    GLYPH(15, 16, 16, 14,  1,  1, 30), // S
};
#undef GLYPH

float4 fpsColor(uint2 cell) {
    int2 text = int2(cell) - int2(4, 3);
    if (all(text >= 0) && all(text < int2(47, 7))) {
        uint column = uint(text.x) % 6;
        if (column < 5) {
            uint index = (fpsHud.y >> (4 * (uint(text.x) / 6))) & 15;
            uint2 glyph = fpsFont[index];
            uint row = text.y == 6 ? glyph.y : glyph.x >> (5 * text.y);
            if ((row & (16u >> column)) != 0) return float4(0.95, 0.97, 1.0, 1);
        }
    }
    // Use display-relative colors so scene exposure cannot dim the counter.
    return outputParams.y > 0.5 ? float4(0.004, 0.006, 0.009, 1)
                                : float4(0.050, 0.068, 0.085, 1);
}

float4 output_ps(float4 position : SV_Position) : SV_Target {
    float scale = fpsHud.x;
    float2 hudPixel = position.xy - 6.0 * scale;
    [branch] if (all(hudPixel >= 0) && all(hudPixel < scale * float2(55, 13))) {
        return fpsColor(uint2(hudPixel / scale));
    }
    float2 size = float2(terrainParams.w, terrainParams.y);
    float3 seen = sceneColor.Load(int3(int2(position.xy), 0)).rgb;
    [branch] if (bloomLevels > 0) {
        float3 spread = bloomSum.SampleLevel(clampSampler, position.xy / size, 0).rgb / bloomLevels;
        seen = lerp(seen, spread, BLOOM_SHARE * lookLens.x);
    }
    seen += sunRays(position.xy, size);
    float3 x = max(0, seen * outputParams.x * lensVignette(position.xy / size));
    if (outputParams.y > 0.5) {
        float3 nits = x * outputParams.z;
        float peak = outputParams.w, knee = peak * 0.55;
        float brightest = max(nits.r, max(nits.g, nits.b));
        if (brightest > knee) {
            float rolled = knee + (peak - knee) * (1 - exp(-(brightest - knee) / (peak - knee)));
            nits *= rolled / brightest;
        }
        nits *= 1 + 0.035 * lookLens.w * filmGrain(position.xy) * 2;
        return float4(nits / 80, 1); // Linear scRGB, 1.0 represents 80 cd/m².
    }
    float3 mapped = saturate(x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14));
    // Highlights roll off to cream rather than to a hard white.
    float bright = smoothstep(0.65, 1.0, dot(mapped, float3(0.21, 0.72, 0.07)));
    mapped *= lerp(1.0, float3(0.995, 0.965, 0.915), bright);
    float3 encoded = srgb(mapped);
    // A gentle curve of contrast, as a print has, and the grain.
    encoded = lerp(encoded, encoded * encoded * (3 - 2 * encoded), 0.18);
    encoded += 0.035 * lookLens.w * filmGrain(position.xy);
    return float4(saturate(encoded), 1);
}
