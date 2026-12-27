#include "terrain_surface.hlsli"

RWStructuredBuffer<float4> instances : register(u0);
cbuffer Forest : register(b1) { uint instanceCount; }

[numthreads(64, 1, 1)]
void anchor_trees(uint id : SV_DispatchThreadID) {
    if (id >= instanceCount) return;
    // A model stands on its origin, as an entity does.
    instances[id].y = groundHeight(instances[id].xz);
}
