// Works out the normals of the ground from its heights, then their mips, within the
// rectangle of the texture that an edit changed.
cbuffer Rectangle : register(b0) {
    uint2 origin;
    uint2 size;
    float spacing; // Metres between two heights.
};
Texture2D<float> heights : register(t0);
Texture2D<float2> finer : register(t0);
RWTexture2D<float2> normals : register(u0);

// The normal of the cell between four heights.
[numthreads(8, 8, 1)]
void terrain_normals(uint2 id : SV_DispatchThreadID) {
    if (any(id >= size)) return;
    uint3 p = uint3(origin + id, 0);
    float a = heights.Load(p), b = heights.Load(p + uint3(1, 0, 0));
    float c = heights.Load(p + uint3(0, 1, 0)), d = heights.Load(p + uint3(1, 1, 0));
    float2 slope = 0.5 * float2(b - a + d - c, c - a + d - b) / spacing;
    normals[p.xy] = -slope / sqrt(1 + dot(slope, slope));
}

[numthreads(8, 8, 1)]
void terrain_normal_mip(uint2 id : SV_DispatchThreadID) {
    if (any(id >= size)) return;
    uint2 p = origin + id;
    uint3 from = uint3(2 * p, 0);
    normals[p] = 0.25 * (finer.Load(from) + finer.Load(from + uint3(1, 0, 0))
                       + finer.Load(from + uint3(0, 1, 0)) + finer.Load(from + uint3(1, 1, 0)));
}
