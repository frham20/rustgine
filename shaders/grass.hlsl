#include "terrain_surface.hlsli"
#include "gbuffer.hlsli"
#include "grass_common.hlsli"
#include "ground_stack.hlsli"


// The pictures of the materials of the blades and of the plants among them, see
// `grass_looks.rs`.
// Five for each biome: the blades, then the plants.
Texture2D<float4> grassColors[40] : register(t81);
Texture2D<float4> grassNormals[40] : register(t121);
Texture2D<float4> grassRoughness[40] : register(t161);

StructuredBuffer<Patch> patches : register(t2);
ByteAddressBuffer grassDrawData : register(t13);
cbuffer GrassDraw : register(b2) { uint patchBase; }

static const uint VERTICES_PER_BLADE = 8;
static const uint GROUP_SIZE = 32;

// The blades of grass are species 0 of each biome; its plants are the others.
static const uint GRASS_SPECIES = 5;
static const uint SPECIES_ROWS = 5;
static const uint SHAPE_NONE = 0;
static const uint SHAPE_BLADE = 1;
static const uint SHAPE_LEAF = 2;
static const uint SHAPE_FLOWER = 3;
// What a blade makes: the ribbon of the grass or of a plant, a leaf, or the two parts of
// a flower.
static const uint PART_RIBBON = 0;
static const uint PART_LEAF = 1;
static const uint PART_STEM = 2;
static const uint PART_HEAD = 3;
// The flags of a material, as those of a material of a model, and that there is one.
static const uint GRASS_HAS_COLOR = 1;
static const uint GRASS_HAS_NORMAL = 2;
static const uint GRASS_HAS_ROUGHNESS = 4;
static const uint GRASS_GREEN_DOWN = 16;
static const uint GRASS_HAS_MATERIAL = 32;
static const uint GRASS_ROUGHNESS_CHANNEL = 8;
// How far out the corners of the octagon of a head lie, so that the circle inside it is 1.
static const float HEAD_CORNER = 1.0824;

struct Species {
    float4 patches;  // Shape, share, cover and size of the patches.
    float4 size;     // Height, width and the cells of the atlas across and down.
    float4 color;    // And the roughness.
    float4 heart;    // And the strength of the relief.
    float4 material; // Flags and cutout.
};

Species speciesOf(uint index) {
    Species s;
    uint row = index * SPECIES_ROWS;
    s.patches = grassSpecies[row];
    s.size = grassSpecies[row + 1];
    s.color = grassSpecies[row + 2];
    s.heart = grassSpecies[row + 3];
    s.material = grassSpecies[row + 4];
    return s;
}

float random01(uint seed) {
    return float(hash(seed) >> 8) * (1.0 / 16777216.0);
}

float gradient(int2 cell, float2 offset) {
    uint direction = hash(asuint(cell.x) ^ hash(asuint(cell.y)));
    float2 signs = float2((direction & 1u) != 0, (direction & 2u) != 0) * 2.0 - 1.0;
    return dot(signs, offset);
}

float fieldNoise(float2 pos) {
    int2 cell = int2(floor(pos));
    float2 f = frac(pos);
    float2 blend = f * f * f * (f * (6.0 * f - 15.0) + 10.0);
    float bottom = lerp(gradient(cell, f), gradient(cell + int2(1, 0), f - float2(1, 0)), blend.x);
    float top = lerp(gradient(cell + int2(0, 1), f - float2(0, 1)),
                     gradient(cell + 1, f - 1), blend.x);
    return lerp(bottom, top, blend.y);
}

struct Blade {
    float3 root;
    float3 middle; // Control points relative to the anchored root; of a head, its centre.
    float3 tip;    // Of a head, the other axis of its plane.
    float3 side;
    float width;   // Of a head, its radius.
    float taper;
    float groundBlend;
    float tint;
    uint kind;     // The species, the part and the cell of the atlas: see `kindOf`.
};

// Where a species of a biome is in `grassSpecies` and in the pictures.
uint indexOf(uint biome, uint species) { return biome * GRASS_SPECIES + species; }

uint kindOf(uint species, uint biome, uint part, uint cell) {
    return species | (biome << 4) | (part << 8) | (cell << 16);
}
uint speciesIn(uint kind) { return kind & 15; }
uint biomeIn(uint kind) { return (kind >> 4) & 15; }

