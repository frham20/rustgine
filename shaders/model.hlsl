#include "lighting.hlsli"
#include "gbuffer.hlsli"

// As `Vertex` in src/models/model.rs.
struct ModelVertex { float3 p : POSITION; float3 n : NORMAL; float2 uv : TEXCOORD; };
struct ModelSurface {
    float4 position : SV_Position;
    // From the camera, which keeps its precision far from the middle of the map.
    float3 toSurface : WORLD;
    float3 normal : NORMAL;
    float2 uv : TEXCOORD;
};

// The rows of the matrix that takes a model to its place in the world.
struct Placement { float4 x, y, z; };
StructuredBuffer<Placement> placements : register(t2);
// The placements to draw: each draw reads its run of the list, from `firstModel`.
StructuredBuffer<uint> modelList : register(t14);
cbuffer ModelPass : register(b1) { uint modelPass; } // 1 for the shadows.
cbuffer ModelDraw : register(b2) { uint firstModel; }

// The pictures of the material, which multiply its numbers; the bits of `modelBits` say
// which ones it has.
Texture2D<float4> modelColor : register(t22);
Texture2D<float4> modelNormal : register(t23);
Texture2D<float4> modelSurface : register(t24); // Roughness in the green, metal in the blue.
SamplerState wrapSampler : register(s1);
// As `MaterialConstants` in src/renderer/models/mod.rs.
cbuffer ModelMaterial : register(b4) {
    float3 materialColor;
    float materialMetal;
    float materialRoughness;
    float materialCutoff;
    uint modelBits;
}
static const uint HAS_COLOR = 1;
static const uint HAS_NORMAL = 2;
static const uint HAS_SURFACE = 4;

ModelSurface model_vs(ModelVertex v, uint instance : SV_InstanceID) {
    Placement at = placements[modelList[firstModel + instance]];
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

// The normal of the picture, in the basis that the texture coordinates give on the
// screen: a model has no tangents. The coordinates run down the picture, its green up.
float3 bumped(float3 n, float3 toSurface, float2 uv, float3 texel) {
    float3 px = ddx(toSurface), py = ddy(toSurface);
    float2 ux = ddx(uv), uy = ddy(uv);
    float3 acrossY = cross(py, n), acrossX = cross(n, px);
    float side = dot(px, acrossY) < 0 ? -1 : 1;
    float3 tangent = side * (acrossY * ux.x + acrossX * uy.x);
    float3 bitangent = -side * (acrossY * ux.y + acrossX * uy.y);
    float largest = max(dot(tangent, tangent), dot(bitangent, bitangent));
    // Coordinates that do not move give no basis.
    if (largest < 1e-30) return n;
    float3 bump = texel * 2 - 1;
    return normalize((bump.x * tangent + bump.y * bitangent) * rsqrt(largest) + bump.z * n);
}

GBuffer modelMaterial(ModelSurface input, bool front, float4 texel) {
    float3 n = normalize(input.normal);
    // The inside of a surface with two sides.
    if (!front) n = -n;
    float3 base = materialColor;
    if (modelBits & HAS_COLOR) base *= texel.rgb;
    float metal = materialMetal, rough = materialRoughness;
    float3 surface = modelSurface.Sample(wrapSampler, input.uv).rgb;
    if (modelBits & HAS_SURFACE) {
        rough *= surface.g;
        metal *= surface.b;
    }
    float3 bump = modelNormal.Sample(wrapSampler, input.uv).rgb;
    if (modelBits & HAS_NORMAL) n = bumped(n, input.toSurface, input.uv, bump);
    // A perfect mirror would show the Sun as a point.
    return materialSample(saturate(base), n, saturate(metal), clamp(rough, 0.05, 1), MATERIAL_STANDARD);
}

GBuffer model_ps(ModelSurface input, bool front : SV_IsFrontFace) {
    return modelMaterial(input, front, modelColor.Sample(wrapSampler, input.uv));
}

GBuffer model_cutout_ps(ModelSurface input, bool front : SV_IsFrontFace) {
    float4 texel = modelColor.Sample(wrapSampler, input.uv);
    clip(texel.a - materialCutoff);
    return modelMaterial(input, front, texel);
}

void model_shadow_ps(ModelSurface input) {
    clip(modelColor.Sample(wrapSampler, input.uv).a - materialCutoff);
}
