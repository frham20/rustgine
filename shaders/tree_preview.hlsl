// The preview of the tree editor: a sky and a ground behind the tree, then the
// tree lit by one Sun, the edges of its triangles, or its skeleton. The colours
// written are the ones of the display (sRGB), as the interface draws them.

// The same block as `Constants` in `renderer/tree_preview.rs`.
cbuffer Preview : register(b0) {
    float3 eye;
    float tanHalfFov;
    float3 forward;
    float aspect;
    float3 right;
    uint mode;
    float3 up;
    uint ground;
    float3 sun;
    float crownRadius;
    float2 size;
    float treeHeight;
};
cbuffer Draw : register(b1) {
    uint needles;
};
// The picture on the cards, its colour in linear light with the coverage, then
// the colour of the bark and its normals in tangent space.
Texture2D<float4> cards : register(t0);
Texture2D<float4> barkColor : register(t1);
Texture2D<float4> barkNormal : register(t2);
SamplerState linearClamp : register(s0);
SamplerState anisotropicWrap : register(s1);

static const uint MODE_WIREFRAME = 1;
static const uint MODE_SKELETON = 2;
static const float NEAR_PLANE = 0.05;
static const float3 HORIZON = float3(0.74, 0.82, 0.89);
static const float3 ZENITH = float3(0.27, 0.45, 0.72);
static const float3 FAR_GROUND = float3(0.36, 0.42, 0.26);
static const float3 NEAR_GROUND = float3(0.37, 0.43, 0.27);
static const float3 SKELETON_BACKGROUND = float3(0.09, 0.09, 0.10);
static const float3 SKELETON_TRUNK = float3(210.0, 160.0, 110.0) / 255.0;
static const float3 SKELETON_BRANCH = float3(120.0, 200.0, 140.0) / 255.0;

// Reversed depth with no far plane: the depth is the near plane over the
// distance along the view.
float4 project(float3 position) {
    float3 v = position - eye;
    return float4(dot(v, right) / (tanHalfFov * aspect), dot(v, up) / tanHalfFov,
                  NEAR_PLANE, dot(v, forward));
}

// Filmic curve that keeps the sunlit needles from clipping, then the encoding
// of the display, for which gamma 2 stands.
float3 display(float3 color) {
    float3 mapped = (color * (2.51 * color + 0.03)) / (color * (2.43 * color + 0.59) + 0.14);
    return sqrt(saturate(mapped));
}

float4 tree_sky_vs(uint id : SV_VertexID) : SV_Position {
    return float4(id == 1 ? 3.0 : -1.0, id == 2 ? 3.0 : -1.0, 0.0, 1.0);
}

float4 tree_sky_ps(float4 position : SV_Position) : SV_Target {
    if (mode == MODE_SKELETON) {
        return float4(SKELETON_BACKGROUND, 1.0);
    }
    float2 ndc = float2(position.x / size.x * 2.0 - 1.0, 1.0 - position.y / size.y * 2.0);
    float3 ray = normalize(forward + right * ndc.x * tanHalfFov * aspect + up * ndc.y * tanHalfFov);
    if (ray.y > -1e-3) {
        return float4(lerp(HORIZON, ZENITH, sqrt(smoothstep(0.0, 0.7, ray.y))), 1.0);
    }
    if (!ground) {
        return float4(lerp(HORIZON, FAR_GROUND, 0.4), 1.0);
    }
    // The ground is the plane y = 0, with a soft oval for the shadow of the
    // crown and a darkening at the foot of the trunk.
    float t = -eye.y / ray.y;
    float3 hit = eye + ray * t;
    float2 ahead = sun.xz;
    float2 toward = dot(ahead, ahead) > 1e-8 ? normalize(ahead) : float2(1.0, 0.0);
    float height = max(sun.y, 0.25);
    float2 d = hit.xz + toward * treeHeight * 0.21 / height;
    float along = dot(d, toward) / (1.0 + 0.5 / height);
    float across = dot(d, float2(-toward.y, toward.x));
    float r = length(float2(along, across)) / max(crownRadius * 0.9, 0.5);
    float shadow = 1.0 - 0.5 * (1.0 - smoothstep(0.5, 1.1, r));
    float trunk = length(hit.xz) / max(crownRadius * 0.35, 0.4);
    float contact = 1.0 - 0.35 * exp(-trunk * trunk);
    // The ground fades into the haze with distance.
    return float4(lerp(NEAR_GROUND * shadow * contact, HORIZON, smoothstep(25.0, 140.0, t)), 1.0);
}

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
    float3 sky = lerp(float3(0.06, 0.08, 0.05), float3(0.22, 0.30, 0.46), normal.y * 0.5 + 0.5);
    float occlusion = surface.occlusion;
    float shade = occlusion * occlusion * occlusion;
    float3 color = albedo * (float3(2.6, 2.4, 2.05) * direct * shade + sky * occlusion);
    if (mode == MODE_WIREFRAME) {
        color *= 0.45;
    }
    return float4(display(color), 1.0);
}

// The edges of the triangles, drawn over the dimmed tree. On the needle cards
// only the parts over a needle show, as the rest of the card is not there.
float4 tree_wire_ps(TreeSurface surface) : SV_Target {
    if (needles) {
        needle(surface.uv);
    }
    return float4(display(float3(1.2, 1.2, 1.2)), 1.0);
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
