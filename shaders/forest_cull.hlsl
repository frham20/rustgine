#include "lighting.hlsli"

struct Stand {
    float3 center;
    uint first;
    float3 extent;
    uint count;
};
StructuredBuffer<Stand> stands : register(t7);
RWByteAddressBuffer draws : register(u0);
// The indices of each level of detail, nearest first: the three meshes of the tree, the crossed
// cards, the triangle.
// The distances at which the levels of the tree give way to the next, the tree's own: the
// ends of LOD 0 and LOD 1, then those of LOD 2 and of the cards.
cbuffer ForestCull : register(b1) { uint standCount; uint3 meshIndices; uint2 farIndices; float2 nearEnds; float2 farEnds; }

// Each view owns one stream for each level of detail, each starting with a command count. Commands
// contain a vertex root constant followed by D3D12_DRAW_INDEXED_ARGUMENTS.
static const uint COMMAND_BYTES = 24;
static const uint BATCH_SIZE = 512;
static const uint THREADS_PER_VIEW = 64;
static const uint FIRST_SHADOW_VIEW = 1;
// A stand is CULLED, or the number of its level plus one: the mesh levels 0 to 2, the cards, the triangle.
static const uint CULLED = 0;
static const uint LODS = 5;
static const uint CARDS_LOD = 3;
static const uint FAR_LOD = 4;
// Past its distance a tree is drawn as a single triangle. Its crown is then a few
// pixels wide on screen, or a few texels wide in a shadow map: in shadows the cards
// end at this distance if the tree's own are farther.
static const float FAR_SHADOW_DISTANCE_METERS = 700.0;
// The farthest shadow cascade reaches over the whole map, and its texels are
// wider than a crown. Trees beyond this distance cast no shadow.
static const uint LAST_CASCADE = 3;
static const float LAST_CASCADE_REACH_METERS = 6000.0;
groupshared uint standLods[BATCH_SIZE + 2]; // Invisible sentinels on both sides of the batch.
groupshared uint laneCommandOffsets[THREADS_PER_VIEW][LODS];

uint classify(Stand stand, uint view, float4x4 projection) {
    // The camera sees the stands lowered by the curve of the Earth.
    float3 center = view < FIRST_SHADOW_VIEW ? bent(stand.center) : stand.center;
    float4 planes[6] = {
        projection[3] + projection[0], projection[3] - projection[0],
        projection[3] + projection[1], projection[3] - projection[1],
        projection[2], projection[3] - projection[2]
    };
    [unroll] for (uint planeIndex = 0; planeIndex < 6; ++planeIndex) {
        float4 plane = planes[planeIndex];
        float extentAlongNormal = dot(abs(plane.xyz), stand.extent);
        if (dot(plane, float4(center, 1)) + extentAlongNormal < 0) {
            return CULLED;
        }
    }
    float3 closest = max(abs(stand.center - camera.xyz) - stand.extent, 0);
    float distanceSquared = dot(closest, closest);
    bool shadow = view >= FIRST_SHADOW_VIEW;
    if (shadow && view - FIRST_SHADOW_VIEW == LAST_CASCADE
            && distanceSquared > LAST_CASCADE_REACH_METERS * LAST_CASCADE_REACH_METERS) {
        return CULLED;
    }
    // Where each level of the tree gives way to the next, then where the cards give way to the triangle.
    float ends[4] = { nearEnds.x, nearEnds.y, farEnds.x, shadow ? min(farEnds.y, FAR_SHADOW_DISTANCE_METERS) : farEnds.y };
    [unroll] for (uint level = 0; level < 3; ++level) {
        if (distanceSquared < ends[level] * ends[level]) return level + 1;
    }
    return distanceSquared < ends[3] * ends[3] ? CARDS_LOD + 1 : FAR_LOD + 1;
}

[numthreads(THREADS_PER_VIEW, 1, 1)]
void cull_forest(uint view : SV_GroupID, uint lane : SV_GroupIndex) {
    float4x4 projection = view < FIRST_SHADOW_VIEW ? viewProjection : lightProjection[min(view - FIRST_SHADOW_VIEW, 3u)];
    uint streamSize = 4 + standCount * COMMAND_BYTES;
    uint viewOffset = LODS * view * streamSize;
    uint commandCounts[LODS];
    [unroll] for (uint level = 0; level < LODS; ++level) commandCounts[level] = 0;
    for (uint batchStart = 0; batchStart < standCount; batchStart += BATCH_SIZE) {
        uint batchCount = min(BATCH_SIZE, standCount - batchStart);
        if (lane == 0) {
            standLods[0] = CULLED;
            standLods[batchCount + 1] = CULLED;
        }
        for (uint standIndex = lane; standIndex < batchCount; standIndex += THREADS_PER_VIEW) {
            standLods[standIndex + 1] = classify(stands[batchStart + standIndex], view, projection);
        }
        GroupMemoryBarrierWithGroupSync();

        // Count contiguous stands of each LOD, then assign lanes distinct
        // command slots in stand order. This preserves draw order for depth ties.
        uint laneStart = lane * (BATCH_SIZE / THREADS_PER_VIEW) + 1;
        uint laneEnd = min(laneStart + BATCH_SIZE / THREADS_PER_VIEW, batchCount + 1);
        uint count[LODS];
        [unroll] for (uint zero = 0; zero < LODS; ++zero) count[zero] = 0;
        for (uint run = laneStart; run < laneEnd; ++run) {
            if (standLods[run] != standLods[run - 1] && standLods[run] != CULLED) {
                ++count[standLods[run] - 1];
            }
        }
        [unroll] for (uint save = 0; save < LODS; ++save) laneCommandOffsets[lane][save] = count[save];
        GroupMemoryBarrierWithGroupSync();
        if (lane == 0) {
            for (uint threadIndex = 0; threadIndex < THREADS_PER_VIEW; ++threadIndex) {
                [unroll] for (uint stream = 0; stream < LODS; ++stream) {
                    uint runs = laneCommandOffsets[threadIndex][stream];
                    laneCommandOffsets[threadIndex][stream] = commandCounts[stream];
                    commandCounts[stream] += runs;
                }
            }
        }
        GroupMemoryBarrierWithGroupSync();
        uint nextCommand[LODS];
        [unroll] for (uint load = 0; load < LODS; ++load) nextCommand[load] = laneCommandOffsets[lane][load];
        for (uint runStart = laneStart; runStart < laneEnd; ++runStart) {
            uint standLod = standLods[runStart];
            if (standLod == CULLED || standLod == standLods[runStart - 1]) {
                continue;
            }
            uint runEnd = runStart;
            while (standLods[runEnd + 1] == standLod) {
                ++runEnd;
            }
            uint first = stands[batchStart + runStart - 1].first;
            Stand lastStand = stands[batchStart + runEnd - 1];
            uint streamIndex = standLod - 1;
            uint streamOffset = viewOffset + streamIndex * streamSize;
            uint commandOffset = streamOffset + 4 + nextCommand[streamIndex] * COMMAND_BYTES;
            ++nextCommand[streamIndex];

            uint indices = streamIndex < CARDS_LOD ? meshIndices[streamIndex] : farIndices[streamIndex - CARDS_LOD];
            uint instances = lastStand.first + lastStand.count - first;
            draws.Store4(commandOffset, uint4(first, indices, instances, 0));
            draws.Store2(commandOffset + 16, uint2(0, 0));
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (lane == 0) {
        [unroll] for (uint stream = 0; stream < LODS; ++stream) {
            draws.Store(viewOffset + stream * streamSize, commandCounts[stream]);
        }
    }
}
