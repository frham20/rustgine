#pragma once

// Order-independent transparency. The transparent surfaces are drawn in any order, then one
// pass puts together what each pixel got (`transparency.hlsl`), in one of two ways:
// - a weighted blend: a sum weighted by depth and the share that the surfaces let through,
//   two targets and no more memory, but the order of the layers is only approximated;
// - layers: each fragment goes into a list of its pixel, which is sorted by depth. What the
//   pool has no room for goes into the weighted blend, behind the list.

struct Weighted {
    float4 sum : SV_Target0;
    float cover : SV_Target1; // Blended as the share that goes through.
};

// Of a `color` already scaled by its share of the pixel, `color.a`, seen at `depth` metres:
// the nearer it is, the more it weighs (McGuire and Bavoil, 2013). The clamps keep the sum
// of the glints of the Sun within a half float.
Weighted weighted(float4 color, float depth) {
    float near = depth / 5, far = depth / 200;
    float weight = clamp(10 / (1e-5 + near * near + far * far * far * far * far * far), 1e-2, 1e2);
    Weighted o;
    o.sum = float4(min(color.rgb, 100), color.a) * weight;
    o.cover = color.a;
    return o;
}

// A fragment of the list of a pixel: its colour and share as four half floats.
struct Fragment {
    uint2 color;
    float depth;
    uint next; // The index plus one of the one after it, zero for none.
};

RWTexture2D<uint> fragmentHeads : register(u2); // As `next`, of each pixel.
RWStructuredBuffer<Fragment> fragments : register(u3);
RWByteAddressBuffer fragmentCount : register(u4);

uint2 packColor(float4 color) {
    uint4 half4 = f32tof16(color);
    return half4.xz | (half4.yw << 16);
}

float4 unpackColor(uint2 packed) {
    return f16tof32(uint4(packed.x, packed.x >> 16, packed.y, packed.y >> 16));
}

bool keepFragment(uint2 pixel, float4 color, float depth, uint room) {
    uint at;
    fragmentCount.InterlockedAdd(0, 1, at);
    if (at >= room) return false;
    uint before;
    InterlockedExchange(fragmentHeads[pixel], at + 1, before);
    Fragment fragment = { packColor(color), depth, before };
    fragments[at] = fragment;
    return true;
}
