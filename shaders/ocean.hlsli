#pragma once
#include "lighting.hlsli"

// The waves of the open sea, as the passes that draw it read them: `ocean_sim.hlsl` makes
// them once a frame over three squares of sea that repeat, of `oceanPatch` metres.

static const uint OCEAN_CASCADES = 3; // As `CASCADES` in `ocean.rs`.
static const uint OCEAN_SIZE = 256;   // Waves along a side of a cascade, as `SIZE` there.
static const float RIPPLE_SCALE = 7.3; // How many times smaller the ripples are.
static const float RIPPLE_SHARE = 0.6; // Their slopes, as a share of those they copy.

// Displacement along x, height, displacement along z and foam, from `oceanState.x` those
// of this frame.
Texture2DArray<float4> oceanDisplacement : register(t350);
// Slope along x and z, then their squares.
Texture2DArray<float4> oceanSlopes : register(t351);
SamplerState oceanLinear : register(s4);
SamplerState oceanAnisotropic : register(s5);

struct SeaSlope {
    float2 slope;    // The mean over what the pixel covers.
    float variance;  // What is left of the slopes around it, along one axis.
};

// The slopes of the sea over the pixel at `place`, where it lies at rest, of which
// `damping` is what is left of each cascade. The levels of the textures give the mean of the
// slopes and of their squares, and so how much of them the mean loses: far off, the waves
// become roughness.
SeaSlope seaSlope(float2 place, float3 damping) {
    SeaSlope sea;
    sea.slope = 0;
    float2 variance = 0;
    for (uint c = 0; c < OCEAN_CASCADES; ++c) {
        float4 moments = oceanSlopes.Sample(oceanAnisotropic, float3(place / oceanPatch[c], c));
        sea.slope += damping[c] * moments.xy;
        variance += damping[c] * damping[c] * max(moments.zw - moments.xy * moments.xy, 0);
    }
    // Ripples under what the finest cascade holds: its own waves again, smaller and
    // turned, which break up what the near sea mirrors.
    float2 turned = float2(0.8 * place.x - 0.6 * place.y, 0.6 * place.x + 0.8 * place.y);
    float2 ripple = oceanSlopes.Sample(oceanAnisotropic, float3(turned * (RIPPLE_SCALE / oceanPatch.z), 2)).xy;
    sea.slope += RIPPLE_SHARE * damping.z * float2(0.8 * ripple.x + 0.6 * ripple.y, 0.8 * ripple.y - 0.6 * ripple.x);
    sea.variance = 0.5 * (variance.x + variance.y) + damping.z * oceanState.y;
    return sea;
}

float3 seaNormal(float2 slope) {
    return normalize(float3(-slope.x, 1, -slope.y));
}
