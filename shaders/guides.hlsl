#include "lighting.hlsli"

// Zero for an SDR picture, else the interface white in units of 80 nits.
cbuffer GuidePass : register(b1) { float guideGain; }

// Every line is a quad. Its core has the colour of the line, and one pixel of dark
// halo runs along each side of it, which keeps it readable over any ground.
static const float HALO = 1.0;
static const float HALO_ALPHA = 0.55;

// One corner of the quad that a line is drawn as.
struct Vertex {
    float3 from : POSITION0;
    float3 to : POSITION1;
    // Which side of the line this corner is on (-1 or 1), whether it is at the
    // end (1) or at the start (0), and how wide the core of the line is in pixels.
    float3 shape : TEXCOORD;
    float4 color : COLOR;
};

struct Pixel {
    float4 position : SV_Position;
    // The distance from the middle of the line in pixels, the half width of the
    // core and the half width of the quad.
    float3 stroke : TEXCOORD;
    float4 color : COLOR;
};

// Closer than this to the eye a point is not drawn: the line is cut there.
static const float NEAREST = 0.02;

Pixel guide_vs(Vertex vertex) {
    Pixel output;
    output.color = vertex.color;
    float core = 0.5 * vertex.shape.z;
    float edge = core + HALO;
    output.stroke = float3(vertex.shape.x * edge, core, edge);
    float4 a = projectView(vertex.from);
    float4 b = projectView(vertex.to);
    if (a.w < NEAREST && b.w < NEAREST) {
        // Behind the camera: a corner that the depth clip drops.
        output.position = float4(0, 0, -1, 1);
        return output;
    }
    if (a.w < NEAREST) a = lerp(a, b, (NEAREST - a.w) / (b.w - a.w));
    if (b.w < NEAREST) b = lerp(b, a, (NEAREST - b.w) / (a.w - b.w));
    float2 size = float2(terrainParams.w, terrainParams.y);
    float2 along = (b.xy / b.w - a.xy / a.w) * size;
    float span = length(along);
    along = span > 1e-4 ? along / span : float2(1, 0);
    float4 end = vertex.shape.y > 0.5 ? b : a;
    float2 offset = float2(-along.y, along.x) * output.stroke.x;
    float2 ndc = end.xy / end.w + offset * 2 / size;
    output.position = float4(ndc * end.w, end.z, end.w);
    return output;
}

float4 guide_ps(Pixel input) : SV_Target {
    float distance = abs(input.stroke.x);
    // From the colour to the halo across the edge of the core, and from the halo
    // to nothing across the edge of the quad.
    float4 color = lerp(input.color, float4(0, 0, 0, HALO_ALPHA), saturate(distance - input.stroke.y + 0.5));
    color.a *= saturate(input.stroke.z - distance + 0.5);
    if (guideGain > 0) {
        // The colours are sRGB, as the interface's: put them at the interface white.
        float3 rgb = color.rgb;
        color.rgb = guideGain * lerp(rgb / 12.92, pow((rgb + 0.055) / 1.055, 2.4), step(0.04045, rgb));
    }
    return color;
}
