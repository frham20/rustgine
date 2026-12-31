#include "preview.hlsli"
#include "bump.hlsli"
#include "billboard.hlsli"
#include "voxels.hlsli"

// A model of the library, lit by one Sun and the sky, or the edges of its triangles.
// It is brought to a size that suits the camera, the ground and the haze.

// As `MaterialConstants` in src/renderer/models/mod.rs, with the same bits as model.hlsl.
cbuffer Material : register(b1) {
    float3 materialColor;
    float materialMetal;
    float materialRoughness;
    float materialCutoff;
    uint materialBits;
    float materialNormalStrength;
    float2 materialTiling;
    float materialOpacity;
    float materialSpecular;
};
static const uint HAS_COLOR = 1;
static const uint HAS_NORMAL = 2;
static const uint HAS_ROUGHNESS = 4;
static const uint HAS_METAL = 8;
static const uint GREEN_DOWN = 16;
static const uint ROUGHNESS_CHANNEL = 8;
static const uint METAL_CHANNEL = 10;
Texture2D<float4> colorMap : register(t0);
Texture2D<float4> normalMap : register(t1);
Texture2D<float4> roughnessMap : register(t2);
Texture2D<float4> metalMap : register(t3);
SamplerState anisotropicWrap : register(s1);

// As `Vertex` in src/models/model.rs.
struct ModelVertex {
    float3 position : POSITION;
    float3 normal : NORMAL;
    float2 uv : TEXCOORD;
};

// `sample` shades every sample of a pixel on its own, which smooths the edges that the
// cutout makes inside the triangles.
struct ModelSurface {
    float4 position : SV_Position;
    sample float3 normal : NORMAL;
    sample float2 uv : TEXCOORD;
    sample float3 fromEye : WORLD;
};

ModelSurface model_preview_vs(ModelVertex vertex) {
    float3 place = (vertex.position - origin) * fit;
    ModelSurface surface;
    surface.position = project(place);
    surface.normal = vertex.normal;
    surface.uv = vertex.uv;
    surface.fromEye = place - eye;
    return surface;
}

// The billboard of the model, turned to the camera of the preview.
ModelSurface model_preview_billboard_vs(ModelVertex vertex) {
    float3 middle = billboardMiddle(vertex.position, vertex.normal, vertex.uv);
    float3 toViewer = eye / fit + origin - middle;
    Billboard corner = billboard(vertex.position, vertex.normal, vertex.uv, toViewer);
    // The normal comes from the atlas.
    ModelVertex made = { corner.position, vertex.normal, corner.uv };
    return model_preview_vs(made);
}

float3 baseColor(float2 uv) {
    float4 texel = colorMap.Sample(anisotropicWrap, uv * materialTiling);
    if (!(materialBits & HAS_COLOR)) return materialColor;
    clip(texel.a - materialCutoff);
    return materialColor * texel.rgb;
}

// The light of a model next to the one of the tree editor, whose foliage shades itself:
// nothing here casts a shadow.
static const float LIGHT = 0.5;
// The sky and the ground as a model mirrors them: near gray, so that a metal keeps its
// colour.
static const float3 MIRRORED_SKY = float3(0.52, 0.60, 0.68);
static const float3 MIRRORED_GROUND = float3(0.20, 0.18, 0.14);

// The colour, in linear light, of a surface seen along `fromEye`.
float3 previewColor(float3 base, float3 n, float rough, float metal, float specular, float3 fromEye) {
    float3 view = -normalize(fromEye);
    float3 halfway = normalize(view + sun);
    // The normals of foliage can face away from the camera: they count as if they faced it.
    float nv = max(abs(dot(n, view)), 1e-3), nl = saturate(dot(n, sun)), nh = saturate(dot(n, halfway));
    float3 facing = lerp(float3(0.04, 0.04, 0.04), base, metal);
    // The highlight of the Sun (GGX), without the pi that its light leaves out.
    float a2 = rough * rough * rough * rough;
    float spread = nh * nh * (a2 - 1.0) + 1.0;
    float3 fresnel = facing + (1.0 - facing) * pow(1.0 - saturate(dot(view, halfway)), 5.0);
    float visible = 0.5 / (nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2) + 1e-4);
    float3 highlight = fresnel * (a2 / (spread * spread) * visible);
    // As `shadeSurface` in lighting.hlsli: the rougher the more blurred, and the less at
    // grazing angles.
    float grazing = pow(saturate(1.0 - nv), 5.0);
    float3 mirrored = facing + (max((float3)(1.0 - rough), facing) - facing) * grazing;
    float3 around = lerp(MIRRORED_GROUND, MIRRORED_SKY, smoothstep(-0.22 - rough, 0.35 + rough, reflect(-view, n).y));

    float3 matte = base * (1.0 - metal);
    float3 color = LIGHT * (SUNLIGHT * nl * (matte + highlight * specular) + skylight(n) * matte)
        + around * mirrored;
    if (mode == MODE_WIREFRAME) color *= WIREFRAME_DIM;
    return color;
}

// The same on screen.
float4 previewLit(float3 base, float3 n, float rough, float metal, float specular, float3 fromEye) {
    return float4(display(previewColor(base, n, rough, metal, specular, fromEye)), 1.0);
}

// The surface at a point of the model, with its colour in linear light.
struct Surfacing {
    float3 base;
    float3 normal;
    float rough;
    float metal;
};

