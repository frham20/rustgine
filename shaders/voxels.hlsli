// A level of voxels of a model is drawn as one box around its grid: the pixel shader walks
// the boxes of the grid along the ray of its pixel, up to the first that is a voxel. The
// colours of the grid are a picture that holds its slices along `z`, side by side and row
// after row, its alpha 1 in a voxel (`models/voxels.rs`). `grid` is the number of boxes
// across, up and along, then the number of slices side by side.

// The least that the normal of a face lit as the surface leans out of the face, so that
// the face does not take its own shadow, which is looked up a little along the normal.
static const float VOXEL_LEAST_OUTWARD = 0.2;

// Walks the grid of the box from `least` to `most` along the ray `from + way * t`, from
// `first` on. Returns whether a voxel is met: where, at which `t`, and the face of it
// that the ray enters by.
bool marched(Texture2D<float4> colours, float3 least, float3 most, uint4 grid, float3 from, float3 way,
             float first, out float t, out int2 texel, out float3 face) {
    t = 0;
    texel = 0;
    face = 0;
    int3 counts = int3(grid.xyz);
    float3 cell = (most - least) / float3(counts);
    // In boxes of the grid, along a ray that moves on every axis, if only a little.
    float3 o = (from - least) / cell, d = way / cell;
    d += (1 - step(1e-8, abs(d))) * 1e-8;
    float3 inverse = 1 / d;
    float3 one = -o * inverse, other = (float3(counts) - o) * inverse;
    float3 entries = min(one, other), exits = max(one, other);
    float enter = max(max(entries.x, entries.y), max(entries.z, first));
    float leave = min(exits.x, min(exits.y, exits.z));
    if (!(enter < leave)) return false;
    // A ray that starts in a voxel, as that of a camera which is in one, sees out of it.
    bool buried = enter > max(entries.x, max(entries.y, entries.z));

    int3 toward = int3(sign(d));
    int3 at = clamp(int3(floor(o + d * enter)), 0, counts - 1);
    float3 next = (float3(at) + step(0, d) - o) * inverse;
    float3 delta = abs(inverse);
    float3 axis = entries.x >= entries.y && entries.x >= entries.z ? float3(1, 0, 0)
        : (entries.y >= entries.z ? float3(0, 1, 0) : float3(0, 0, 1));
    t = enter;
    uint boxes = grid.x + grid.y + grid.z + 1;
    [loop] for (uint i = 0; i < boxes; i++) {
        texel = int2(at.x + counts.x * (at.z % int(grid.w)), at.y + counts.y * (at.z / int(grid.w)));
        bool voxel = colours.Load(int3(texel, 0)).a > 0.5;
        if (voxel && !buried) {
            face = -float3(toward) * axis;
            return true;
        }
        buried = buried && voxel;
        axis = next.x <= next.y && next.x <= next.z ? float3(1, 0, 0)
            : (next.y <= next.z ? float3(0, 1, 0) : float3(0, 0, 1));
        t = dot(next, axis);
        next += delta * axis;
        at += toward * int3(axis);
        if (any(at < 0) || any(at >= counts)) return false;
    }
    return false;
}

// The box and the grid that the two ends of a diagonal of it and its numbers give, as the
// vertices of a level of voxels hold them.
uint4 voxelGrid(float2 code) {
    uint2 numbers = uint2(code);
    return uint4(numbers.x % 256, numbers.x / 256, numbers.y % 256, numbers.y / 256);
}

// The normal of a face of a voxel that is lit as the surface that it stands for, of which
// `texel` of the picture of the normals holds that, in the space of the model. It is bent
// out of the face if it leans behind it. Without one, the normal of the face.
float3 voxelNormal(float3 texel, float3 face) {
    float3 n = texel * 2 - 1;
    if (dot(n, n) < 0.25) return face;
    n = normalize(n);
    return n + face * max(VOXEL_LEAST_OUTWARD - dot(n, face), 0);
}
