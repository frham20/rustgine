#include "lighting.hlsli"
#include "gbuffer.hlsli"
#include "bump.hlsli"

// As `Vertex` in src/models/model.rs.
struct ModelVertex { float3 p : POSITION; float3 n : NORMAL; float2 uv : TEXCOORD; };
struct ModelSurface {
    float4 position : SV_Position;
    // From the camera, which keeps its precision far from the middle of the map.
    float3 toSurface : WORLD;
    float3 normal : NORMAL;
    float2 uv : TEXCOORD;
};

// The rows of the matrix that takes a model to its place in the world. A model that its
// bones move has several in a row: its own, then one for each bone.
struct Placement { float4 x, y, z; };
StructuredBuffer<Placement> placements : register(t2);
// The copies that the forest of a biome scatters, in the register of the placements: where the foot
// of each stands and its scale. `modelList` is then a list that the culling of the forest fills.
StructuredBuffer<float4> scattered : register(t2);
// The placements to draw, by the first of each copy: each draw reads its run of the list, from `firstModel`.
StructuredBuffer<uint> modelList : register(t14);
cbuffer ModelPass : register(b1) { uint modelPass; } // 1 for the shadows.
cbuffer ModelDraw : register(b2) { uint firstModel; }

// The pictures of the material, which multiply its numbers; the bits of `modelBits` say
// which ones it has, and which channels the roughness and the metal are read from.
Texture2D<float4> modelColor : register(t22);
Texture2D<float4> modelNormal : register(t23);
Texture2D<float4> modelRoughness : register(t24);
Texture2D<float4> modelMetal : register(t25);
SamplerState wrapSampler : register(s1);
// As `MaterialConstants` in src/renderer/models/mod.rs.
cbuffer ModelMaterial : register(b4) {
    float3 materialColor;
    float materialMetal;
    float materialRoughness;
    float materialCutoff;
    uint modelBits;
    float materialNormalStrength;
    float2 materialTiling; // How many times the pictures repeat.
}
static const uint HAS_COLOR = 1;
static const uint HAS_NORMAL = 2;
static const uint HAS_ROUGHNESS = 4;
static const uint HAS_METAL = 8;
static const uint GREEN_DOWN = 16;
static const uint ROUGHNESS_CHANNEL = 8;
static const uint METAL_CHANNEL = 10;

ModelSurface placed(ModelVertex v, Placement at) {
    float4 place = float4(v.p, 1);
    float3 world = float3(dot(at.x, place), dot(at.y, place), dot(at.z, place));
    // Normals follow the inverse transpose, which these cross products are but for a
    // factor that is never negative: no entity has a mirrored scale.
    float3 a = cross(at.y.xyz, at.z.xyz), b = cross(at.z.xyz, at.x.xyz), c = cross(at.x.xyz, at.y.xyz);
    ModelSurface o;
    o.toSurface = world - camera.xyz;
    o.normal = float3(dot(a, v.n), dot(b, v.n), dot(c, v.n));
    // The matrix of a very small model has a very small determinant.
    o.normal /= max(length(o.normal), 1e-30);
    o.uv = v.uv;
    o.position = modelPass == 1 ? mul(lightProjection[shadowSlice], float4(world, 1)) : projectView(world);
    return o;
}

ModelSurface model_vs(ModelVertex v, uint instance : SV_InstanceID) {
    return placed(v, placements[modelList[firstModel + instance]]);
}

ModelSurface model_scattered_vs(ModelVertex v, uint instance : SV_InstanceID) {
    float4 copy = scattered[modelList[firstModel + instance]];
    // Its turn follows from where it stands on the map plane, which does not change.
    uint2 bits = asuint(copy.xz);
    uint hash = bits.x * 0x9e3779b1u ^ bits.y * 0x85ebca6bu;
    hash = (hash ^ (hash >> 16)) * 0x7feb352du;
    float s, c;
    sincos((hash >> 8) / 16777216.0 * 6.283185, s, c);
    s *= copy.w;
    c *= copy.w;
    Placement at = { float4(c, 0, s, copy.x), float4(0, copy.w, 0, copy.y), float4(-s, 0, c, copy.z) };
    return placed(v, at);
}

// `bones` and `weights` are as `Skin` in src/models/model.rs.
ModelSurface model_posed_vs(ModelVertex v, uint4 bones : BONES, float4 weights : WEIGHTS, uint instance : SV_InstanceID) {
    uint first = modelList[firstModel + instance];
    Placement at = (Placement)0;
    for (uint i = 0; i < 4; i++) {
        Placement bone = placements[first + bones[i]];
        at.x += bone.x * weights[i];
        at.y += bone.y * weights[i];
        at.z += bone.z * weights[i];
    }
    return placed(v, at);
}

GBuffer modelMaterial(ModelSurface input, bool front, float4 texel) {
    float3 n = normalize(input.normal);
    float3 turned = inside(n, input.toSurface);
    if (!front) n = turned;
    float3 base = materialColor;
    if (modelBits & HAS_COLOR) base *= texel.rgb;
    float metal = materialMetal, rough = materialRoughness;
    float2 uv = input.uv * materialTiling;
    float4 roughTexel = modelRoughness.Sample(wrapSampler, uv);
    float4 metalTexel = modelMetal.Sample(wrapSampler, uv);
    if (modelBits & HAS_ROUGHNESS) rough *= roughTexel[(modelBits >> ROUGHNESS_CHANNEL) & 3];
    if (modelBits & HAS_METAL) metal *= metalTexel[(modelBits >> METAL_CHANNEL) & 3];
    float3 bump = modelNormal.Sample(wrapSampler, uv).rgb;
    if (modelBits & GREEN_DOWN) bump.g = 1 - bump.g;
    // The basis comes from the coordinates before they repeat, so that another tiling
    // across than down does not lean the relief.
    if (modelBits & HAS_NORMAL) n = bumped(n, input.toSurface, input.uv, bump, materialNormalStrength);
    // A perfect mirror would show the Sun as a point.
    return materialSample(saturate(base), n, saturate(metal), clamp(rough, 0.05, 1), MATERIAL_STANDARD);
}

float4 colorTexel(ModelSurface input) {
    return modelColor.Sample(wrapSampler, input.uv * materialTiling);
}

GBuffer model_ps(ModelSurface input, bool front : SV_IsFrontFace) {
    return modelMaterial(input, front, colorTexel(input));
}

GBuffer model_cutout_ps(ModelSurface input, bool front : SV_IsFrontFace) {
    float4 texel = colorTexel(input);
    clip(texel.a - materialCutoff);
    return modelMaterial(input, front, texel);
}

void model_shadow_ps(ModelSurface input) {
    clip(colorTexel(input).a - materialCutoff);
}
