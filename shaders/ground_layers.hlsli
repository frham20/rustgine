// The look of the layers of the ground that wear a material or a plain colour: the
// pictures of their materials, in the table of the frame, and `layerData`. Include it
// after `terrainSampler`.
#pragma once
#include "ground_stack.hlsli"

// The colours of the materials of the 16 layers, then their normals, then their
// roughness; then the same for the materials of their near details, and of their far ones.
Texture2D<float4> groundPictures[144] : register(t201);
static const uint GROUND_COLORS = 0;
static const uint GROUND_NORMALS = 1;
static const uint GROUND_ROUGHNESS = 2;
// The sets of pictures: those of the layer, then of each of its details.
static const uint GROUND_LAYER_SET = 0;
static const uint GROUND_DETAILS = 2;

// Where the tiling of a layer is among its vectors, then the first of those of its
// details, as `scene.rs` lays them out.
static const uint GROUND_TILING = 5;
static const uint GROUND_DETAIL = 6;
static const uint DETAIL_VECTORS = 3;
static const uint TILING_HEX = 1;

// The flags of a layer, as those of a material of a model.
static const uint GROUND_HAS_COLOR = 1;
static const uint GROUND_HAS_NORMAL = 2;
static const uint GROUND_HAS_ROUGHNESS = 4;
static const uint GROUND_GREEN_DOWN = 16;
static const uint GROUND_ROUGHNESS_CHANNEL = 8;
// The 8 bits from this one say how much of its highlights a material loses, in 255ths, as
// `muted` of src/renderer/ground.rs writes it.
static const uint GROUND_MUTED = 16;

struct LayerSample {
    float3 color;
    float roughness;
    // What its relief takes from the normal of the ground.
    float3 gradient;
    // What its details multiply its colour by.
    float3 variation;
};

// One copy of the pictures of a set: where it is read, how it is turned from the place
// that it stands for, and its share of that place.
struct Copy {
    float2 uv, dx, dy;
    float2x2 turn;
    float weight;
};

float2x2 turnBy(float cosine, float sine) { return float2x2(cosine, -sine, sine, cosine); }

float4 readPicture(uint set, uint picture, uint layer, Copy at) {
    uint index = (3 * set + picture) * GROUND_LAYERS + layer;
    return groundPictures[NonUniformResourceIndex(index)].SampleGrad(
        terrainSampler, at.uv, at.dx * textureDetail.x, at.dy * textureDetail.x);
}

// The relief of a normal map as a slope: along the picture and up it.
float2 bumpSlope(float2 texel, uint bits, float strength) {
    float2 bump = texel * 2 - 1;
    if (bits & GROUND_GREEN_DOWN) bump.y = -bump.y;
    return bump * (strength / max(sqrt(saturate(1 - dot(bump, bump))), 0.25));
}

// The slope of a turned copy, as one of the place that it stands for. A picture goes down
// its rows as its green goes up, hence the signs.
float2 turnedBack(float2 slope, float2x2 turn) {
    return mul(float2(slope.x, -slope.y), turn) * float2(1, -1);
}

// Three numbers from 0 to 1 of a corner of the grid of the hex tiles.
float3 hexRandom(int2 corner) {
    uint3 h = uint3(asuint(corner), 0x9e3779b9u) * 1664525u + 1013904223u;
    h.x += h.y * h.z;
    h.y += h.z * h.x;
    h.z += h.x * h.y;
    h ^= h >> 16;
    h.x += h.y * h.z;
    h.y += h.z * h.x;
    h.z += h.x * h.y;
    return float3(h >> 8) / 16777216.0;
}

