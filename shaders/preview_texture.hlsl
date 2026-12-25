#include "preview.hlsli"

// A texture of the library, as the GPU decodes it: one of its levels made as large as
// the view takes, or all of them at the same number of pixels for each texel.

// As `View` in src/renderer/preview/texture.rs.
cbuffer TextureView : register(b1) {
    uint level; // ALL_LEVELS shows them side by side.
    uint channels;
    uint levelCount; // 0 until the texture is loaded.
    uint flags;
    float2 pan; // In pixels.
    float2 texels; // The size of the first level.
    float zoom;
}
static const uint ALL_LEVELS = 0xffffffff;
static const uint SRGB = 1;
static const uint NORMALS = 2;
static const uint SINGLE = 4;
static const uint CHANNELS_ALL = 0;
static const float MARGIN = 36; // Room for the labels over and under the picture.
static const float GAP = 4; // Between the levels that are side by side.
static const float3 BACKGROUND = float3(0.09, 0.09, 0.10);
static const float3 FRAME = float3(0.35, 0.35, 0.38);

Texture2D<float4> shown : register(t0);
SamplerState linearClamp : register(s0);

float4 preview_texture_vs(uint vertex : SV_VertexID) : SV_Position {
    return float4(vertex == 1 ? 3 : -1, vertex == 2 ? 3 : -1, 0, 1);
}

float3 encodeSrgb(float3 color) {
    return lerp(1.055 * pow(abs(color), 1 / 2.4) - 0.055, color * 12.92, step(color, 0.0031308));
}

// What shows at `uv` of a level, `shrink` of whose texels go across one pixel.
float3 shade(float2 uv, uint mip, float shrink, float2 pixel) {
    float2 size = max(floor(texels / float(1u << mip)), 1);
    float4 value = 0;
    if (shrink <= 1) {
        // Each texel as it is, so that the blocks of the compression show.
        value = shown.Load(int3(min(uv * size, size - 1), mip));
    } else {
        // Several samples across a pixel, or the fine detail would flicker.
        uint taps = min(uint(ceil(shrink)), 4);
        for (uint y = 0; y < taps; y++)
            for (uint x = 0; x < taps; x++) {
                float2 offset = (float2(x, y) + 0.5) / taps - 0.5;
                value += shown.SampleLevel(linearClamp, uv + offset * shrink / size, mip);
            }
        value /= taps * taps;
    }
    if (flags & SINGLE) value = float4(value.rrr, 1);
    if (channels != CHANNELS_ALL) {
        float one = value[channels - 1];
        // The alpha is not a colour.
        if ((flags & SRGB) && channels < 4) one = encodeSrgb(one).x;
        return one;
    }
    if (flags & NORMALS) {
        float2 xy = value.rg * 2 - 1;
        value.b = sqrt(saturate(1 - dot(xy, xy))) * 0.5 + 0.5;
        return value.rgb;
    }
    if (!(flags & SRGB)) return value.rgb;
    bool dark = (uint(pixel.x / 8) + uint(pixel.y / 8)) & 1;
    float3 under = dark ? 0.22 : 0.36;
    return lerp(under, encodeSrgb(value.rgb), value.a);
}

float4 preview_texture_ps(float4 position : SV_Position) : SV_Target {
    if (levelCount == 0) return float4(BACKGROUND, 1);
    bool every = level == ALL_LEVELS;
    // All of them: the first one, and the others one under the other on its right,
    // which takes half its width again.
    float2 whole = every && levelCount > 1 ? texels * float2(1.5, 1) : texels;
    float2 room = max(size - 2 * MARGIN, 1);
    float scale = min(room.x / whole.x, room.y / whole.y) * zoom;
    float2 corner = floor(size * 0.5 - whole * scale * 0.5 + pan);
    float2 pixel = position.xy - corner;
    uint first = every ? 0 : level;
    uint last = every ? levelCount - 1 : level;
    float2 at = 0;
    for (uint mip = first; mip <= last; mip++) {
        // Side by side, a texel of every level takes the same room; alone, a level
        // takes the room of the first one.
        float2 extent = max(floor(texels / float(1u << mip)), 1) * scale;
        if (!every) extent = texels * scale;
        float2 inside = pixel - at;
        if (all(inside >= 0) && all(inside < extent)) {
            float shrink = every ? 1 / scale : 1 / (scale * float(1u << mip));
            return float4(shade(inside / extent, mip, shrink, position.xy), 1);
        }
        if (all(inside >= -1) && all(inside < extent + 1)) return float4(FRAME, 1);
        // The second goes right of the first, each of the next under the one before.
        at = mip == 0 ? float2(extent.x + GAP, 0) : float2(at.x, at.y + extent.y + GAP);
    }
    return float4(BACKGROUND, 1);
}
