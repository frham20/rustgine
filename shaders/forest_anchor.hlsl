#include "terrain_surface.hlsli"

RWStructuredBuffer<float4> instances : register(u0);
// How deep the foot of the tree goes into the ground, in metres.
cbuffer Forest : register(b1) { uint instanceCount; float sink; }

[numthreads(64, 1, 1)]
void anchor_trees(uint id : SV_DispatchThreadID) {
    if (id >= instanceCount) return;
    instances[id].y = groundHeight(instances[id].xz) - sink;
}
