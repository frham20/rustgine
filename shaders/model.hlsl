#include "lighting.hlsli"
#include "gbuffer.hlsli"
#include "bump.hlsli"
#include "billboard.hlsli"
#include "voxels.hlsli"
#include "aerial.hlsli"
#include "water.hlsli"
#include "transparency.hlsli"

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
    float materialOpacity; // Of a transparent material, which the alpha of its colour multiplies.
    float materialSpecular; // How much of the highlights of the Sun and lights shows.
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
    // Shared with forest_turn of collision.rs.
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

// The surface of a billboard: that of a model, which the shadow pass reads, how far toward
// the Sun its shadow is looked up (`billboardLift`), and the rows of the matrix that takes a
// normal of its model to the world.
struct BillboardSurface {
    ModelSurface surface;
    float lift : LIFT;
    nointerpolation float3 x : NORMALX;
    nointerpolation float3 y : NORMALY;
    nointerpolation float3 z : NORMALZ;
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
    float radius = v.n.x * max(length(at.x.xyz), max(length(at.y.xyz), length(at.z.xyz)));
    float3 localSun = a * sun.x + b * sun.y + c * sun.z;
    float3 card = billboardCard(localSun);
    float ahead = billboardAhead(radius, card, sun.y);
    Billboard corner = billboard(v.p, v.n, v.uv, modelPass == 1 ? card : local);
    if (modelPass == 1) corner.position += localSun * (ahead / max(dot(at.x.xyz, a), 1e-30));
    // The normal comes from the atlas.
    ModelVertex made = { corner.position, v.n, corner.uv };
    BillboardSurface o;
    o.surface = placed(made, at);
    if (modelPass != 1) {
        // The quad stands at the middle of the model, and the ground would hide the foot of a
        // wide one: it is brought nearer by the radius, along the lines to the eye, which
        // leaves the picture as it is.
        o.surface.toSurface *= max(1 - radius / max(distance(camera.xyz, world), 1e-3), 0.5);
        o.surface.position = projectView(o.surface.toSurface + camera.xyz);
    }
    float3 facing = float3(dot(a, card), dot(b, card), dot(c, card));
    o.lift = billboardLift(o.surface.toSurface + camera.xyz - world, sun.xyz, normalize(facing), ahead,
                           distance(camera.xyz, world));
    o.x = a;
    o.y = b;
    o.z = c;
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

// What a material gives the light at a point of a model.
struct Surfacing {
    float3 base;
    float3 normal;
    float metal;
    float rough;
};

Surfacing surfacing(ModelSurface input, bool front, float4 texel) {
    float3 n = normalize(input.normal);
    float3 turned = inside(n, input.toSurface);
    if (!front) n = turned;
    float3 base = materialColor;
    if (modelBits & HAS_COLOR) base *= texel.rgb;
    float metal = materialMetal, rough = materialRoughness;
    float2 uv = input.uv * materialTiling;
    float4 roughTexel = modelRoughness.SampleBias(wrapSampler, uv, textureDetail.y);
    float4 metalTexel = modelMetal.SampleBias(wrapSampler, uv, textureDetail.y);
    if (modelBits & HAS_ROUGHNESS) rough *= roughTexel[(modelBits >> ROUGHNESS_CHANNEL) & 3];
    if (modelBits & HAS_METAL) metal *= metalTexel[(modelBits >> METAL_CHANNEL) & 3];
    float3 bump = modelNormal.SampleBias(wrapSampler, uv, textureDetail.y).rgb;
    if (modelBits & GREEN_DOWN) bump.g = 1 - bump.g;
    // The basis comes from the coordinates before they repeat, so that another tiling
    // across than down does not lean the relief.
    if (modelBits & HAS_NORMAL) n = bumped(n, input.toSurface, input.uv, bump, materialNormalStrength);
    // A perfect mirror would show the Sun as a point.
    Surfacing s = { saturate(base), n, saturate(metal), clamp(rough, 0.05, 1) };
    return s;
}

GBuffer modelMaterial(ModelSurface input, bool front, float4 texel) {
    Surfacing s = surfacing(input, front, texel);
    return materialSample(s.base, s.normal, s.metal, s.rough,
                          classWithSpecular(MATERIAL_STANDARD, materialSpecular));
}

float4 colorTexel(ModelSurface input) {
    return modelColor.SampleBias(wrapSampler, input.uv * materialTiling, textureDetail.y);
}

GBuffer model_ps(ModelSurface input, bool front : SV_IsFrontFace) {
    return modelMaterial(input, front, colorTexel(input));
}

GBuffer model_cutout_ps(ModelSurface input, bool front : SV_IsFrontFace) {
    float4 texel = colorTexel(input);
    clip(texel.a - materialCutoff);
    return modelMaterial(input, front, texel);
}

// What a transparent surface adds to what is behind it, lit as the deferred pass lights the
// others: its colour, already scaled by how much it covers, then that share. It is not in
// the G-buffer, so it takes its own air and its own water.
float4 seeThrough(ModelSurface input, bool front) {
    float4 texel = colorTexel(input);
    clip(texel.a - materialCutoff);
    // Glass seen from behind turns its whole normal, or each triangle of a curved pane
    // would show.
    if (!front) input.normal = -input.normal;
    Surfacing s = surfacing(input, true, texel);
    float cover = materialOpacity;
    if (modelBits & HAS_COLOR) cover *= texel.a;
    cover = saturate(cover);
    float3 world = camera.xyz + input.toSurface;
    float3 direction = normalize(input.toSurface);
    // The body of the surface fades with its opacity, but not what it mirrors: a metal
    // gives its colour to its mirror, and keeps it.
    float3 color = shadeSurface(world, s.normal, s.base * lerp(cover, 1, s.metal), s.metal, s.rough,
                                materialSpecular, false, 0, 0, 1);
    // What it mirrors does not go through, more of it at grazing angles.
    float mirrored = fresnel(abs(dot(s.normal, direction)), 0.04).x * (1 - s.rough);
    cover = max(cover + (1 - cover) * mirrored, 1.0 / 255);
    color = aerialColor(camera.xyz, world, color / cover, horizonRadiance(direction)) * cover;
    // Under water, it fades with the water that is in front of it.
    float water = waterTint.w > 0.5 ? waterSurface.Load(int3(input.position.xy, 0)).z : 0;
    if (water > 0 && water < input.position.w) {
        float kept = exp((water - input.position.w) / waterOptics.y);
        color *= kept;
        cover *= kept;
    }
    return float4(color, cover);
}

// The depth of the scene hides the surface, which writes none.
[earlydepthstencil]
Weighted model_glass_ps(ModelSurface input, bool front : SV_IsFrontFace) {
    return weighted(seeThrough(input, front), input.position.w);
}

// The same, kept in the list of its pixel while the pool has room.
[earlydepthstencil]
Weighted model_glass_layered_ps(ModelSurface input, bool front : SV_IsFrontFace) {
    float4 color = seeThrough(input, front);
    if (keepFragment(uint2(input.position.xy), color, input.position.w, transparencyRoom.x)) {
        return (Weighted)0;
    }
    return weighted(color, input.position.w);
}

// A shadow map has its own texels, so the shadows take no `textureDetail`: the finer levels
// that upscaling asks of the view would only make them dearer.
void model_shadow_ps(ModelSurface input) {
    clip(modelColor.Sample(wrapSampler, input.uv * materialTiling).a - materialCutoff);
}

// A billboard takes its normal and what light reaches it from the other pictures of its atlas.
GBuffer model_billboard_ps(BillboardSurface input) {
    float4 texel = colorTexel(input.surface);
    clip(texel.a - materialCutoff);
    float4 light = modelNormal.SampleBias(wrapSampler, input.surface.uv, textureDetail.y);
    float3 local = billboardNormal(light.rgb);
    float3 n = float3(dot(input.x, local), dot(input.y, local), dot(input.z, local));
    n /= max(length(n), 1e-30);
    // The Sun in the space of the model, as `turned` takes the viewer there.
    float3 toSun = input.x * sun.x + input.y * sun.y + input.z * sun.z;
    toSun /= max(length(toSun), 1e-30);
    float4 sides = modelRoughness.SampleBias(wrapSampler, input.surface.uv, textureDetail.y);
    float share = billboardSunShare(sides, light.a, toSun);
    float3 base = materialColor * texel.rgb * lerp(BILLBOARD_OCCLUDED, 1, light.a);
    return materialSample(base, n, share, max(input.lift, BILLBOARD_LIFT_MARGIN),
                          MATERIAL_STANDARD + MATERIAL_BILLBOARD);
}

// A level of voxels (`voxels.hlsli`). The vertices of its box hold a corner and the one
// across from it, and the numbers of the grid.
struct VoxelSurface {
    // As the shaders that write a depth farther than that of the box must have it.
    linear noperspective centroid float4 position : SV_Position;
    // The point of the box from the camera, then the same in the space of the model.
    float3 toSurface : WORLD;
    float3 place : PLACE;
    // In the space of the model: the camera, or in the shadows the way that the light goes,
    // as long as a metre of the world.
    nointerpolation float3 eye : EYE;
    nointerpolation float3 least : LEAST;
    nointerpolation float3 most : MOST;
    nointerpolation uint4 grid : GRID;
    // The rows that take a normal of the model to the world.
    nointerpolation float3 x : NORMALX;
    nointerpolation float3 y : NORMALY;
    nointerpolation float3 z : NORMALZ;
    nointerpolation uint slice : SLICE;
};

// How near the camera can come to the box before it is taken to be inside, in metres.
static const float VOXEL_NEAR = 1;

VoxelSurface boxed(ModelVertex v, Placement at) {
    VoxelSurface o;
    o.least = min(v.p, v.n);
    o.most = max(v.p, v.n);
    o.grid = voxelGrid(v.uv);
    float3 a = cross(at.y.xyz, at.z.xyz), b = cross(at.z.xyz, at.x.xyz), c = cross(at.x.xyz, at.y.xyz);
    // A direction of the world in the space of the model, by the inverse of the matrix.
    float det = dot(at.x.xyz, a);
    float3 way = modelPass == 1 ? -sun.xyz : camera.xyz - float3(at.x.w, at.y.w, at.z.w);
    o.eye = (a * way.x + b * way.y + c * way.z) / (abs(det) > 1e-30 ? det : 1e-30);
    bool within = false;
    float3 p = v.p;
    if (modelPass != 1) {
        float margin = VOXEL_NEAR / max(length(at.x.xyz), 1e-6);
        within = all(o.eye > o.least - margin) && all(o.eye < o.most + margin);
        // Seen from inside, the box is mirrored, which turns its faces inward.
        if (within) p.x = o.least.x + o.most.x - p.x;
    }
    ModelVertex corner = { p, v.n, v.uv };
    ModelSurface surface = placed(corner, at);
    o.position = surface.position;
    // The pixel shader only says that its depth is farther than that of the box: from
    // inside, the box stands as near as can be.
    if (within) o.position.z = o.position.w;
    o.toSurface = surface.toSurface;
    o.place = p;
    o.x = a;
    o.y = b;
    o.z = c;
    o.slice = shadowSlice;
    return o;
}

VoxelSurface model_voxel_vs(ModelVertex v, uint instance : SV_InstanceID) {
    return boxed(v, placements[modelList[firstModel + instance]]);
}

VoxelSurface model_voxel_scattered_vs(ModelVertex v, uint instance : SV_InstanceID) {
    return boxed(v, scatteredPlacement(instance));
}

GBuffer model_voxel_ps(VoxelSurface input, out float depth : SV_DepthLessEqual) {
    float t;
    int2 texel;
    float3 face;
    depth = 0;
    // The ray from the camera, which is at the box for `t` = 1.
    if (!marched(modelColor, input.least, input.most, input.grid, input.eye, input.place - input.eye, 0,
                 t, texel, face)) {
        discard;
    }
    float4 clip = projectView(camera.xyz + input.toSurface * t);
    depth = clip.z / clip.w;
    float3 base = materialColor * modelColor.Load(int3(texel, 0)).rgb;
    // The roughness and the metal, in one picture of one texel if the voxels are alike.
    uint2 size;
    modelRoughness.GetDimensions(size.x, size.y);
    float4 surface = modelRoughness.Load(int3(min(texel, int2(size) - 1), 0));
    float rough = materialRoughness * surface[(modelBits >> ROUGHNESS_CHANNEL) & 3];
    float metal = materialMetal * surface[(modelBits >> METAL_CHANNEL) & 3];
    float3 n = face;
    if (modelBits & HAS_NORMAL) n = voxelNormal(modelNormal.Load(int3(texel, 0)).xyz, face);
    n = normalize(float3(dot(input.x, n), dot(input.y, n), dot(input.z, n)));
    // What each voxel loses of its highlights is in the red.
    return materialSample(saturate(base), n, saturate(metal), clamp(rough, 0.05, 1),
                          classWithSpecular(MATERIAL_STANDARD, materialSpecular * (1 - surface.r)));
}

// The shadow of the voxels: the depth of the first one that the light meets. The bias that
// the rasterizer gives the meshes is given here, as it does not reach a written depth.
void model_voxel_shadow_ps(VoxelSurface input, out float depth : SV_DepthGreaterEqual) {
    // The width of a texel of the shadow map: the light is a parallel one.
    float texelWidth = length(cross(ddx(input.toSurface), sun.xyz));
    float t;
    int2 texel;
    float3 face;
    depth = 0;
    if (!marched(modelColor, input.least, input.most, input.grid, input.place, input.eye, -1e20,
                 t, texel, face)) {
        discard;
    }
    float3 hit = camera.xyz + input.toSurface - sun.xyz * t;
    float4 light = mul(lightProjection[input.slice], float4(hit, 1));
    float3 n = normalize(float3(dot(input.x, face), dot(input.y, face), dot(input.z, face)));
    float facing = max(abs(dot(n, sun.xyz)), 0.25);
    float slope = sqrt(saturate(1 - facing * facing)) / facing;
    float depthOfAMetre = length(lightProjection[input.slice][2].xyz);
    depth = light.z / light.w + depthOfAMetre * texelWidth * 1.25 * slope + 0.000006;
}
