#include "preview.hlsli"
#include "bump.hlsli"

// A model of the library, lit by one Sun and the sky, or the edges of its triangles.
// It is brought to a size that suits the camera, the ground and the haze.

// As `MaterialConstants` in src/renderer/models/mod.rs, with the same bits as model.hlsl.
cbuffer Material : register(b1) {
    float3 materialColor;
    float materialMetal;
    float materialRoughness;
    float materialCutoff;
    uint materialBits;
};
static const uint HAS_COLOR = 1;
static const uint HAS_NORMAL = 2;
static const uint HAS_SURFACE = 4;
Texture2D<float4> colorMap : register(t0);
Texture2D<float4> normalMap : register(t1);
Texture2D<float4> surfaceMap : register(t2); // Roughness in the green, metal in the blue.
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

float3 baseColor(float2 uv) {
    float4 texel = colorMap.Sample(anisotropicWrap, uv);
    if (!(materialBits & HAS_COLOR)) return materialColor;
    clip(texel.a - materialCutoff);
    return materialColor * texel.rgb;
}

// What a mirror that faces `ray` shows: the sky or the ground, in linear light.
float3 surroundings(float3 ray) {
    float3 sky = lerp(HORIZON, ZENITH, sqrt(smoothstep(0.0, 0.7, ray.y)));
    float3 color = lerp(NEAR_GROUND, sky, smoothstep(-0.05, 0.05, ray.y));
    return color * color;
}

float4 model_preview_ps(ModelSurface surface, bool front : SV_IsFrontFace) : SV_Target {
    float3 base = saturate(baseColor(surface.uv));
    float3 texel = surfaceMap.Sample(anisotropicWrap, surface.uv).rgb;
    float3 bump = normalMap.Sample(anisotropicWrap, surface.uv).rgb;
    float rough = materialRoughness, metal = materialMetal;
    if (materialBits & HAS_SURFACE) {
        rough *= texel.g;
        metal *= texel.b;
    }
    rough = clamp(rough, 0.05, 1.0);
    metal = saturate(metal);
    float3 n = dot(surface.normal, surface.normal) > 1e-8 ? normalize(surface.normal) : float3(0.0, 1.0, 0.0);
    if (!front) n = -n;
    if (materialBits & HAS_NORMAL) n = bumped(n, surface.fromEye, surface.uv, bump);

    float3 view = -normalize(surface.fromEye);
    float3 halfway = normalize(view + sun);
    float nv = max(dot(n, view), 1e-3), nl = saturate(dot(n, sun)), nh = saturate(dot(n, halfway));
    float3 facing = lerp(float3(0.04, 0.04, 0.04), base, metal);
    // The highlight of the Sun (GGX), without the pi that its light leaves out.
    float a = rough * rough, a2 = a * a;
    float spread = nh * nh * (a2 - 1.0) + 1.0;
    float3 fresnel = facing + (1.0 - facing) * pow(1.0 - saturate(dot(view, halfway)), 5.0);
    float visible = 0.5 / (nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2) + 1e-4);
    float3 highlight = fresnel * (a2 / (spread * spread) * visible);
    // What the surface mirrors of the sky and the ground, by the fit of Lazarov and Karis.
    float4 r = rough * float4(-1.0, -0.0275, -0.572, 0.022) + float4(1.0, 0.0425, 1.04, -0.04);
    float grazing = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    float3 mirrored = facing * (-1.04 * grazing + r.z) + 1.04 * grazing + r.w;
    float3 around = lerp(surroundings(reflect(-view, n)), skylight(n), a);

    float3 matte = base * (1.0 - metal);
    float3 color = SUNLIGHT * nl * (matte + highlight) + skylight(n) * matte + around * mirrored;
    if (mode == MODE_WIREFRAME) color *= WIREFRAME_DIM;
    return float4(display(color), 1.0);
}

float4 model_preview_wire_ps(ModelSurface surface) : SV_Target {
    baseColor(surface.uv);
    return float4(display(WIREFRAME), 1.0);
}