// The plant of a biome that grows at a place in place of a blade of grass, or 0 for
// grass. Each takes its share of the blades within its patches.
uint speciesAt(uint biome, float2 root, float roll) {
    float taken = 0;
    [unroll] for (uint index = 1; index < GRASS_SPECIES; ++index) {
        float4 patches = grassSpecies[indexOf(biome, index) * SPECIES_ROWS];
        if (patches.x == SHAPE_NONE) continue;
        float inside = 1;
        [branch] if (patches.z < 1) {
            float threshold = lerp(0.45, -0.45, patches.z);
            float noise = fieldNoise(root / patches.w + float2(37.1, 11.7) * index);
            inside = smoothstep(threshold - 0.06, threshold + 0.06, noise);
        }
        taken += patches.y * inside;
        if (roll < taken) return index;
    }
    return 0;
}

// The biome whose grass a blade takes among those of the layers of its place, by
// `roll`. `grassy` is how much of the ground has grass, and `dense` as much of it as the
// biomes grow next to the densest one.
uint biomeAt(float shares[GROUND_LAYERS], float roll, out float grassy, out float dense) {
    float weights[MAX_BIOMES];
    [unroll] for (uint i = 0; i < MAX_BIOMES; ++i) weights[i] = 0;
    grassy = 0;
    dense = 0;
    [loop] for (uint slot = 0; slot < GROUND_LAYERS; ++slot) {
        if (!layerGrass(slot)) continue;
        uint biome = layerBiome(slot);
        float weight = shares[slot] * grassBiomes[2 * biome].w;
        weights[biome] += weight;
        grassy += shares[slot];
        dense += weight;
    }
    float left = roll * dense;
    uint picked = 0;
    [loop] for (uint biome = 0; biome < MAX_BIOMES; ++biome) {
        if (weights[biome] <= 0) continue;
        picked = biome;
        if (left < weights[biome]) break;
        left -= weights[biome];
    }
    return picked;
}

float2 rootOf(Patch patch, uint seed) {
    float scattering = 6.2831853 * random01(seed + 2);
    float radius = patch.radius * sqrt(random01(seed + 3));
    return patch.center + radius * float2(cos(scattering), sin(scattering));
}