// The three hex tiles over `uv`, from the tiling of a layer (Mikkelsen, "Practical
// Real-Time Hex-Tiling", JCGT 2022): the tiles are centred on the corners of a grid of
// triangles, and the pixel takes each as it is near its corner. Each is shifted and
// turned by its own amount about its centre.
void hexCopies(float4 tiling, float exponent, float2 uv, float2 dx, float2 dy, out Copy copies[3]) {
    float size = tiling.y, rotation = tiling.z, offset = tiling.w;
    float2 p = uv / size;
    float2 skewed = float2(p.x - 0.57735027 * p.y, 1.15470054 * p.y);
    int2 base = int2(floor(skewed));
    float2 f = frac(skewed);
    float z = 1 - f.x - f.y;
    bool low = z > 0;
    int2 corners[3] = {base + (low ? int2(0, 0) : int2(1, 1)),
                       base + (low ? int2(0, 1) : int2(1, 0)),
                       base + (low ? int2(1, 0) : int2(0, 1))};
    float3 closeness = low ? float3(z, f.y, f.x) : float3(-z, 1 - f.y, 1 - f.x);
    // Scaled by the largest, so that a sharp exponent cannot lose all three.
    float3 weights = pow(max(closeness, 0) / max(closeness.x, max(closeness.y, closeness.z)), exponent);
    [unroll] for (uint i = 0; i < 3; ++i) {
        float3 random = hexRandom(corners[i]);
        float sine, cosine;
        sincos((random.z * 2 - 1) * rotation, sine, cosine);
        float2x2 turn = turnBy(cosine, sine);
        float2 centre = float2(corners[i].x + 0.5 * corners[i].y, 0.8660254 * corners[i].y) * size;
        copies[i].uv = mul(turn, uv - centre) + centre + random.xy * offset;
        copies[i].dx = mul(turn, dx);
        copies[i].dy = mul(turn, dy);
        copies[i].turn = turn;
        copies[i].weight = weights[i];
    }
}

// The hex tiles of the pictures of a layer at `uv`.
void hexPictures(uint layer, float2 uv, float2 dx, float2 dy,
                 inout float3 color, inout float roughness, inout float2 slope) {
    float4 maps = layerData(layer, 1);
    uint bits = asuint(maps.w);
    Copy copies[3];
    hexCopies(layerData(layer, GROUND_TILING), layerData(layer, 4).y, uv, dx, dy, copies);
    float3 weights = float3(copies[0].weight, copies[1].weight, copies[2].weight);
    weights /= dot(weights, 1.0.xxx);
    if (bits & GROUND_HAS_COLOR) {
        float3 texels[3];
        float3 bright;
        [unroll] for (uint i = 0; i < 3; ++i) {
            texels[i] = readPicture(GROUND_LAYER_SET, GROUND_COLORS, layer, copies[i]).rgb;
            bright[i] = dot(texels[i], float3(0.2126, 0.7152, 0.0722));
        }
        // What stands out in a copy wins over the others: less of a blur.
        weights *= lerp(1.0.xxx, bright / max(dot(bright, weights), 1e-4), 0.6);
        weights /= dot(weights, 1.0.xxx);
        color *= weights.x * texels[0] + weights.y * texels[1] + weights.z * texels[2];
    }
    float texel = 0;
    float2 relief = 0;
    [unroll] for (uint i = 0; i < 3; ++i) {
        if (bits & GROUND_HAS_ROUGHNESS) {
            uint channel = (bits >> GROUND_ROUGHNESS_CHANNEL) & 3;
            texel += weights[i] * readPicture(GROUND_LAYER_SET, GROUND_ROUGHNESS, layer, copies[i])[channel];
        }
        if (bits & GROUND_HAS_NORMAL) {
            float2 bump = readPicture(GROUND_LAYER_SET, GROUND_NORMALS, layer, copies[i]).rg;
            relief += weights[i] * turnedBack(bumpSlope(bump, bits, maps.z), copies[i].turn);
        }
    }
    if (bits & GROUND_HAS_ROUGHNESS) roughness *= texel;
    slope = relief;
}