Surfacing surfacing(ModelSurface surface, bool front) {
    Surfacing s;
    s.base = saturate(baseColor(surface.uv));
    float2 uv = surface.uv * materialTiling;
    float4 roughTexel = roughnessMap.Sample(anisotropicWrap, uv);
    float4 metalTexel = metalMap.Sample(anisotropicWrap, uv);
    float3 bump = normalMap.Sample(anisotropicWrap, uv).rgb;
    if (materialBits & GREEN_DOWN) bump.g = 1.0 - bump.g;
    float rough = materialRoughness, metal = materialMetal;
    if (materialBits & HAS_ROUGHNESS) rough *= roughTexel[(materialBits >> ROUGHNESS_CHANNEL) & 3];
    if (materialBits & HAS_METAL) metal *= metalTexel[(materialBits >> METAL_CHANNEL) & 3];
    s.rough = clamp(rough, 0.05, 1.0);
    s.metal = saturate(metal);
    float3 n = dot(surface.normal, surface.normal) > 1e-8 ? normalize(surface.normal) : float3(0.0, 1.0, 0.0);
    float3 turned = inside(n, surface.fromEye);
    if (!front) n = turned;
    if (materialBits & HAS_NORMAL) n = bumped(n, surface.fromEye, surface.uv, bump, materialNormalStrength);
    s.normal = n;
    return s;
}

float4 model_preview_ps(ModelSurface surface, bool front : SV_IsFrontFace) : SV_Target {
    Surfacing s = surfacing(surface, front);
    return previewLit(s.base, s.normal, s.rough, s.metal, materialSpecular, surface.fromEye);
}

// A transparent surface, blended over what was drawn as `color + behind * (1 - alpha)`, as
// `seeThrough` of model.hlsl does it in the scene, but the blend here is that of the
// colours on screen.
float4 model_preview_glass_ps(ModelSurface surface, bool front : SV_IsFrontFace) : SV_Target {
    // Glass seen from behind turns its whole normal, or each triangle of a curved pane
    // would show.
    if (!front) surface.normal = -surface.normal;
    Surfacing s = surfacing(surface, true);
    float cover = materialOpacity;
    if (materialBits & HAS_COLOR) cover *= colorMap.Sample(anisotropicWrap, surface.uv * materialTiling).a;
    cover = saturate(cover);
    float nv = abs(dot(s.normal, normalize(surface.fromEye)));
    float mirrored = (0.04 + 0.96 * pow(1.0 - saturate(nv), 5.0)) * (1.0 - s.rough);
    // The body of the surface fades with its opacity, but not what it mirrors.
    float3 base = s.base * lerp(cover, 1.0, s.metal);
    cover = max(cover + (1.0 - cover) * mirrored, 1.0 / 255.0);
    float3 color = previewColor(base, s.normal, s.rough, s.metal, materialSpecular, surface.fromEye);
    return float4(display(color / cover) * cover, cover);
}

// A level of voxels, as `model_voxel_ps` in model.hlsl draws it, both sides of its box so
// that the camera can go inside.
struct VoxelSurface {
    float4 position : SV_Position;
    sample float3 place : WORLD;
    nointerpolation float3 least : LEAST;
    nointerpolation float3 most : MOST;
    nointerpolation uint4 grid : GRID;
};

VoxelSurface model_preview_voxel_vs(ModelVertex vertex) {
    float3 place = (vertex.position - origin) * fit;
    VoxelSurface surface;
    surface.position = project(place);
    surface.place = vertex.position;
    surface.least = min(vertex.position, vertex.normal);
    surface.most = max(vertex.position, vertex.normal);
    surface.grid = voxelGrid(vertex.uv);
    return surface;
}

float4 model_preview_voxel_ps(VoxelSurface surface, out float depth : SV_Depth) : SV_Target {
    float t;
    int2 texel;
    float3 face;
    depth = 0;
    // In the space of the model, where the ray from the camera is at the box for `t` = 1.
    float3 from = eye / fit + origin;
    if (!marched(colorMap, surface.least, surface.most, surface.grid, from, surface.place - from, 0,
                 t, texel, face)) {
        discard;
    }
    float3 hit = (from + (surface.place - from) * t - origin) * fit;
    float4 clip = project(hit);
    depth = clip.z / clip.w;
    float3 base = materialColor * colorMap.Load(int3(texel, 0)).rgb;
    uint2 size;
    roughnessMap.GetDimensions(size.x, size.y);
    float4 held = roughnessMap.Load(int3(min(texel, int2(size) - 1), 0));
    float rough = materialRoughness * held[(materialBits >> ROUGHNESS_CHANNEL) & 3];
    float metal = materialMetal * held[(materialBits >> METAL_CHANNEL) & 3];
    float3 n = face;
    if (materialBits & HAS_NORMAL) n = voxelNormal(normalMap.Load(int3(texel, 0)).xyz, face);
    return previewLit(saturate(base), normalize(n), clamp(rough, 0.05, 1.0), saturate(metal),
                      materialSpecular * (1.0 - held.r), hit - eye);
}

// As `model_billboard_ps` in model.hlsl: the normal and what light reaches it come from the
// other pictures of the atlas.
float4 model_preview_billboard_ps(ModelSurface surface) : SV_Target {
    float3 base = saturate(baseColor(surface.uv));
    float4 light = normalMap.Sample(anisotropicWrap, surface.uv);
    float3 n = billboardNormal(light.rgb);
    float share = billboardSunShare(roughnessMap.Sample(anisotropicWrap, surface.uv), light.a, sun);
    base *= lerp(BILLBOARD_OCCLUDED, 1.0, light.a);
    float3 color = LIGHT * base * (SUNLIGHT * saturate(dot(n, sun)) * billboardSunFactor(share) + skylight(n));
    if (mode == MODE_WIREFRAME) color *= WIREFRAME_DIM;
    return float4(display(color), 1.0);
}

float4 model_preview_wire_ps(ModelSurface surface) : SV_Target {
    baseColor(surface.uv);
    return float4(display(WIREFRAME), 1.0);
}
