#include "preview.hlsli"
#include "billboard.hlsli"

// The tree of the tree editor, lit by one Sun, the edges of its triangles, or its
// skeleton.

cbuffer Draw : register(b1) {
    uint needles;
};
// The picture on the cards, its colour in linear light with the coverage, then
// the colour of the bark and its normals in tangent space. Of a billboard, the
// last two are the sides and the light of its atlas.
Texture2D<float4> cards : register(t0);
Texture2D<float4> barkColor : register(t1);
Texture2D<float4> barkNormal : register(t2);
SamplerState linearClamp : register(s0);
SamplerState anisotropicWrap : register(s1);

static const float3 SKELETON_TRUNK = float3(210.0, 160.0, 110.0) / 255.0;
static const float3 SKELETON_BRANCH = float3(120.0, 200.0, 140.0) / 255.0;

struct TreeVertex {
    float3 position : POSITION;
    float3 normal : NORMAL;
    float2 uv : TEXCOORD;
    float occlusion : OCCLUSION;
};

// `sample` shades every sample of a pixel on its own, which smooths the edges
// that the alpha test cuts inside the needle cards.
struct TreeSurface {
    float4 position : SV_Position;
    sample float3 normal : NORMAL;
    sample float2 uv : TEXCOORD;
    sample float occlusion : OCCLUSION;
    sample float3 world : WORLD;
};

TreeSurface tree_vs(TreeVertex vertex) {
    TreeSurface surface;
    surface.position = project(vertex.position);
    surface.normal = vertex.normal;
    surface.uv = vertex.uv;
    surface.occlusion = vertex.occlusion;
    surface.world = vertex.position;
    return surface;
}

// The billboard of the tree, turned to the camera of the preview as the forest turns it
// to its own (`billboard.hlsli`).
TreeSurface tree_billboard_vs(TreeVertex vertex) {
    float3 toViewer = eye - billboardMiddle(vertex.position, vertex.normal, vertex.uv);
    Billboard corner = billboard(vertex.position, vertex.normal, vertex.uv, toViewer);
    // The normal comes from the atlas.
    TreeVertex made = { corner.position, vertex.normal, corner.uv, vertex.occlusion };
    return tree_vs(made);
}

// The colour of the foliage at `uv`, cut out where the card is clear.
float3 needle(float2 uv) {
    float4 texel = cards.SampleLevel(linearClamp, uv, 0.0);
    clip(texel.a - 0.5);
    return texel.rgb;
}

// The normal of the bark with its relief. The directions in which `u` and `v`
// grow over the surface come from how they change on screen.
float3 relief(float3 normal, float3 world, float2 uv) {
    float3 stepX = ddx(world);
    float3 stepY = ddy(world);
    float2 uvX = ddx(uv);
    float2 uvY = ddy(uv);
    float3 perpendicularX = cross(normal, stepX);
    float3 perpendicularY = cross(stepY, normal);
    float side = dot(stepX, perpendicularY) < 0.0 ? -1.0 : 1.0;
    float3 along = (perpendicularY * uvX.x + perpendicularX * uvY.x) * side;
    float3 across = (perpendicularY * uvX.y + perpendicularX * uvY.y) * side;
    float longest = max(dot(along, along), dot(across, across));
    float3 map = barkNormal.Sample(anisotropicWrap, uv).xyz * 2.0 - 1.0;
    if (longest <= 0.0) {
        return normal;
    }
    return normalize((along * map.x + across * map.y) * rsqrt(longest) + normal * map.z);
}

float4 tree_ps(TreeSurface surface) : SV_Target {
    float3 albedo;
    if (needles) {
        albedo = needle(surface.uv);
    } else {
        albedo = barkColor.Sample(anisotropicWrap, surface.uv).rgb;
    }
    float3 normal = dot(surface.normal, surface.normal) > 1e-8 ? normalize(surface.normal)
                                                                : float3(0.0, 1.0, 0.0);
    if (!needles) {
        normal = relief(normal, surface.world, surface.uv);
    }
    float facing = dot(normal, sun);
    // Foliage is lit round the edge of its shade, since light goes through
    // needles.
    float direct = needles ? saturate((facing + 0.45) / 1.45) : max(facing, 0.0);
    float3 sky = skylight(normal);
    float occlusion = surface.occlusion;
    float shade = occlusion * occlusion * occlusion;
    float3 color = albedo * (SUNLIGHT * direct * shade + sky * occlusion);
    if (mode == MODE_WIREFRAME) {
        color *= WIREFRAME_DIM;
    }
    return float4(display(color), 1.0);
}

// The billboard takes its normal and what light reaches it from the other pictures
// of its atlas, as the forest does.
float4 tree_billboard_ps(TreeSurface surface) : SV_Target {
    float3 albedo = needle(surface.uv);
    float4 light = barkNormal.SampleLevel(linearClamp, surface.uv, 0.0);
    float3 normal = billboardNormal(light.rgb);
    float direct = saturate((dot(normal, sun) + 0.45) / 1.45);
    float share = billboardSunShare(barkColor.SampleLevel(linearClamp, surface.uv, 0.0), light.a, sun);
    albedo *= lerp(BILLBOARD_OCCLUDED, 1.0, light.a);
    float3 color = albedo * (SUNLIGHT * direct * billboardSunFactor(share) + skylight(normal));
    if (mode == MODE_WIREFRAME) {
        color *= WIREFRAME_DIM;
    }
    return float4(display(color), 1.0);
}

// The edges of the triangles, drawn over the dimmed tree. On the needle cards
// only the parts over a needle show, as the rest of the card is not there.
float4 tree_wire_ps(TreeSurface surface) : SV_Target {
    if (needles) {
        needle(surface.uv);
    }
    return float4(display(WIREFRAME), 1.0);
}

struct Segment {
    float3 from : START;
    float3 to : END;
    // 1 on the trunk, 0 on a branch.
    float trunk : TRUNK;
};

struct Line {
    float4 position : SV_Position;
    nointerpolation float3 color : COLOR;
};

// Each segment of the skeleton is a quad of a constant width on screen, a
// little longer than the segment so that the segments of a branch join.
Line tree_line_vs(uint id : SV_VertexID, Segment segment) {
    static const float2 CORNERS[6] = {
        float2(0.0, -1.0), float2(1.0, -1.0), float2(1.0, 1.0),
        float2(0.0, -1.0), float2(1.0, 1.0), float2(0.0, 1.0),
    };
    Line vertex;
    vertex.position = 0.0;
    vertex.color = segment.trunk > 0.5 ? SKELETON_TRUNK : SKELETON_BRANCH;
    float4 from = project(segment.from);
    float4 to = project(segment.to);
    if (from.w < NEAR_PLANE || to.w < NEAR_PLANE) {
        return vertex;
    }
    float2 a = from.xy / from.w * 0.5 * size;
    float2 b = to.xy / to.w * 0.5 * size;
    float2 along = b - a;
    along = dot(along, along) > 1e-6 ? normalize(along) : float2(1.0, 0.0);
    float halfWidth = max(size.x / 900.0, 1.0) * (segment.trunk > 0.5 ? 2.4 : 1.5);
    float2 corner = CORNERS[id];
    float2 pixel = lerp(a, b, corner.x) +
                   (along * (corner.x * 2.0 - 1.0) + float2(-along.y, along.x) * corner.y) * halfWidth;
    vertex.position = float4(pixel / (0.5 * size), 0.0, 1.0);
    return vertex;
}

float4 tree_line_ps(Line vertex) : SV_Target {
    return float4(vertex.color, 1.0);
}
