#include "lighting.hlsli"

// Error of each node above the finest level, terrainGrid.z / 2 entries per root.
StructuredBuffer<float> nodeErrors : register(t3);
StructuredBuffer<float4> terrainSamples : register(t4);
StructuredBuffer<float4> resolvedVertices : register(t8);

// Cells along each side of the square that a pair of roots covers.
static const uint ROOT_CELLS = 64;

uint2 gridPosition(uint packed) { return uint2(packed & 65535, packed >> 16); }

// The packed grid positions of a node's corners, from the bits of its place in
// its root's heap: each bisection keeps the half on one side of the midpoint of
// the hypotenuse (a, c).
uint3 nodeCorners(uint nodeId) {
    uint root = nodeId / terrainGrid.z, index = nodeId % terrainGrid.z;
    uint tiles = terrainGrid.x / ROOT_CELLS;
    uint2 nw = uint2((root / 2) % tiles, (root / 2) / tiles) * ROOT_CELLS;
    uint2 se = nw + ROOT_CELLS;
    bool upper = (root & 1) != 0;
    uint2 a = upper ? se : nw;
    uint2 b = upper ? uint2(se.x, nw.y) : uint2(nw.x, se.y);
    uint2 c = upper ? nw : se;
    for (int bit = int(firstbithigh(index)) - 1; bit >= 0; --bit) {
        uint2 midpoint = (a + c) / 2;
        bool right = ((index >> bit) & 1) != 0;
        uint2 nextA = right ? c : b;
        c = right ? b : a;
        b = midpoint;
        a = nextA;
    }
    return uint3(a.x | (a.y << 16), b.x | (b.y << 16), c.x | (c.y << 16));
}

uint gridIndex(uint2 p) {
    return p.y * (terrainGrid.x + 1) + p.x;
}

float3 terrainPosition(uint2 p, float height) {
    float2 xz = (float2(p) - 0.5 * terrainGrid.x) * terrainParams.x;
    return float3(xz.x, height, xz.y);
}

uint bitmapWords() { return terrainGrid.w / 32; }

// The leaves of the reduction tree count packed 32-bit occupancy words.
// A copy of each word after the tree keeps rank queries stable during updates.
uint rankedSlot(StructuredBuffer<uint> tree, uint rank, bool allocated) {
    uint node = 1, capacity = terrainGrid.w;
    uint words = bitmapWords();
    while (node < words) {
        node *= 2;
        capacity /= 2;
        uint left = tree[node];
        if (!allocated) left = capacity - left;
        if (rank >= left) {
            rank -= left;
            node++;
        }
    }
    uint bits = tree[words + node];
    if (!allocated) bits = ~bits;
    uint slot = (node - words) * 32;
    [unroll] for (uint width = 16; width > 0; width >>= 1) {
        uint low = bits & ((1u << width) - 1);
        uint count = countbits(low);
        if (rank < count) {
            bits = low;
        } else {
            bits >>= width;
            slot += width;
            rank -= count;
        }
    }
    return slot;
}
