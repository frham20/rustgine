// Lays the transparent surfaces of each pixel over the lit scene: see `transparency.hlsli`.
// The output is blended as `color + scene * alpha`.
#include "transparency.hlsli"

cbuffer Resolve : register(b0) {
    uint sortedLayers; // The most layers that are sorted, at most MAX_LAYERS.
};
Texture2D<float4> weightedSum : register(t0);
Texture2D<float> weightedCover : register(t1);

static const uint MAX_LAYERS = 32;
// The most fragments of a pixel that are read, so that a pile of them does not hang the GPU.
static const uint MOST_FRAGMENTS = 256;

struct Resolved {
    float4 color : SV_Target0;
    // Where the upscaling has to trust the new frame: these surfaces have no motion of
    // their own.
    float reactive : SV_Target1;
};

// Surfaces in no order as one: their mean colour over the share that they cover together.
float4 blended(float4 sum, float through) {
    return float4(sum.rgb / max(sum.a, 1e-5) * (1 - through), through);
}

// What is seen through `front`, its colour and the share that it lets through.
float4 behind(float4 front, float4 back) {
    return float4(front.rgb + front.a * back.rgb, front.a * back.a);
}

Resolved resolved(float4 color) {
    Resolved o;
    o.color = color;
    o.reactive = min(1 - color.a, 0.9);
    return o;
}

Resolved transparency_weighted_ps(float4 position : SV_Position) {
    int3 pixel = int3(position.xy, 0);
    return resolved(blended(weightedSum.Load(pixel), weightedCover.Load(pixel)));
}

Resolved transparency_layered_ps(float4 position : SV_Position) {
    uint2 pixel = uint2(position.xy);
    uint next = fragmentHeads[pixel];
    // The lists are emptied for the next frame as they are read.
    fragmentHeads[pixel] = 0;
    if (all(pixel == 0)) fragmentCount.Store(0, 0);

    // The nearest first. Those past the limit are blended together, behind them.
    float4 colors[MAX_LAYERS];
    float depths[MAX_LAYERS];
    uint count = 0;
    float4 rest = 0;
    float restThrough = 1;
    uint limit = clamp(sortedLayers, 1, MAX_LAYERS);
    [loop] for (uint read = 0; next != 0 && read < MOST_FRAGMENTS; ++read) {
        Fragment fragment = fragments[next - 1];
        next = fragment.next;
        float4 color = unpackColor(fragment.color);
        float depth = fragment.depth;
        if (count == limit) {
            float4 out1 = color;
            if (depth < depths[count - 1]) {
                out1 = colors[count - 1];
                count--;
            }
            rest += out1;
            restThrough *= 1 - out1.a;
            if (count == limit) continue;
        }
        uint at = count++;
        [loop] while (at > 0 && depths[at - 1] > depth) {
            depths[at] = depths[at - 1];
            colors[at] = colors[at - 1];
            at--;
        }
        depths[at] = depth;
        colors[at] = color;
    }

    float4 seen = float4(0, 0, 0, 1);
    [loop] for (uint i = 0; i < count; ++i) {
        seen = behind(seen, float4(colors[i].rgb, 1 - colors[i].a));
    }
    seen = behind(seen, blended(rest, restThrough));
    // What the pool had no room for.
    int3 texel = int3(pixel, 0);
    seen = behind(seen, blended(weightedSum.Load(texel), weightedCover.Load(texel)));
    return resolved(seen);
}