bool growBlade(Patch patch, uint bladeIndex, out Blade blade) {
    uint seed = hash(patch.seed ^ hash(bladeIndex));
    // Blades go by pairs: both of a pair have the biome and the species that grow where
    // the first one does, so that the stem and the head of a flower are of one plant.
    uint pairSeed = hash(patch.seed ^ hash(bladeIndex & ~1u));
    float2 pairRoot = rootOf(patch, pairSeed);
    float4 pairGround = groundSurface(pairRoot);
    // Grass roots stay fixed to the local basin, independently of camera LOD.
    float4 land = landforms.SampleLevel(landformSampler, float3(pairRoot * mapExtent.x + 0.5, 0), 0);
    float shares[GROUND_LAYERS];
    float3 pairWorld = float3(pairRoot.x, pairGround.x, pairRoot.y);
    groundShares(groundPlace(pairWorld, normalize(pairGround.yzw), land, 0),
                 groundPaintAt(pairRoot, 0), shares);
    float grassy, dense;
    uint biome = biomeAt(shares, random01(pairSeed + 10), grassy, dense);
    uint species = speciesAt(biome, pairRoot, random01(pairSeed + 8));
    float4 patches = grassSpecies[indexOf(biome, species) * SPECIES_ROWS];
    float4 size = grassSpecies[indexOf(biome, species) * SPECIES_ROWS + 1];
    uint shape = species == 0 ? SHAPE_NONE : uint(patches.x);
    uint last = bladeIndex; // The last blade of the plant, which it takes to be drawn.
    if (shape == SHAPE_FLOWER) {
        seed = pairSeed;
        last = bladeIndex | 1;
    }
    float2 root = rootOf(patch, seed);
    float4 ground = seed == pairSeed ? pairGround : groundSurface(root);
    blade.root = float3(root.x, ground.x, root.y);
    // Thin the blades across mixed materials using a seed that stays fixed as the camera moves.
    float coverage = smoothstep(0.22, 0.82, grassy) * (1 - smoothstep(0.1, 0.5, land.a))
                   * smoothstep(lakeLevel + SHORE_WET_M, lakeLevel + 1.0, blade.root.y);
    // A biome of a sparser grass than the densest keeps fewer blades.
    float kept = grassy > 0 ? coverage * dense / grassy : 0;
    if (kept < 1.0 && random01(seed + 7) >= kept) {
        blade = (Blade)0;
        return false;
    }

    float growth = patch.fade * lerp(0.45, 1.0, coverage);
    float heading = 6.2831853 * random01(seed + 1);
    float2 direction = float2(cos(heading), sin(heading));
    float height = patch.height * grassBiomes[2 * biome + 1].x
                 * lerp(0.65, 1.35, random01(seed + 4)) * growth;

    float phase = grassParams.x + dot(root, float2(0.92, -0.39)) + 3.0 * fieldNoise(root * 0.16);
    float2 wind = float2(0.32 * sin(0.65 * phase), 0.15 * sin(1.30 * phase + 0.9));
    // A picture cuts its own shape out of a rectangle, which leans less than a blade.
    bool pictured = (asuint(grassSpecies[indexOf(biome, species) * SPECIES_ROWS + 4].x) & GRASS_HAS_COLOR) != 0;
    float lean = 0.46;
    if (species != 0) {
        height = size.x * lerp(0.75, 1.25, random01(seed + 4)) * growth;
        lean = pictured ? 0.12 : (shape == SHAPE_FLOWER ? 0.18 : 0.46);
    }
    float2 bend = height * (direction * lean + wind * (shape == SHAPE_FLOWER ? 0.5 : 1.0));
    float3 middle = float3(0, height, 0);
    float3 tip = float3(bend.x, height, bend.y);

    // AMD's length estimate uses the end-to-end chord and the control polygon.
    float arc = (2.0 * length(tip) + length(middle) + length(tip - middle)) / 3.0;
    float scale = height / arc;
    blade.middle = middle * scale;
    blade.tip = tip * scale;
    blade.side = float3(-direction.y, 0, direction.x);
    float present = patch.widthScale * saturate(patch.bladeCount - float(last)) * growth;
    blade.width = lerp(0.013, 0.027, random01(seed + 5)) * present;
    blade.taper = saturate(patch.widthScale - 1.0);
    // Fade contrast as blades shrink so subpixel blades don't read as dark specks.
    blade.groundBlend = 1.0 - patch.fade * patch.fade;
    blade.tint = random01(seed + 6);

    uint cells = max(uint(size.z), 1u) * max(uint(size.w), 1u);
    uint cell = hash(seed + 9) % cells;
    uint part = PART_RIBBON;
    if (species != 0) {
        float half = 0.5 * size.y * lerp(0.8, 1.2, random01(seed + 5)) * present;
        blade.width = half;
        blade.taper = 0;
        if (shape == SHAPE_LEAF) {
            part = PART_LEAF;
            float reach = max(height, size.y * 1.8 * growth);
            float2 out1 = reach * (direction + 0.25 * wind);
            blade.middle = float3(0.5 * out1.x, 1.3 * height, 0.5 * out1.y);
            blade.tip = float3(out1.x, height, out1.y);
        } else if (shape == SHAPE_FLOWER) {
            if ((bladeIndex & 1) == 0) {
                part = PART_STEM;
                blade.width = 0.0035 * present;
            } else {
                part = PART_HEAD;
                // The head lies on the top of the stem, tipped a little the way it leans.
                float3 up = normalize(float3(0.45 * direction.x + wind.x, 1,
                                             0.45 * direction.y + wind.y));
                blade.middle = blade.tip + float3(0, 0.002, 0);
                blade.tip = normalize(cross(up, blade.side));
            }
        }
    }
    blade.kind = kindOf(species, biome, part, cell);
    return true;
}

struct GrassVertex {
    float4 position : SV_Position;
    float3 world : TEXCOORD0;
    float3 normal : TEXCOORD1;
    float bladeHeight : TEXCOORD2;
    nointerpolation float tint : TEXCOORD3;
    nointerpolation float groundBlend : TEXCOORD4;
    // Across and down the picture of the part, and how wide the ribbon is there next to
    // the part, see `pictureAt`.
    float3 uv : TEXCOORD5;
    nointerpolation uint kind : TEXCOORD6;
};

// The corner of the head of a flower: an octagon, in the order of a strip.
GrassVertex headVertex(Blade blade, uint localIndex) {
    float turn = 0.78539816 * float((localIndex + 1) / 2) * ((localIndex & 1) != 0 ? 1.0 : -1.0);
    float2 p = HEAD_CORNER * float2(cos(turn), sin(turn));
    GrassVertex output;
    output.world = blade.root + blade.middle + blade.width * (p.x * blade.side + p.y * blade.tip);
    output.position = projectView(output.world);
    output.normal = normalize(cross(blade.tip, blade.side));
    if (output.normal.y < 0) output.normal = -output.normal;
    output.bladeHeight = 1;
    output.tint = blade.tint;
    output.groundBlend = blade.groundBlend;
    output.uv = float3(p.x, 0.5 + 0.5 * p.y, 1);
    output.kind = blade.kind;
    return output;
}

