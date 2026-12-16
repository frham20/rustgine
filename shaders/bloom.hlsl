// The light that a lens spreads around bright places: the picture is halved
// level after level, then the levels are added back up, each one blurred.
cbuffer BloomPass : register(b1) { uint bloomTarget; } // Width, then height in the high half.
Texture2D<float4> source : register(t0);
SamplerState clampSampler : register(s3);

float2 targetUv(float2 pixel) {
    return pixel / float2(bloomTarget & 0xffff, bloomTarget >> 16);
}

float3 taken(float2 uv) {
    // A single texel of the Sun or of a glitter must not blink in the chain.
    return min(source.SampleLevel(clampSampler, uv, 0).rgb, 150.0);
}

// Thirteen taps in five overlapping boxes, which keeps small bright points
// steady while the camera moves.
float4 bloom_down_ps(float4 position : SV_Position) : SV_Target {
    float width, height;
    source.GetDimensions(width, height);
    float2 t = 1.0 / float2(width, height);
    float2 uv = targetUv(position.xy);
    float3 inner = taken(uv + t * float2(-1, -1)) + taken(uv + t * float2(1, -1))
                 + taken(uv + t * float2(-1, 1)) + taken(uv + t * float2(1, 1));
    float3 centre = taken(uv);
    float3 edges = taken(uv + t * float2(-2, 0)) + taken(uv + t * float2(2, 0))
                 + taken(uv + t * float2(0, -2)) + taken(uv + t * float2(0, 2));
    float3 corners = taken(uv + t * float2(-2, -2)) + taken(uv + t * float2(2, -2))
                   + taken(uv + t * float2(-2, 2)) + taken(uv + t * float2(2, 2));
    return float4(inner * 0.125 + centre * 0.125 + edges * 0.0625 + corners * 0.03125, 1);
}

// Blended onto the level above: a tent of the smaller level.
float4 bloom_up_ps(float4 position : SV_Position) : SV_Target {
    float width, height;
    source.GetDimensions(width, height);
    float2 t = 1.0 / float2(width, height);
    float2 uv = targetUv(position.xy);
    float3 sum = 0;
    [unroll] for (int y = -1; y <= 1; ++y) {
        [unroll] for (int x = -1; x <= 1; ++x) {
            sum += source.SampleLevel(clampSampler, uv + t * float2(x, y), 0).rgb
                 * (x == 0 ? 2 : 1) * (y == 0 ? 2 : 1);
        }
    }
    return float4(sum / 16, 1);
}
