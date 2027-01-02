// The surface of the open sea with its waves: squares of cells around the camera, each
// level of them twice as large and as coarse as the one before (`select_nodes` in
// `ocean.rs`), moved by the waves. Its pixels give the water target the normal of the
// waves, and a second target what the waves moved since the last frame.
#include "terrain_surface.hlsli"
#include "ocean.hlsli"

static const uint CELLS = 32;         // Cells along a side of a square, as `CELLS` in `ocean.rs`.
static const float SQUARE_REACH = 6;  // As `SQUARE_REACH` in `ocean.rs`.

// The depth of the water beyond the map, over a square of `1 / oceanPatch.w` metres.
Texture2D<float> shoreDepth : register(t352);

// The depth of the water over the bed at a place, in metres: from the ground of the map,
// and from `shoreDepth` beyond it.
float seaDepth(float2 xz) {
    float half = 0.5 * terrainGrid.x * terrainParams.x;
    if (any(abs(xz) > half)) {
        return shoreDepth.SampleLevel(landformSampler, xz * oceanPatch.w + 0.5, 0);
    }
    float2 place = gridPlace(xz);
    int2 i = int2(place);
    float2 t = place - i;
    float near = lerp(sampleHeight(i), sampleHeight(i + int2(1, 0)), t.x);
    float far = lerp(sampleHeight(i + int2(0, 1)), sampleHeight(i + int2(1, 1)), t.x);
    return lakeLevel - lerp(near, far, t.y);
}

struct SeaVertex {
    float4 position : SV_Position;
    float3 world : WORLD;
    float2 rest : REST;          // Where the water lies when it is still.
    float3 damping : DAMPING;    // What the depth leaves of the waves of each cascade.
    float3 moved : MOVED;        // Where it was at the last frame, from where it is.
};

// `square` is the corner of a square of the grid, then its side.
SeaVertex sea_vs(float4 square : SQUARE, uint vertex : SV_VertexID) {
    float2 grid = float2(vertex % (CELLS + 1), vertex / (CELLS + 1));
    float cell = square.z / CELLS;
    float2 rest = square.xy + grid * cell;
    // Toward the far side of its range, the vertices that the next level leaves out
    // slide onto those that it keeps.
    float away = distance(camera.xyz, float3(rest.x, lakeLevel, rest.y));
    float morph = saturate(away / (SQUARE_REACH * square.z) * 4 - 3);
    rest -= frac(grid * 0.5) * 2 * cell * morph;
    float spacing = cell * (1 + morph);

    SeaVertex output;
    output.rest = rest;
    // A wave feels the bed once the water is shallow beside its length.
    float depth = seaDepth(rest);
    output.damping = float3(smoothstep(0, 8, depth), smoothstep(0, 2.5, depth),
                            smoothstep(0, 0.6, depth));
    float3 now = 0, before = 0;
    uint current = uint(oceanState.x);
    for (uint c = 0; c < OCEAN_CASCADES; ++c) {
        // The level whose texels are as far apart as the vertices.
        float mip = max(log2(spacing * OCEAN_SIZE / oceanPatch[c]), 0);
        float2 uv = rest / oceanPatch[c];
        now += output.damping[c]
             * oceanDisplacement.SampleLevel(oceanLinear, float3(uv, current + c), mip).xyz;
        before += output.damping[c]
                * oceanDisplacement.SampleLevel(oceanLinear, float3(uv, OCEAN_CASCADES - current + c), mip).xyz;
    }
    output.world = float3(rest.x, lakeLevel, rest.y) + now;
    output.position = projectView(output.world);
    output.moved = before - now;
    return output;
}

// Bright along the lines where noise crosses its middle, and its mean where a pixel
// is too wide to tell.
float foamRidges(float2 p) {
    float weight = noiseWeight(length(fwidth(p)));
    return lerp(0.68, 1 - abs(2 * mottling(p) - 1), weight);
}

// The foam at `seen` on the water that lies at `place` when still, from what is left of
// where its waves broke, torn into lace where a pixel can tell. The lace is drawn where
// the water is seen: where the waves fold over, their places at rest are all smeared.
float seaFoam(float2 place, float2 seen, float3 damping) {
    // The shortest waves break in specks: only part of them shows.
    static const float3 SHARE = float3(1.0, 0.8, 0.35);
    float cover = 0;
    for (uint c = 0; c < OCEAN_CASCADES; ++c) {
        float3 at = float3(place / oceanPatch[c], uint(oceanState.x) + c);
        cover += SHARE[c] * damping[c] * oceanDisplacement.Sample(oceanAnisotropic, at).a;
    }
    cover = saturate(cover);
    // Each octave of the lace is turned its own way, and all are bent, so that the
    // lattice of the noise does not show.
    float2 bent = seen + 0.9 * (float2(mottling(seen * 0.7), mottling(seen * 0.7 + 31.5)) - 0.5);
    float2 turned = float2(0.8 * bent.x - 0.6 * bent.y, 0.6 * bent.x + 0.8 * bent.y);
    float2 across = float2(0.28 * bent.x - 0.96 * bent.y, 0.96 * bent.x + 0.28 * bent.y);
    float lace = 0.45 * foamRidges(turned * 0.45) + 0.35 * foamRidges(across * 1.3)
               + 0.2 * foamRidges(bent * 4.1);
    // The thinner the foam, the fewer places of the lace hold any, and the fainter.
    float threshold = 0.98 - 0.5 * cover;
    float torn = smoothstep(threshold - 0.1, threshold + 0.2, lace)
               * saturate(4 * cover) * (0.45 + 0.45 * cover);
    return lerp(0.6 * cover, torn, noiseWeight(1.3 * length(fwidth(seen))));
}

struct SeaPixel {
    float4 water : SV_Target0;  // As `waterSurface` in `water.hlsli`, its foam as a
                                // negative kind.
    float4 moved : SV_Target1;  // What the waves moved since the last frame, then the
                                // variance of the slopes that the normal does not hold.
};

SeaPixel sea_ps(SeaVertex input) {
    SeaSlope sea = seaSlope(input.rest, input.damping);
    float3 n = seaNormal(sea.slope);
    SeaPixel output;
    output.water = float4(n.x, n.z, input.position.w, -seaFoam(input.rest, input.world.xz, input.damping));
    output.moved = float4(input.moved, sea.variance);
    return output;
}
