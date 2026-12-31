struct GBuffer {
    float4 albedoMetal : SV_Target0;
    float4 normalRoughMaterial : SV_Target1;
};

static const float MATERIAL_STANDARD = 1;
static const float MATERIAL_MATTE_GROUND = 2;
// Matte ground too. What the material has above 2 is the share of the light that is taken as it
// falls on thin blades: 1 on a blade of grass, down to 0 where the blade fades into the ground.
static const float MATERIAL_GRASS = 3;
// A billboard, standard or matte ground, is the class that it stands for plus this. It is matte
// and no metal: in place of a roughness it has how far toward the Sun its shadow is looked up, in
// metres, and in place of the metal the share of the Sun that reaches it through the rest of its
// model.
static const float MATERIAL_BILLBOARD = 3;

// A surface that loses some of its highlights (`specular` under 1) is written under its
// class, by up to this much: that of a model or of the ground, never of blades or of a
// billboard.
static const float SPECULAR_SPAN = 0.5;

float classWithSpecular(float material, float specular) {
    return material - SPECULAR_SPAN * (1 - saturate(specular));
}

// Octahedral coordinates store a full-sphere normal in two signed channels.
float2 octFold(float2 xy) {
    return (1 - abs(xy.yx)) * float2(xy.x >= 0 ? 1 : -1, xy.y >= 0 ? 1 : -1);
}

GBuffer materialSample(float3 base, float3 normal, float metal, float rough, float material) {
    normal /= dot(abs(normal), float3(1, 1, 1));
    GBuffer g;
    g.albedoMetal = float4(base, metal);
    g.normalRoughMaterial = float4(normal.z < 0 ? octFold(normal.xy) : normal.xy, rough, material);
    return g;
}

float3 unpackNormal(float2 xy) {
    float3 n = float3(xy, 1 - abs(xy.x) - abs(xy.y));
    if (n.z < 0) n.xy = octFold(n.xy);
    return normalize(n);
}