GrassVertex ribbonVertex(Blade blade, uint localIndex) {
    uint species = speciesIn(blade.kind);
    uint part = (blade.kind >> 8) & 0xff;
    if (part == PART_HEAD) return headVertex(blade, localIndex);

    float t = float(localIndex / 2) / 3.0;
    float sideSign = (localIndex & 1) != 0 ? 1.0 : -1.0;
    float nearProfile = lerp(lerp(0.76, 1.0, t), lerp(1.0, 0.025, t), t);
    float slenderProfile = lerp(0.02, 0.94, (1.0 - t) * (1.0 - 0.5 * t));
    float profile = lerp(nearProfile, slenderProfile, blade.taper);
    if (species != 0 && part != PART_STEM) {
        uint row = indexOf(biomeIn(blade.kind), species) * SPECIES_ROWS;
        if ((asuint(grassSpecies[row + 4].x) & GRASS_HAS_COLOR) != 0) {
            profile = 1; // Its picture cuts the shape out.
        } else if (part == PART_LEAF) {
            const float4 oval = float4(0.14, 1.0, 0.84, 0.03);
            profile = oval[localIndex / 2];
        }
    }
    float width = profile * blade.width;
    float3 center = lerp(t * blade.middle, lerp(blade.middle, blade.tip, t), t);
    float3 tangent = lerp(blade.middle, blade.tip - blade.middle, t);
    GrassVertex output;
    output.world = blade.root + center + sideSign * width * blade.side;
    output.position = projectView(output.world);
    output.normal = normalize(cross(blade.side, tangent));
    output.bladeHeight = part == PART_LEAF ? t : center.y / blade.tip.y;
    output.tint = blade.tint;
    output.groundBlend = blade.groundBlend;
    output.uv = float3(sideSign * profile, 1.0 - t, profile);
    output.kind = blade.kind;
    return output;
}

