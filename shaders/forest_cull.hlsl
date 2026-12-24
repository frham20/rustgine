#include "lighting.hlsli"

// The forest of one tree is culled in three passes for each view (the camera and the shadow
// cascades), and each tree gets the level of detail that its own distance calls for:
//   count_forest   one group for each stand and view: the stand is tested as a whole, and if it
//                  is in view each of its trees is classified and counted by level;
//   scan_forest    one group for each view and level: the counts of the stands become the
//                  places where each stand starts in the list of the level;
//   scatter_forest like the first, which it repeats, but writes the index of each tree into the
//                  list of its level, in the order of the stands and of the trees. It also fills
//                  the draw command of each level.
// The list of a view is one run of `treeCount` indices, the levels one after the other, so that a
// tree is in at most one level and the list always has the room.
//
// A grove of a model of the library is culled the same way: its levels are the four first ones, and
// a fourth pass, parts_forest, fills a draw command for each material of each level.
struct Stand {
    float3 center;
    uint first;
    float3 extent;
    uint count;
};
StructuredBuffer<Stand> stands : register(t7);
// The trees: position and height, or the scale of a model.
StructuredBuffer<float4> trees : register(t8);
// The triangles of a model that wear one material: its level, then its run of indices.
StructuredBuffer<uint3> parts : register(t9);
// For each view and level, the trees that each stand has there, then the sum of each. After the scan,
// the place of the stand in the list of the level, and the sum is the size of the list.
RWStructuredBuffer<uint> counts : register(u0);
RWStructuredBuffer<uint> treeList : register(u1);
RWByteAddressBuffer draws : register(u2);
// The distances at which the levels of the tree give way to the next, the tree's own: the
// ends of LOD 0 and LOD 1, then those of LOD 2 and of the cards. The indices of each level of
// detail, nearest first: the three meshes of the tree, the crossed cards, the triangle.
cbuffer ForestCull : register(b1) {
    uint standCount;
    uint treeCount;
    float2 nearEnds;
    float2 farEnds;
    uint2 farIndices;
    uint3 meshIndices;
    // What a tree takes of space, for each unit of the last number of its instance: half its width
    // and half its height, and how far above its foot its middle is.
    float halfWidth;
    float centerHeight;
    float halfHeight;
    // The farthest that the cards, or the last level of a model, cast a shadow.
    float cardsShadowEnd;
    // How far the trees of the grove can reach past the boxes of their stands.
    float standReach;
}

// One command for each view and level: a vertex root constant, the place of the list of the level
// in the list of the view, followed by D3D12_DRAW_INDEXED_ARGUMENTS.
static const uint COMMAND_BYTES = 24;
static const uint THREADS = 64;
static const uint SCAN_THREADS = 256;
static const uint FIRST_SHADOW_VIEW = 1;
static const uint VIEWS = 5;
// A tree is CULLED, or the number of its level plus one: the mesh levels 0 to 2, the cards, the triangle.
static const uint CULLED = 0;
static const uint LODS = 5;
static const uint CARDS_LOD = 3;
static const uint FAR_LOD = 4;
// The farthest shadow cascade reaches over the whole map, and its texels are
// wider than a crown. Trees beyond this distance cast no shadow.
static const uint LAST_CASCADE = 3;
static const float LAST_CASCADE_REACH_METERS = 6000.0;
// The height of a tree above the ground is the one of the last
// settling, which may be out by this much when the ground is refined: the trees are not culled
// again for that.
static const float GROUNDING_SLACK_METERS = 28.0;

groupshared uint levelCounts[LODS];
groupshared uint chunkLods[THREADS];
groupshared uint segmentSums[SCAN_THREADS];

float4x4 viewProjectionOf(uint view) {
    return view < FIRST_SHADOW_VIEW ? viewProjection : lightProjection[min(view - FIRST_SHADOW_VIEW, 3u)];
}

// Whether a box is in view, the camera seeing it lowered by the curve of the Earth.
bool inView(float3 center, float3 extent, uint view, float4x4 projection) {
    if (view < FIRST_SHADOW_VIEW) center = bent(center);
    float4 planes[6] = {
        projection[3] + projection[0], projection[3] - projection[0],
        projection[3] + projection[1], projection[3] - projection[1],
        projection[2], projection[3] - projection[2]
    };
    [unroll] for (uint planeIndex = 0; planeIndex < 6; ++planeIndex) {
        float4 plane = planes[planeIndex];
        if (dot(plane, float4(center, 1)) + dot(abs(plane.xyz), extent) < 0) return false;
    }
    return true;
}

bool beyondShadowReach(uint view, float distanceSquared) {
    return view - FIRST_SHADOW_VIEW == LAST_CASCADE
        && distanceSquared > LAST_CASCADE_REACH_METERS * LAST_CASCADE_REACH_METERS;
}

// Whether a stand may have a tree to draw, which is tested for all of its trees at once.
bool standSeen(Stand stand, uint view, float4x4 projection) {
    float3 extent = stand.extent + standReach;
    if (!inView(stand.center, extent, view, projection)) return false;
    float3 closest = max(abs(stand.center - camera.xyz) - extent, 0);
    return !(view >= FIRST_SHADOW_VIEW && beyondShadowReach(view, dot(closest, closest)));
}

