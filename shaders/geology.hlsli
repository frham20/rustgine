SamplerState terrainSampler : register(s1);
#include "ground_layers.hlsli"

// The brightness of the checker: white and grey squares of one by one. To count the tens,
// the greys are light (0.6) and dark (0.2) by turns from one square of ten by ten to the
// next; the whites are all alike. It is averaged over the pixel, which covers `dx` by `dy`
// of the small squares, so that they do not sparkle far off. The product of the two sizes
// is averaged as one, or a seam would show along the edges of the large squares.
float checker(float2 p, float2 dx, float2 dy) {
    float2 width = abs(dx) + abs(dy) + 1e-3;
    float2 lo = p - 0.5 * width, hi = p + 0.5 * width;
    // Along each axis, the integrals of a sign that turns at each small square and of one
    // that turns at each large one. That of their product is the first, under the second.
    float2 smallLo = 1 - abs(2 * frac(0.5 * lo) - 1), smallHi = 1 - abs(2 * frac(0.5 * hi) - 1);
    float2 largeLo = 10 - abs(20 * frac(0.05 * lo) - 10), largeHi = 10 - abs(20 * frac(0.05 * hi) - 10);
    float2 small = (smallHi - smallLo) / width;
    float2 large = (largeHi - largeLo) / width;
    float2 both = (smallHi * sign(0.5 - frac(0.05 * hi)) - smallLo * sign(0.5 - frac(0.05 * lo))) / width;
    // 1 on white and -1 on grey, the same of light and dark, and their product.
    float white = -small.x * small.y, light = -large.x * large.y, turned = both.x * both.y;
    return 0.7 + 0.3 * white + 0.1 * light - 0.1 * turned;
}

struct GeologySurface {
    float3 color;
    float3 normal;
    float roughness;
    float specular;
};

// The ground that the sea keeps wet is darker and shines.
void wetGround(inout GeologySurface ground, float3 world) {
    float wet = seaWetness(world);
    ground.color *= lerp(1, 0.45, wet);
    ground.roughness = lerp(ground.roughness, 0.18, wet);
    ground.specular = lerp(ground.specular, 1, wet);
}

// The ground at a place with a unit normal: the layers that lie there, composed. A pixel
// shader calls it outside any branch, as it takes the derivatives of `p`.
GeologySurface groundSurfaceAt(float3 p, float3 n, bool painted) {
    float3 dx = ddx(p), dy = ddy(p);
    float footprint = max(length(dx.xz), length(dy.xz));
    float2 xz = p.xz;
    GroundPaint paint = (GroundPaint)0;
    [branch] if (painted) paint = groundPaintAt(xz, footprint);
    float4 land = landformsAt(xz, dx.xz, dy.xz);
    GroundPlace place = groundPlace(p, n, land);
    float shares[GROUND_LAYERS];
    groundShares(place, paint, shares);

    float3 w = planeShares(n);
    // The blades grow where the layers have grass.
    float grass = grassShare(shares);
    float away = distance(camera.xyz, p);
    float distanceBlend = smoothstep(8.0, 38.0, away);
    // This blend stands for the blades at a distance, and goes with them.
    float canopyGrass = grassOff != 0 ? 0 : 0.58 * distanceBlend * grass;

    // The checkers, then the materials and the plain colours.
    float3 base = 0, own = 0, gradient = 0;
    float roughness = 0, muted = 0;
    float drawn = 0;
    [loop] for (uint slot = 0; slot < GROUND_LAYERS; ++slot) {
        float share = shares[slot];
        if (share <= 0.002) continue;
        drawn += share;
        float3 tint = layerData(slot, 0).rgb;
        if (layerLook(slot) == LOOK_CHECKER) {
            // How much larger than its own the squares are.
            float scale = layerData(slot, 1).x;
            // On the one plane that the ground faces most, as two grids over each other
            // read as a blend of two: from above, or from a side on the steep ground.
            float3 facing = abs(n);
            bool above = facing.y >= max(facing.x, facing.z), alongX = facing.x >= facing.z;
            float2 q = above ? p.xz : alongX ? p.zy : p.xy;
            float2 qx = above ? dx.xz : alongX ? dx.zy : dx.xy;
            float2 qy = above ? dy.xz : alongX ? dy.zy : dy.xy;
            base += share * tint * checker(q / scale, qx / scale, qy / scale);
            roughness += share * 0.95;
        } else {
            float2 shown;
            [unroll] for (uint detail = 0; detail < GROUND_DETAILS; ++detail) {
                shown[detail] = bandWeight(away, layerData(slot, GROUND_DETAIL + DETAIL_VECTORS * detail + 2));
            }
            LayerSample one = layerTriplanar(slot, p, dx, dy, w, shown);
            // Where grass grows on it, it takes the green of the blades as they thin.
            if (layerGrass(slot)) {
                one.color = tintMeadow(lerp(one.color, MEADOW_CANOPY_COLOR, canopyGrass), layerGrassColor(slot));
            }
            // Over the grass, or the canopy would hide what the details vary.
            own += share * one.color * one.variation;
            gradient += share * one.gradient;
            roughness += share * one.roughness;
            muted += share * ((asuint(layerData(slot, 1).w) >> GROUND_MUTED) & 255) / 255.0;
        }
    }

    float3 color = base + own;

    GeologySurface s;
    // The shares that were too small to draw are made up for by the others.
    s.color = color / drawn;
    s.roughness = roughness / drawn;
    s.specular = 1 - muted / drawn;
    gradient /= drawn;
    gradient -= n * dot(n,gradient);
    gradient /= max(1.0, length(gradient) / 1.35);
    s.normal = normalize(n - gradient);
    // Where the layer that the editor lights up is, bright; the rest, grey. The land
    // beyond the map has none.
    [branch] if (painted && groundHighlight < GROUND_LAYERS) {
        float grey = dot(s.color, float3(0.2126, 0.7152, 0.0722));
        s.color = lerp(grey.xxx * 0.5, float3(0.9, 0.2, 0.02), saturate(shares[groundHighlight]));
    }
    return s;
}