GrassVertex grass_vs(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {
    Blade blade;
    if (growBlade(patches[patchBase + instance], vertex / VERTICES_PER_BLADE, blade)) {
        return ribbonVertex(blade, vertex % VERTICES_PER_BLADE);
    }
    // The instanced path shares a fixed index buffer, so reject the whole blade at the near plane.
    GrassVertex clipped = (GrassVertex)0;
    clipped.position = float4(0, 0, -1, 1);
    return clipped;
}

groupshared Blade blades[MESH_BLADES];
groupshared uint acceptedMask;

[numthreads(GROUP_SIZE, 1, 1)]
[outputtopology("triangle")]
void grass_ms(uint3 group : SV_GroupID, uint lane : SV_GroupIndex,
              out vertices GrassVertex vertices[MESH_BLADES * VERTICES_PER_BLADE],
              out indices uint3 triangles[MESH_BLADES * TRIANGLES_PER_BLADE]) {
    uint patchIndex = group.y * MESH_GROUPS_X + group.x;
    Patch patch = (Patch)0;
    if (patchIndex < grassDrawData.Load(0)) {
        patch = patches[patchIndex];
    }
    uint candidates = uint(ceil(patch.bladeCount)) - patch.firstBlade;
    if (lane == 0) acceptedMask = 0;
    GroupMemoryBarrierWithGroupSync();

    Blade blade;
    bool accepted = false;
    if (lane < candidates) {
        accepted = growBlade(patch, patch.firstBlade + lane, blade);
        if (accepted) InterlockedOr(acceptedMask, 1u << lane);
    }
    GroupMemoryBarrierWithGroupSync();

    uint mask = acceptedMask;
    uint bladeCount = countbits(mask);
    uint vertexCount = bladeCount * VERTICES_PER_BLADE;
    uint triangleCount = bladeCount * TRIANGLES_PER_BLADE;
    SetMeshOutputCounts(vertexCount, triangleCount);
    if (accepted) {
        // Compact the accepted blades without changing their relative draw order.
        uint index = countbits(mask & ((1u << lane) - 1u));
        blades[index] = blade;
    }
    GroupMemoryBarrierWithGroupSync();

    for (uint vertex = lane; vertex < vertexCount; vertex += GROUP_SIZE) {
        vertices[vertex] = ribbonVertex(blades[vertex / VERTICES_PER_BLADE], vertex % VERTICES_PER_BLADE);
    }
    for (uint primitiveIndex = lane; primitiveIndex < triangleCount; primitiveIndex += GROUP_SIZE) {
        uint blade = primitiveIndex / TRIANGLES_PER_BLADE;
        uint local = primitiveIndex % TRIANGLES_PER_BLADE;
        uint start = blade * VERTICES_PER_BLADE + (local & ~1u);
        triangles[primitiveIndex] = start + ((local & 1) == 0 ? uint3(0, 1, 2) : uint3(2, 1, 3));
    }
}

// The place on the picture of a part, from 0 to 1. The distance from the middle and the
// width come apart to the pixel: divided in the vertices, the picture of a tapered ribbon
// would fold along the diagonal of each of its quads.
float2 pictureAt(float3 uv) {
    return float2(0.5 + 0.5 * uv.x / max(uv.z, 1e-4), uv.y);
}

// The normal `n` bent by the slopes of a normal map, up the picture and along it, from
// how the place and the coordinates of the picture change across the screen.
float3 bentByMap(float3 n, float3 world, float2 uv, float2 slope) {
    float3 dp1 = ddx(world), dp2 = ddy(world);
    float2 duv1 = ddx(uv), duv2 = ddy(uv);
    float3 dp2perp = cross(dp2, n), dp1perp = cross(n, dp1);
    float facing = dot(dp1, dp2perp) < 0 ? -1.0 : 1.0;
    float3 across = (dp2perp * duv1.x + dp1perp * duv2.x) * facing;
    float3 down = (dp2perp * duv1.y + dp1perp * duv2.y) * facing;
    float scale = rsqrt(max(max(dot(across, across), dot(down, down)), 1e-20));
    return normalize(n + scale * (across * slope.x - down * slope.y));
}

// The shape and the colours of the head of a flower without a picture: eight petals
// around a heart. `p` is across the head, 1 at the end of a petal.
float3 plainHead(float2 p, Species s, float tint) {
    float away = length(p);
    float petal = sqrt(abs(cos(4 * atan2(p.y, p.x) + 6.2831853 * tint)));
    clip(lerp(0.48, 1.0, petal) - away);
    if (away < 0.3) return s.heart.rgb * lerp(0.75, 1.0, away / 0.3);
    return s.color.rgb * lerp(0.78, 1.0, saturate(away));
}

// A blade of grass that wears no material.
GBuffer plainBlade(GrassVertex input, bool front) {
    // The normal of the ribbon is on the side from which its triangles turn counterclockwise, which
    // is the back one for this pipeline. Turn it toward the camera.
    float3 ribbonNormal = normalize(input.normal) * (front ? -1.0 : 1.0);
    float3 normal = normalize(lerp(float3(0, 1, 0), ribbonNormal, 0.40 * (1.0 - input.groundBlend)));
    float mottling = saturate(0.55 + 0.60 * fieldNoise(input.world.xz * 0.45));
    float variation = saturate(0.68 * mottling + 0.32 * input.tint);
    float3 base = meadowBladeColor(variation);
    base *= lerp(0.30, 1.0, pow(saturate(input.bladeHeight), 1.5));
    if (input.groundBlend > 0.0) {
        base = lerp(base, meadowCanopyColor(meadowVariation(input.world.xz, 0)), input.groundBlend);
    }
    float material = lerp(MATERIAL_GRASS, MATERIAL_MATTE_GROUND, input.groundBlend);
    float3 color = grassBiomes[2 * biomeIn(input.kind)].rgb;
    return materialSample(tintMeadow(base, color), normal, 0, 0.96, material);
}

// The pixels of a grass with neither plants nor material. A shader of its own: one that also
// holds what those need costs half as much again, even for the blades that skip it.
GBuffer grass_plain_ps(GrassVertex input, bool front : SV_IsFrontFace) {
    return plainBlade(input, front);
}

GBuffer grass_ps(GrassVertex input, bool front : SV_IsFrontFace) {
    uint species = speciesIn(input.kind);
    uint biome = biomeIn(input.kind);
    [branch] if (species == 0
                 && (asuint(grassSpecies[indexOf(biome, 0) * SPECIES_ROWS + 4].x)
                     & GRASS_HAS_MATERIAL) == 0) {
        return plainBlade(input, front);
    }
    uint index = indexOf(biome, species);
    uint part = (input.kind >> 8) & 0xff;
    uint cell = input.kind >> 16;
    Species s = speciesOf(index);
    uint bits = asuint(s.material.x);
    // The stem of a flower is plain green: the material is that of its head.
    if (part == PART_STEM) bits = 0;

    // The picture of the cell of the atlas that the blade took.
    float2 cells = max(s.size.zw, 1);
    float2 at = pictureAt(input.uv);
    float2 uv = (float2(cell % uint(cells.x), cell / uint(cells.x)) + saturate(at)) / cells;
    float2 dx = ddx(at) / cells * textureDetail.x, dy = ddy(at) / cells * textureDetail.x;
    float3 picture = 1;
    float rough = 0.96;
    float2 slope = 0;
    [branch] if (bits & GRASS_HAS_MATERIAL) {
        rough = s.color.a;
        if (bits & GRASS_HAS_COLOR) {
            float4 texel = grassColors[NonUniformResourceIndex(index)]
                .SampleGrad(landformSampler, uv, dx, dy);
            clip(texel.a - (s.material.y > 0 ? s.material.y : 0.5));
            picture = texel.rgb;
        }
        if (bits & GRASS_HAS_ROUGHNESS) {
            float4 texel = grassRoughness[NonUniformResourceIndex(index)]
                .SampleGrad(landformSampler, uv, dx, dy);
            rough *= texel[(bits >> GRASS_ROUGHNESS_CHANNEL) & 3];
        }
        if (bits & GRASS_HAS_NORMAL) {
            float2 bump = grassNormals[NonUniformResourceIndex(index)]
                .SampleGrad(landformSampler, uv, dx, dy).rg * 2 - 1;
            if (bits & GRASS_GREEN_DOWN) bump.y = -bump.y;
            slope = bump * (s.heart.a / max(sqrt(saturate(1 - dot(bump, bump))), 0.25));
        }
        rough = clamp(rough, 0.05, 1);
    } else if (species != 0 && part != PART_STEM) {
        rough = s.color.a;
    }

    float3 normal;
    if (part == PART_HEAD) {
        normal = normalize(input.normal);
    } else {
        // The normal of the ribbon is on the side from which its triangles turn
        // counterclockwise, which is the back one for this pipeline. Turn it toward the camera.
        normal = normalize(input.normal) * (front ? -1.0 : 1.0);
    }
    if (bits & GRASS_HAS_NORMAL) normal = bentByMap(normal, input.world, uv, slope);
    // Thin blades are lit mostly as the ground is; a head and a relief keep their own.
    float own = part == PART_HEAD ? 1.0 : (bits & GRASS_HAS_NORMAL) != 0 ? 0.75 : 0.40;
    normal = normalize(lerp(float3(0, 1, 0), normal, own * (1.0 - input.groundBlend)));

    float mottling = saturate(0.55 + 0.60 * fieldNoise(input.world.xz * 0.45));
    float variation = saturate(0.68 * mottling + 0.32 * input.tint);
    float along = saturate(input.bladeHeight);
    float3 base;
    bool green = true; // Whether the colour of the grass of the biome tints it.
    if (part == PART_HEAD) {
        green = false;
        if (bits & GRASS_HAS_COLOR) {
            base = picture * s.color.rgb;
        } else {
            base = plainHead(at * 2 - 1, s, input.tint);
        }
    } else {
        if (species == 0) {
            base = picture * s.color.rgb * lerp(0.85, 1.15, variation);
        } else if (part == PART_STEM) {
            base = meadowBladeColor(variation);
        } else {
            green = false;
            base = picture * s.color.rgb * lerp(0.75, 1.2, variation);
            // The rib along a plain leaf.
            if (part == PART_LEAF && (bits & GRASS_HAS_COLOR) == 0) {
                base *= lerp(1.35, 1.0, saturate(abs(at.x - 0.5) * 8));
            }
        }
        base *= part == PART_LEAF ? lerp(0.6, 1.0, along) : lerp(0.30, 1.0, pow(along, 1.5));
    }
    if (input.groundBlend > 0.0) {
        float3 canopy = meadowCanopyColor(meadowVariation(input.world.xz, 0));
        base = lerp(base, green ? canopy : lerp(canopy, base, 0.5), input.groundBlend);
    }
    float material = lerp(MATERIAL_GRASS, MATERIAL_MATTE_GROUND, input.groundBlend);
    base = green ? tintMeadow(base, grassBiomes[2 * biome].rgb) : base;
    return materialSample(saturate(base), normal, 0, rough, material);
}
