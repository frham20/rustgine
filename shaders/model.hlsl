#include "lighting.hlsli"
#include "gbuffer.hlsli"
#include "bump.hlsli"
#include "billboard.hlsli"
// The colour of the canopy that the ground wears, which the trees take from afar.
#include "terrain_materials.hlsli"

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
    float materialTreeHeight; // Of a conifer, the height that it was grown at, in metres.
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

// Where the forest has a copy of a model of the library.
Placement scatteredPlacement(uint instance) {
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
    return at;
}

ModelSurface model_scattered_vs(ModelVertex v, uint instance : SV_InstanceID) {
    return placed(v, scatteredPlacement(instance));
}

// The surface of a billboard: that of a model, which the shadow pass reads, and how far toward
// the Sun its shadow is looked up (`billboardLift`).
struct BillboardSurface {
    ModelSurface surface;
    float lift : LIFT;
};

// The billboard of a copy: the quad of its level, turned in the space of the model to the
// camera, or in the shadow pass to the Sun.
BillboardSurface turned(ModelVertex v, Placement at) {
    float4 middle = float4(billboardMiddle(v.p, v.n, v.uv), 1);
    float3 world = float3(dot(at.x, middle), dot(at.y, middle), dot(at.z, middle));
    float3 toViewer = modelPass == 1 ? sun.xyz : camera.xyz - world;
    // Back to the space of the model: the inverse of the matrix is made of the cross products
    // of its rows, for a factor that is never negative.
    float3 a = cross(at.y.xyz, at.z.xyz), b = cross(at.z.xyz, at.x.xyz), c = cross(at.x.xyz, at.y.xyz);
    float3 local = a * toViewer.x + b * toViewer.y + c * toViewer.z;
    Billboard corner = billboard(v.p, v.n, v.uv, local, BILLBOARD_SOLID);
    // The shadow quad stands toward the Sun from the model by its radius, which leaves the
    // shadow where it is. Behind, the ground would cut away the foot of that of a wide one.
    if (modelPass == 1) corner.position += local * (v.n.x / max(length(local), 1e-30));
    ModelVertex made = { corner.position, corner.normal, corner.uv };
    BillboardSurface o;
    o.surface = placed(made, at);
    float radius = v.n.x * max(length(at.x.xyz), max(length(at.y.xyz), length(at.z.xyz)));
    if (modelPass != 1) {
        // The quad stands at the middle of the model, and the ground would hide the foot of a
        // wide one: it is brought nearer by the radius, along the lines to the eye, which
        // leaves the picture as it is.
        o.surface.toSurface *= max(1 - radius / max(distance(camera.xyz, world), 1e-3), 0.5);
        o.surface.position = projectView(o.surface.toSurface + camera.xyz);
    }
    o.lift = billboardLift(o.surface.toSurface + camera.xyz - world, sun.xyz) + radius;
    return o;
}

BillboardSurface model_billboard_vs(ModelVertex v, uint instance : SV_InstanceID) {
    return turned(v, placements[modelList[firstModel + instance]]);
}

