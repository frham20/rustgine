// The waves of the open sea, from their spectrum (`src/ocean.rs`) to the textures that the
// surface is drawn from (`ocean.hlsli`), once a frame: the spectrum at the time of the
// frame, its inverse Fourier transform by rows then by columns, the displacement and the
// slopes that the transform gives, and the smaller levels of both.

static const uint SIZE = 256; // Waves along a side of a cascade, as `SIZE` in `ocean.rs`.
static const uint STAGES = 8; // log2(SIZE).
static const uint CASCADES = 3;
static const float TAU = 6.28318530718;
static const float GRAVITY = 9.81;

cbuffer Ocean : register(b0) {
    float4 patches;   // Side of each cascade in metres, then the depth that bounds the waves.
    float time;       // On the clock of the sea, below `period`.
    float period;     // The waves repeat after it.
    float choppiness;
    float foamFade;   // Share of the foam that is left since the last step.
    float3 foamFrom;  // For each cascade, the area of the surface, as a share of its area at
                      // rest, under which it foams.
    uint current;     // First slice of the displacement that is written, 0 or CASCADES.
    float3 foamGain;
    uint previous;    // First slice of the one of the last step, for its foam.
    uint level;       // The level that `ocean_downsample` makes the next one of.
};

// For each cascade, the amplitude of each wave and that of the opposite one.
StructuredBuffer<float4> amplitudes : register(t0);
// Two slices for each cascade, two complex numbers a texel: what is transformed.
RWTexture2DArray<float4> waves : register(u0);
// Displacement along x, height, displacement along z and foam; then the last step's.
RWTexture2DArray<float4> displacement : register(u1);
// Slope along x and z, then their squares, whose means tell how rough what a pixel sees is.
RWTexture2DArray<float4> slopes : register(u2);
RWTexture2DArray<float4> smallerDisplacement : register(u3);
RWTexture2DArray<float4> smallerSlopes : register(u4);

float2 multiply(float2 a, float2 b) {
    return float2(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

// Two real signals in one complex one: the transform of `a + i b` has `a` as its real part
// and `b` as its imaginary one, when the transforms of both are real.
float2 both(float2 a, float2 b) {
    return float2(a.x - b.y, a.y + b.x);
}

[numthreads(8, 8, 1)]
void ocean_spectrum(uint3 id : SV_DispatchThreadID) {
    uint cascade = id.z;
    int2 index = int2(id.xy);
    index -= int(SIZE) * (index >= int(SIZE / 2));
    float2 k = float2(index) * (TAU / patches[cascade]);
    float wavenumber = length(k);
    float2 direction = wavenumber > 0 ? k / wavenumber : 0;
    // The frequency, brought to the nearest whole multiple of that of the period.
    float omega = sqrt(GRAVITY * wavenumber * tanh(min(wavenumber * patches.w, 20.0)));
    float turns = floor(omega * period / TAU);
    float phase = TAU * frac(turns * (time / period));
    float2 spin = float2(cos(phase), sin(phase));
    float4 a = amplitudes[(cascade * SIZE + id.y) * SIZE + id.x];
    float2 h = multiply(a.xy, float2(spin.x, -spin.y)) + multiply(float2(a.z, -a.w), spin);
    float2 ih = float2(-h.y, h.x);
    float2 moveX = ih * direction.x, moveZ = ih * direction.y;
    float2 slopeX = ih * k.x, slopeZ = ih * k.y;
    float2 stretchX = -h * k.x * direction.x;
    float2 stretchZ = -h * k.y * direction.y;
    float2 shear = -h * k.x * direction.y;
    waves[uint3(id.xy, 2 * cascade)] = float4(both(moveX, moveZ), both(h, shear));
    waves[uint3(id.xy, 2 * cascade + 1)] = float4(both(slopeX, slopeZ), both(stretchX, stretchZ));
}

// One line of the transform at a time, in the memory of its group (Stockham, radix 2).
groupshared float4 lines[2][SIZE];

void transform(uint thread) {
    for (uint stage = 0; stage < STAGES; ++stage) {
        uint half = 1u << stage; // Length of the transforms that this stage joins.
        uint from = stage & 1;
        uint place = thread & (half - 1);
        float angle = TAU * place / (2 * half);
        float2 twiddle = float2(cos(angle), sin(angle));
        float4 a = lines[from][thread];
        float4 b = lines[from][thread + SIZE / 2];
        b = float4(multiply(b.xy, twiddle), multiply(b.zw, twiddle));
        uint to = (thread - place) * 2 + place;
        lines[1 - from][to] = a + b;
        lines[1 - from][to + half] = a - b;
        GroupMemoryBarrierWithGroupSync();
    }
}

[numthreads(SIZE / 2, 1, 1)]
void ocean_rows(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    [unroll] for (uint i = 0; i < 2; ++i) {
        uint x = thread + i * SIZE / 2;
        lines[0][x] = waves[uint3(x, group.x, group.y)];
    }
    GroupMemoryBarrierWithGroupSync();
    transform(thread);
    // An even number of stages leaves the result where it began.
    [unroll] for (uint j = 0; j < 2; ++j) {
        uint x = thread + j * SIZE / 2;
        waves[uint3(x, group.x, group.y)] = lines[0][x];
    }
}

[numthreads(SIZE / 2, 1, 1)]
void ocean_columns(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    [unroll] for (uint i = 0; i < 2; ++i) {
        uint y = thread + i * SIZE / 2;
        lines[0][y] = waves[uint3(group.x, y, group.y)];
    }
    GroupMemoryBarrierWithGroupSync();
    transform(thread);
    [unroll] for (uint j = 0; j < 2; ++j) {
        uint y = thread + j * SIZE / 2;
        waves[uint3(group.x, y, group.y)] = lines[0][y];
    }
}

[numthreads(8, 8, 1)]
void ocean_assemble(uint3 id : SV_DispatchThreadID) {
    uint cascade = id.z;
    float4 a = waves[uint3(id.xy, 2 * cascade)];      // Move x, move z, height, shear.
    float4 b = waves[uint3(id.xy, 2 * cascade + 1)]; // Slope x and z, stretch x and z.
    float2 stretch = 1 + choppiness * b.zw;
    float shear = choppiness * a.w;
    // The area of the surface here, as a share of its area at rest: where waves fold
    // over, it goes to zero and below, and that is where they break.
    float area = stretch.x * stretch.y - shear * shear;
    float foam = displacement[uint3(id.xy, previous + cascade)].a * foamFade;
    foam = max(foam, saturate((foamFrom[cascade] - area) * foamGain[cascade]));
    displacement[uint3(id.xy, current + cascade)] =
        float4(choppiness * a.x, a.z, choppiness * a.y, foam);
    float2 slope = b.xy / max(stretch, 0.25);
    slopes[uint3(id.xy, cascade)] = float4(slope, slope * slope);
}

[numthreads(8, 8, 1)]
void ocean_downsample(uint3 id : SV_DispatchThreadID) {
    uint cascade = id.z;
    if (any(id.xy >= (SIZE >> (level + 1)))) return;
    uint2 p = id.xy * 2;
    float4 moved = 0, slope = 0;
    [unroll] for (uint i = 0; i < 4; ++i) {
        uint2 at = p + uint2(i & 1, i >> 1);
        moved += displacement[uint3(at, current + cascade)];
        slope += slopes[uint3(at, cascade)];
    }
    smallerDisplacement[uint3(id.xy, current + cascade)] = 0.25 * moved;
    smallerSlopes[uint3(id.xy, cascade)] = 0.25 * slope;
}
