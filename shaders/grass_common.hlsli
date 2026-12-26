struct Patch {
    float2 center;
    float radius;
    float height;
    uint seed;
    float bladeCount;
    float fade;
    float widthScale;
    uint firstBlade; // The first blade of a mesh group's patch; bladeCount ends it.
};

static const uint MAX_BLADES = 32;
// The blades of one mesh shader group, a part of a patch of MAX_BLADES. Groups with a
// small output are drawn far faster: the same blades in groups of 32 take three times as
// long.
static const uint MESH_BLADES = 8;
static const uint TRIANGLES_PER_BLADE = 6;
static const uint MESH_GROUPS_X = 1024;

uint hash(uint value) {
    value ^= value >> 16;
    value *= 0x7feb352d;
    value ^= value >> 15;
    value *= 0x846ca68b;
    return value ^ (value >> 16);
}