// Two copies, each shifted by another amount every few repeats, that go into each other.
void shiftedPictures(uint layer, float2 uv, float2 dx, float2 dy,
                     inout float3 color, inout float roughness, inout float2 slope) {
    float4 maps = layerData(layer, 1);
    uint bits = asuint(maps.w);
    float shift = mottling(uv * 0.27) * 8;
    float at = floor(shift), blend = shift - at;
    Copy first, second;
    first.uv = uv + frac(sin(float2(3, 7) * at));
    second.uv = uv + frac(sin(float2(3, 7) * (at + 1)));
    first.dx = second.dx = dx;
    first.dy = second.dy = dy;
    first.turn = second.turn = turnBy(1, 0);
    first.weight = second.weight = 0;
    float3 one = 1, other = 1;
    if (bits & GROUND_HAS_COLOR) {
        one = readPicture(GROUND_LAYER_SET, GROUND_COLORS, layer, first).rgb;
        other = readPicture(GROUND_LAYER_SET, GROUND_COLORS, layer, second).rgb;
    }
    // Where the two differ most, the one that is ahead wins sooner: less of a blur.
    blend = smoothstep(0.2, 0.8, blend - 0.1 * dot(one - other, 1));
    color *= lerp(one, other, blend);
    if (bits & GROUND_HAS_ROUGHNESS) {
        uint channel = (bits >> GROUND_ROUGHNESS_CHANNEL) & 3;
        float4 texel = lerp(readPicture(GROUND_LAYER_SET, GROUND_ROUGHNESS, layer, first),
                            readPicture(GROUND_LAYER_SET, GROUND_ROUGHNESS, layer, second), blend);
        roughness *= texel[channel];
    }
    if (bits & GROUND_HAS_NORMAL) {
        float2 bump = lerp(readPicture(GROUND_LAYER_SET, GROUND_NORMALS, layer, first).rg,
                           readPicture(GROUND_LAYER_SET, GROUND_NORMALS, layer, second).rg, blend);
        slope = bumpSlope(bump, bits, maps.z);
    }
}

// The pictures of a layer at `uv`, and the slope of their relief: along the picture and
// up it. Its tiling hides that they repeat.
void layerPictures(uint layer, float2 uv, float2 dx, float2 dy,
                   out float3 color, out float roughness, out float2 slope) {
    float4 look = layerData(layer, 0);
    uint bits = asuint(layerData(layer, 1).w);
    color = look.rgb;
    roughness = look.a;
    slope = 0;
    if ((bits & (GROUND_HAS_COLOR | GROUND_HAS_NORMAL | GROUND_HAS_ROUGHNESS)) == 0) return;
    [branch] if (uint(layerData(layer, GROUND_TILING).x) == TILING_HEX) {
        hexPictures(layer, uv, dx, dy, color, roughness, slope);
    } else {
        shiftedPictures(layer, uv, dx, dy, color, roughness, slope);
    }
}

// What a copy of a detail changes: its colour and its roughness around the average of
// the material, by `color` and `roughness`, and the relief of its normal map.
void readDetail(uint layer, uint set, Copy at, float share, float3 strength, uint bits,
                inout float3 variation, inout float roughness, inout float2 slope) {
    float relief = strength.x, color = strength.y, rough = strength.z;
    // The smallest level of a picture is its average. A picture without smaller levels
    // has none, and only its relief shows.
    [branch] if (color > 0 && (bits & GROUND_HAS_COLOR)) {
        uint index = (3 * set + GROUND_COLORS) * GROUND_LAYERS + layer;
        uint width, height, levels;
        groundPictures[NonUniformResourceIndex(index)].GetDimensions(0, width, height, levels);
        if (levels > 1) {
            float3 mean = groundPictures[NonUniformResourceIndex(index)].SampleLevel(terrainSampler, 0.5.xx, 32).rgb;
            float3 ratio = min(readPicture(set, GROUND_COLORS, layer, at).rgb / max(mean, 1e-3), 3);
            variation += share * color * (ratio - 1);
        }
    }
    [branch] if (rough > 0 && (bits & GROUND_HAS_ROUGHNESS)) {
        uint index = (3 * set + GROUND_ROUGHNESS) * GROUND_LAYERS + layer;
        uint channel = (bits >> GROUND_ROUGHNESS_CHANNEL) & 3;
        uint width, height, levels;
        groundPictures[NonUniformResourceIndex(index)].GetDimensions(0, width, height, levels);
        if (levels > 1) {
            float mean = groundPictures[NonUniformResourceIndex(index)].SampleLevel(terrainSampler, 0.5.xx, 32)[channel];
            roughness += share * rough * (readPicture(set, GROUND_ROUGHNESS, layer, at)[channel] - mean);
        }
    }
    [branch] if (relief > 0 && (bits & GROUND_HAS_NORMAL)) {
        float2 bump = readPicture(set, GROUND_NORMALS, layer, at).rg;
        slope += share * turnedBack(bumpSlope(bump, bits, relief), at.turn);
    }
}

