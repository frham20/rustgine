#include "road_lift.hlsli"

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
// A corner that the depth clip drops.
static const float4 DROPPED = float4(0, 0, -1, 1);

float2 viewSize() { return float2(terrainParams.w, terrainParams.y); }

// Cuts off what is too close to the eye. Returns whether something is left.
bool cutLine(inout float4 a, inout float4 b) {
    if (a.w < NEAREST && b.w < NEAREST) return false;
    if (a.w < NEAREST) a = lerp(a, b, (NEAREST - a.w) / (b.w - a.w));
    if (b.w < NEAREST) b = lerp(b, a, (NEAREST - b.w) / (a.w - b.w));
    return true;
}

// The direction of a line in the picture, whose Y goes up.
float2 directionOnScreen(float4 a, float4 b) {
    float2 along = (b.xy / b.w - a.xy / a.w) * viewSize();
    float span = length(along);
    return span > 1e-4 ? along / span : float2(1, 0);
}

// The colours are sRGB, as the interface's: puts them at the interface white of an HDR
// picture.
float3 shown(float3 rgb) {
    if (guideGain <= 0) return rgb;
    return guideGain * lerp(rgb / 12.92, pow((rgb + 0.055) / 1.055, 2.4), step(0.04045, rgb));
}

Pixel guide_vs(Vertex vertex) {
    Pixel output;
    output.color = vertex.color;
    float core = 0.5 * vertex.shape.z;
    float edge = core + HALO;
    output.stroke = float3(vertex.shape.x * edge, core, edge);
    float4 a = projectView(vertex.from);
    float4 b = projectView(vertex.to);
    if (!cutLine(a, b)) {
        output.position = DROPPED;
        return output;
    }
    float2 size = viewSize();
    float2 along = directionOnScreen(a, b);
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
    color.rgb = shown(color.rgb);
    return color;
}

// The marks of the road tools.

// `RoadMark` of src/renderer/road_marks.rs: a line between two places of the roads, or a dot.
struct RoadMark {
    float3 from;
    float width;
    float3 to;
    float outline;
    float2 fromAcross;
    float2 toAcross;
    float4 color;
    float side;
    float behind;
    float round;
    float unused;
};
StructuredBuffer<RoadMark> roadMarks : register(t2);

// The depth of the land and of the roads alone, without what stands on them.
Texture2D<float> groundDepth : register(t0);

static const float OUTLINE_ALPHA = 0.6;

struct MarkPixel {
    float4 position : SV_Position;
    // How far the pixel is from the middle of the mark, in pixels: across a line, or both ways
    // for a dot.
    float2 away : TEXCOORD0;
    // What a pixel of `away` is in the picture, whose Y goes down: along X, then along Y.
    nointerpolation float4 axes : TEXCOORD1;
    nointerpolation uint mark : TEXCOORD2;
};

float4 projectOnRoad(float3 middle, float2 across, float side) {
    float3 world = middle;
    world.xz += side * across;
    world.y += deckLift(middle, across);
    return projectView(world);
}

MarkPixel guide_road_vs(uint corner : SV_VertexID, uint id : SV_InstanceID) {
    static const float2 CORNERS[6] = {
        float2(-1, 0), float2(1, 0), float2(1, 1), float2(-1, 0), float2(1, 1), float2(-1, 1),
    };
    RoadMark mark = roadMarks[id];
    MarkPixel o = (MarkPixel)0;
    o.mark = id;
    float4 a = projectOnRoad(mark.from, mark.fromAcross, mark.side);
    float4 b = mark.round > 0 ? a : projectOnRoad(mark.to, mark.toAcross, mark.side);
    if (!cutLine(a, b)) {
        o.position = DROPPED;
        return o;
    }
    float2 at = CORNERS[corner];
    // Half a pixel more, for the edge to fade.
    float reach = 0.5 * mark.width + mark.outline + 0.5;
    float2 along = directionOnScreen(a, b);
    float2 across = float2(-along.y, along.x);
    o.away = float2(at.x * reach, mark.round > 0 ? (2 * at.y - 1) * reach : 0);
    o.axes = float4(across.x, -across.y, along.x, -along.y);
    float4 end = at.y > 0.5 ? b : a;
    float2 ndc = end.xy / end.w + (across * o.away.x + along * o.away.y) * 2 / viewSize();
    o.position = float4(ndc * end.w, end.z, end.w);
    return o;
}

// Whether the land is in front of the middle of the mark. That place counts for the whole
// width, since the ground beside it in the picture can be much nearer.
bool isBehindLand(MarkPixel input) {
    float2 middle = input.position.xy - input.away.x * input.axes.xy - input.away.y * input.axes.zw;
    // The middle can be off screen: the nearest pixel of the edge then tells.
    // The depth is that of the scene, which is smaller than the view when it is upscaled.
    uint2 size;
    groundDepth.GetDimensions(size.x, size.y);
    float2 scale = size / viewSize();
    int2 last = int2(size) - 1;
    // The farthest of the ground around it: seen at a low angle, one pixel is many metres.
    static const int2 AROUND[5] = { int2(0, 0), int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1) };
    float ground = 1e9;
    for (uint i = 0; i < 5; ++i) {
        int2 pixel = clamp(int2(floor(middle * scale)) + AROUND[i], 0, last);
        ground = min(ground, groundDepth.Load(int3(pixel, 0)));
    }
    // The depth is a constant divided by the distance. The ground beside the road can be a
    // little higher than the deck.
    float away = input.position.w;
    float margin = 1 + 0.01 * away;
    return ground * (away - margin) > input.position.z * away;
}

float4 guide_road_ps(MarkPixel input) : SV_Target {
    RoadMark mark = roadMarks[input.mark];
    float distance = length(input.away);
    float core = 0.5 * mark.width;
    // The mark over its outline.
    float2 alpha = float2(mark.color.a, OUTLINE_ALPHA)
        * saturate(float2(core, core + mark.outline) + 0.5 - distance);
    if (isBehindLand(input)) alpha *= mark.behind;
    float whole = alpha.x + alpha.y * (1 - alpha.x);
    return float4(shown(mark.color.rgb) * alpha.x / max(whole, 1e-4), whole);
}