// The level of a tree, or CULLED: where each level of the tree gives way to the next, then where
// the cards give way to the triangle, by its own distance to the camera.
uint classify(float4 tree, uint view, float4x4 projection) {
    float3 center = tree.xyz + float3(0, centerHeight * tree.w, 0);
    float3 extent = tree.w * float3(halfWidth, halfHeight, halfWidth) + float3(0, GROUNDING_SLACK_METERS, 0);
    if (!inView(center, extent, view, projection)) return CULLED;
    float3 offset = center - camera.xyz;
    float distanceSquared = dot(offset, offset);
    bool shadow = view >= FIRST_SHADOW_VIEW;
    if (shadow && beyondShadowReach(view, distanceSquared)) return CULLED;
    float ends[4] = { nearEnds.x, nearEnds.y, farEnds.x, shadow ? min(farEnds.y, cardsShadowEnd) : farEnds.y };
    [unroll] for (uint level = 0; level < 3; ++level) {
        if (distanceSquared < ends[level] * ends[level]) return level + 1;
    }
    return distanceSquared < ends[3] * ends[3] ? CARDS_LOD + 1 : FAR_LOD + 1;
}

uint countsIndex(uint view, uint level, uint stand) {
    return (view * LODS + level) * standCount + stand;
}

// The sums of the levels of each view come after the counts of the stands.
uint sumIndex(uint view, uint level) {
    return VIEWS * LODS * standCount + view * LODS + level;
}

[numthreads(THREADS, 1, 1)]
void count_forest(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint standIndex = group.x;
    uint view = group.y;
    if (lane < LODS) levelCounts[lane] = 0;
    GroupMemoryBarrierWithGroupSync();
    Stand stand = stands[standIndex];
    float4x4 projection = viewProjectionOf(view);
    if (standSeen(stand, view, projection)) {
        for (uint i = lane; i < stand.count; i += THREADS) {
            uint level = classify(trees[stand.first + i], view, projection);
            if (level != CULLED) InterlockedAdd(levelCounts[level - 1], 1);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane < LODS) counts[countsIndex(view, lane, standIndex)] = levelCounts[lane];
}

[numthreads(SCAN_THREADS, 1, 1)]
void scan_forest(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint view = group.x;
    uint level = group.y;
    uint perThread = (standCount + SCAN_THREADS - 1) / SCAN_THREADS;
    uint begin = min(lane * perThread, standCount);
    uint end = min(begin + perThread, standCount);
    uint sum = 0;
    for (uint first = begin; first < end; ++first) sum += counts[countsIndex(view, level, first)];
    segmentSums[lane] = sum;
    GroupMemoryBarrierWithGroupSync();
    if (lane == 0) {
        uint total = 0;
        for (uint segment = 0; segment < SCAN_THREADS; ++segment) {
            uint segmentSum = segmentSums[segment];
            segmentSums[segment] = total;
            total += segmentSum;
        }
        counts[sumIndex(view, level)] = total;
    }
    GroupMemoryBarrierWithGroupSync();
    uint run = segmentSums[lane];
    for (uint next = begin; next < end; ++next) {
        uint index = countsIndex(view, level, next);
        uint count = counts[index];
        counts[index] = run;
        run += count;
    }
}

[numthreads(THREADS, 1, 1)]
void scatter_forest(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint standIndex = group.x;
    uint view = group.y;
    // Where the next tree of each level goes: the list of the view, the lists of the levels before
    // this one, the trees of the stands before this one.
    if (lane < LODS) {
        uint start = view * treeCount;
        for (uint before = 0; before < lane; ++before) start += counts[sumIndex(view, before)];
        if (standIndex == 0) {
            uint indices = lane < CARDS_LOD ? meshIndices[lane] : farIndices[lane - CARDS_LOD];
            uint command = (view * LODS + lane) * COMMAND_BYTES;
            draws.Store4(command, uint4(start, indices, counts[sumIndex(view, lane)], 0));
            draws.Store2(command + 16, uint2(0, 0));
        }
        levelCounts[lane] = start + counts[countsIndex(view, lane, standIndex)];
    }
    GroupMemoryBarrierWithGroupSync();
    Stand stand = stands[standIndex];
    float4x4 projection = viewProjectionOf(view);
    if (!standSeen(stand, view, projection)) return;
    for (uint chunk = 0; chunk < stand.count; chunk += THREADS) {
        uint index = chunk + lane;
        uint level = CULLED;
        if (index < stand.count) level = classify(trees[stand.first + index], view, projection);
        chunkLods[lane] = level;
        GroupMemoryBarrierWithGroupSync();
        if (level != CULLED) {
            // The trees of the chunk that come before this one in the same level.
            uint rank = 0;
            for (uint other = 0; other < lane; ++other) rank += chunkLods[other] == level;
            treeList[levelCounts[level - 1] + rank] = stand.first + index;
        }
        GroupMemoryBarrierWithGroupSync();
        if (lane < LODS) {
            uint added = 0;
            for (uint other = 0; other < THREADS; ++other) added += chunkLods[other] == lane + 1;
            levelCounts[lane] += added;
        }
        GroupMemoryBarrierWithGroupSync();
    }
}

// The draw of each material of each level of a model: the copies that the view has at the level,
// which scan_forest counted.
[numthreads(1, 1, 1)]
void parts_forest(uint3 group : SV_GroupID) {
    uint part = group.x;
    uint view = group.y;
    uint3 run = parts[part];
    uint start = view * treeCount;
    for (uint before = 0; before < run.x; ++before) start += counts[sumIndex(view, before)];
    uint command = (part * VIEWS + view) * COMMAND_BYTES;
    draws.Store4(command, uint4(start, run.z, counts[sumIndex(view, run.x)], run.y));
    draws.Store2(command + 16, uint2(0, 0));
}