// The details of a layer on a plane, over its pictures. `place` is on the plane in
// metres, and `shown` how much of each detail the distance leaves. A detail that may be
// is cut into hex tiles where the layer is.
void layerDetails(uint layer, float2 place, float2 dx, float2 dy, float2 shown,
                  inout float3 variation, inout float roughness, inout float2 slope) {
    [unroll] for (uint detail = 0; detail < GROUND_DETAILS; ++detail) {
        uint first = GROUND_DETAIL + DETAIL_VECTORS * detail;
        float4 look = layerData(layer, first + 1);
        [branch] if (shown[detail] <= 0 || !any(look.xyz)) continue;
        float4 scale = layerData(layer, first);
        float2x2 turn = turnBy(scale.z, scale.w);
        uint set = 1 + detail, bits = asuint(look.w);
        float2 uv = mul(turn, place) * scale.xy;
        float2 ux = mul(turn, dx) * scale.xy, uy = mul(turn, dy) * scale.xy;
        float2 gathered = 0;
        float3 colors = 0;
        float shine = 0;
        float4 tiling = layerData(layer, GROUND_TILING);
        float4 weighs = layerData(layer, 4);
        [branch] if (uint(tiling.x) == TILING_HEX && ((uint(weighs.z) >> detail) & 1)) {
            Copy copies[3];
            hexCopies(tiling, weighs.y, uv, ux, uy, copies);
            float total = copies[0].weight + copies[1].weight + copies[2].weight;
            [unroll] for (uint i = 0; i < 3; ++i) {
                readDetail(layer, set, copies[i], copies[i].weight / total, look.xyz, bits,
                           colors, shine, gathered);
            }
        } else {
            Copy only;
            only.uv = uv;
            only.dx = ux;
            only.dy = uy;
            only.turn = turnBy(1, 0);
            only.weight = 1;
            readDetail(layer, set, only, 1, look.xyz, bits, colors, shine, gathered);
        }
        // What is turned as a whole is turned back as a whole.
        variation *= max(1 + shown[detail] * colors, 0);
        roughness += shown[detail] * shine;
        slope += shown[detail] * turnedBack(gathered, turn);
    }
}

// The pictures of a layer and of its details on one of the planes of the world, at
// `place` on it in metres.
void layerPlane(uint layer, float2 place, float2 dx, float2 dy, float2 shown,
                out float3 color, out float3 variation, out float roughness, out float2 slope) {
    float2 repeats = layerData(layer, 1).xy;
    layerPictures(layer, place * repeats, dx * repeats, dy * repeats, color, roughness, slope);
    variation = 1;
    layerDetails(layer, place, dx, dy, shown, variation, roughness, slope);
}

// A layer laid on the three planes of the world, as slopes and cliffs take it: the
// pictures stand upright on the sides. `w` is the share of each plane, and `shown` how
// much of each detail of the layer its distance to the camera leaves.
LayerSample layerTriplanar(uint layer, float3 p, float3 dx, float3 dy, float3 w, float2 shown) {
    LayerSample s = (LayerSample)0;
    float total = 0;
    float3 color, variation;
    float roughness;
    float2 slope;
    const float2 flip = float2(1, -1);
    [branch] if (w.x > 0.02) {
        layerPlane(layer, p.zy * flip, dx.zy * flip, dy.zy * flip, shown, color, variation, roughness, slope);
        s.color += w.x * color;
        s.variation += w.x * variation;
        s.roughness += w.x * roughness;
        s.gradient -= w.x * float3(0, slope.y, slope.x);
        total += w.x;
    }
    [branch] if (w.y > 0.02) {
        layerPlane(layer, p.xz, dx.xz, dy.xz, shown, color, variation, roughness, slope);
        s.color += w.y * color;
        s.variation += w.y * variation;
        s.roughness += w.y * roughness;
        s.gradient -= w.y * float3(slope.x, 0, -slope.y);
        total += w.y;
    }
    [branch] if (w.z > 0.02) {
        layerPlane(layer, p.xy * flip, dx.xy * flip, dy.xy * flip, shown, color, variation, roughness, slope);
        s.color += w.z * color;
        s.variation += w.z * variation;
        s.roughness += w.z * roughness;
        s.gradient -= w.z * float3(slope.x, slope.y, 0);
        total += w.z;
    }
    s.color /= total;
    s.variation /= total;
    s.roughness = clamp(s.roughness / total, 0.05, 1);
    s.gradient /= total;
    return s;
}

// How much of each plane of the world a surface of unit normal `n` is seen on.
float3 planeShares(float3 n) {
    float3 w = pow(abs(n), 4);
    return w / dot(w, 1.0.xxx);
}
