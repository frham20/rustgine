cbuffer Overlay : register(b0) {
    float2 scale;
    float2 offset;
    float hdr; // Zero for SDR, else the interface white in units of 80 nits.
    uint userTexture;
};

Texture2D<float4> atlas : register(t0);
SamplerState atlasSampler : register(s0);

struct Vertex {
    float2 position : POSITION;
    float2 uv : TEXCOORD;
    float4 color : COLOR;
};

struct Pixel {
    float4 position : SV_Position;
    float2 uv : TEXCOORD;
    float4 color : COLOR;
};

Pixel imgui_vs(Vertex vertex) {
    Pixel output;
    output.position = float4(vertex.position * scale + offset, 0, 1);
    output.uv = vertex.uv;
    output.color = vertex.color;
    return output;
}

float4 imgui_ps(Pixel input) : SV_Target {
    float4 texel = atlas.Sample(atlasSampler, input.uv);
    // Images that the application renders are already encoded for the swap chain.
    if (userTexture != 0) return float4(texel.rgb, input.color.a);
    float4 color = input.color * texel;
    float3 rgb = color.rgb;
    if (hdr > 0.0) {
        // Convert Dear ImGui's sRGB style colors to scRGB at the interface white.
        rgb = hdr * lerp(rgb / 12.92, pow((rgb + 0.055) / 1.055, 2.4), step(0.04045, rgb));
    }
    return float4(rgb, color.a);
}