BillboardSurface model_billboard_scattered_vs(ModelVertex v, uint instance : SV_InstanceID) {
    return turned(v, scatteredPlacement(instance));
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

// A billboard wears colours alone, and keeps its round normal from either side.
GBuffer model_billboard_ps(BillboardSurface input) {
    float4 texel = colorTexel(input.surface);
    clip(texel.a - materialCutoff);
    return materialSample(materialColor * texel.rgb, normalize(input.surface.normal), 0,
                          input.lift, MATERIAL_STANDARD + MATERIAL_BILLBOARD);
}

// The parts of a conifer that the program grew: `Shading` in src/models/model.rs, in the bits of
// `modelBits` from SHADING up. Its bark, its cards of needles, the billboard that wears views of
// the whole tree, and the far triangle that turns to the camera.
static const uint SHADING = 12;
static const uint BARK = 1;
static const uint NEEDLES = 2;
static const uint BILLBOARD = 3;
static const uint FACING = 4;
// The needles of the finer levels shade one another, which the flat billboard cannot.
static const float BILLBOARD_SHADE = 0.68;

struct TreeSurface {
    float4 position : SV_Position;
    float3 normal : NORMAL;
    // The colour of the part, or what a card of needles is dimmed by. The billboard has how far
    // it blends with the canopy, then its tint, then its `billboardLift`.
    float3 base : COLOR;
    float2 uv : TEXCOORD;
};

// The copies of a conifer: `scattered` holds where the foot of each stands and its height. `shade`
// is how much light reaches the vertex inside the crown.
TreeSurface model_tree_vs(ModelVertex v, float shade : OCCLUSION, uint instance : SV_InstanceID) {
    float4 tree = scattered[modelList[firstModel + instance]];
    uint shading = modelBits >> SHADING;
    float seed = frac(tree.w * 13.198);
    float2 forward;
    if (shading == FACING) {
        float2 facing = modelPass == 1 ? sun.xz : camera.xz - tree.xz;
        forward = normalize(facing + float2(0.00001, 0));
    } else {
        // The other parts stand as the tree does, so that a change of level does not turn it.
        float angle = seed * 6.283185;
        forward = float2(sin(angle), cos(angle));
    }
    float2 right = float2(forward.y, -forward.x);
    float width = 0.86 + 0.36 * frac(seed * 73.17);
    float3 place = v.p, normal = v.n;
    float2 uv = v.uv;
    // The middle of a billboard, on the map.
    float3 pivot = 0;
    if (shading == BILLBOARD) {
        float3 middle = billboardMiddle(v.p, v.n, v.uv) / materialTreeHeight;
        float3 world = tree.xyz + float3(0, tree.w * middle.y, 0);
        world.xz += tree.w * width * (right * middle.x + forward * middle.z);
        float3 toViewer = modelPass == 1 ? sun.xyz : camera.xyz - world;
        // In the space of the model, which the tree is wider or narrower than.
        float3 local = float3(dot(toViewer.xz, right) / width, toViewer.y, dot(toViewer.xz, forward) / width);
        Billboard corner = billboard(v.p, v.n, v.uv, local, BILLBOARD_FOLIAGE);
        // As `turned` does for the other models.
        if (modelPass == 1) corner.position -= local * (v.n.x / max(length(local), 1e-30));
        place = corner.position;
        normal = corner.normal;
        uv = corner.uv;
        pivot = world;
    }
    // The place on the tree in heights of the tree.
    float3 p = place / materialTreeHeight;
    if (shading == NEEDLES) width *= 1 + 0.13 * sin(26 * p.y + 31 * seed);
    float3 world = tree.xyz;
    world.xz += tree.w * width * (right * p.x + forward * p.z);
    world.y += tree.w * p.y;
    float2 radial = right * normal.x + forward * normal.z;
    float3 n = normalize(float3(radial.x, normal.y, radial.y));
    float3 color = materialColor * lerp(0.9, 1.1, seed);
    if (shading == FACING) color *= lerp(0.7, 1.2, saturate(p.y));
    // A tree that is a few pixels wide takes the colour of the canopy that the ground wears.
    float cover = 0;
    if (shading >= BILLBOARD) {
        float crownPixels = 0.37 * width * tree.w * terrainParams.z / max(1, distance(camera.xyz, tree.xyz));
        cover = canopyBlend(crownPixels);
        color = lerp(color, CANOPY_COLOR, cover);
        n = normalize(lerp(n, float3(0,1,0), 0.85 * cover));
    }
    // The picture gives the colour of a card of needles; the shade inside the crown dims it (the
    // same shade that src/models/impostor.rs bakes into the views of the billboard). The
    // billboard leaves the blend with the canopy to the pixel shader.
    if (shading == NEEDLES) color = materialColor * lerp(0.45, 1.15, shade) * lerp(0.9, 1.1, seed);
    if (shading == BILLBOARD) {
        float tint = BILLBOARD_SHADE * lerp(0.9, 1.1, seed);
        color = float3(cover, tint, billboardLift(world - pivot, sun.xyz));
    }
    TreeSurface o;
    o.position = modelPass == 1 ? mul(lightProjection[shadowSlice], float4(world, 1)) : projectView(world);
    o.normal = n;
    o.base = color;
    o.uv = uv;
    return o;
}

// The bark and the far triangle have no picture: the others are cut out of theirs. The sample is
// taken outside the branches, which need the derivatives of the coordinates.
GBuffer model_tree_ps(TreeSurface input) {
    float4 texel = modelColor.Sample(wrapSampler, input.uv);
    float3 base = input.base;
    float material = MATERIAL_MATTE_GROUND;
    float rough = materialRoughness;
    if (modelBits & HAS_COLOR) {
        clip(texel.a - materialCutoff);
        if ((modelBits >> SHADING) == BILLBOARD) {
            material += MATERIAL_BILLBOARD;
            rough = base.z;
            base = lerp(texel.rgb * base.y, CANOPY_COLOR, base.x);
        } else {
            base *= texel.rgb;
        }
    }
    // Seen from either side, a card keeps the normal of the crown.
    return materialSample(base, normalize(input.normal), 0, rough, material);
}

void model_tree_shadow_ps(TreeSurface input) {
    float4 texel = modelColor.Sample(wrapSampler, input.uv);
    if (modelBits & HAS_COLOR) clip(texel.a - materialCutoff);
}
