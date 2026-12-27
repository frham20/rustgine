Texture2DArray<float4> terrainTiles : register(t12);
Texture2DArray<float2> rockSlopes : register(t17);
SamplerState terrainSampler : register(s1);
#include "ground_layers.hlsli"

float3 triplanarRock(uint layer, float repeat, float3 p, float3 dx, float3 dy, float3 weights) {
    p /= repeat;
    dx /= repeat;
    dy /= repeat;
    return weights.x * terrainTiles.SampleGrad(terrainSampler, float3(p.zy, layer), dx.zy * textureDetail.x, dy.zy * textureDetail.x).rgb
         + weights.y * terrainTiles.SampleGrad(terrainSampler, float3(p.xz, layer), dx.xz * textureDetail.x, dy.xz * textureDetail.x).rgb
         + weights.z * terrainTiles.SampleGrad(terrainSampler, float3(p.xy, layer), dx.xy * textureDetail.x, dy.xy * textureDetail.x).rgb;
}

float3 triplanarSlope(uint layer, float repeat, float3 p, float3 dx, float3 dy, float3 w) {
    p /= repeat;
    dx /= repeat;
    dy /= repeat;
    float2 x = rockSlopes.SampleGrad(terrainSampler, float3(p.zy, layer), dx.zy * textureDetail.x, dy.zy * textureDetail.x);
    float2 y = rockSlopes.SampleGrad(terrainSampler, float3(p.xz, layer), dx.xz * textureDetail.x, dy.xz * textureDetail.x);
    float2 z = rockSlopes.SampleGrad(terrainSampler, float3(p.xy, layer), dx.xy * textureDetail.x, dy.xy * textureDetail.x);
    return w.x * float3(0,x.y,x.x) + w.y * float3(y.x,0,y.y) + w.z * float3(z.x,z.y,0);
}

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
};

// A tile of the ground seen from above, one repeat of it covering a unit of `uv`.
float3 sampleTile(uint layer, float2 uv, float2 dx, float2 dy) {
    return terrainTiles.SampleGrad(terrainSampler, float3(uv, layer), dx * textureDetail.x, dy * textureDetail.x).rgb;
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
    float dry = dryGround(p.y);
    // The blades grow where the layers have grass.
    float grass = grassShare(shares);
    float distanceBlend = smoothstep(8.0, 38.0, distance(camera.xyz, p));
    // This blend stands for the blades at a distance, and goes with them.
    float canopyGrass = grassOff != 0 ? 0 : 0.58 * distanceBlend * grass;

    // The looks of the program that are tiles, their share, and the materials and colours.
    float3 base = 0, own = 0, gradient = 0;
    float roughness = 0;
    // What the program draws of the rock, the scree and the snow, weighted by the tint
    // of their layers, and their shares.
    float3 rockTint = 0, screeTint = 0, snowTint = 0;
    float rockShare = 0, screeShare = 0, snowShare = 0;
    float rockScale = 0, screeScale = 0;
    float drawn = 0;
    [loop] for (uint slot = 0; slot < GROUND_LAYERS; ++slot) {
        float share = shares[slot];
        if (share <= 0.002) continue;
        drawn += share;
        uint look = layerLook(slot);
        float3 tint = layerData(slot, 0).rgb;
        // Of a look of the program: how much larger than its own its pictures repeat.
        float scale = layerData(slot, 1).x;
        // Each look of the program is one pattern, so that a layer is of one colour all
        // over: the rock, the scree and the snow are added after the loop.
        if (look == LOOK_CHECKER) {
            // On the one plane that the ground faces most, as two grids over each other
            // read as a blend of two: from above, or from a side on the steep ground.
            float3 facing = abs(n);
            bool above = facing.y >= max(facing.x, facing.z), alongX = facing.x >= facing.z;
            float2 q = above ? p.xz : alongX ? p.zy : p.xy;
            float2 qx = above ? dx.xz : alongX ? dx.zy : dx.xy;
            float2 qy = above ? dy.xz : alongX ? dy.zy : dy.xy;
            base += share * tint * checker(q / scale, qx / scale, qy / scale);
            roughness += share * 0.95;
        } else if (look == LOOK_MEADOW) {
            float repeat = 2.0 * scale;
            float3 meadow = sampleTile(0, xz / repeat, dx.xz / repeat, dy.xz / repeat);
            // The same colour as the blades as their coverage thins.
            meadow = lerp(meadow, MEADOW_CANOPY_COLOR, canopyGrass);
            base += share * tint * tintMeadow(meadow, layerGrassColor(slot));
            roughness += share * 0.97;
        } else if (look == LOOK_FOREST_FLOOR) {
            float repeat = 1.7 * scale;
            base += share * tint * sampleTile(6, xz / repeat, dx.xz / repeat, dy.xz / repeat);
            roughness += share * 0.98;
        } else if (look == LOOK_EARTH) {
            float repeat = 1.35 * scale;
            base += share * tint * sampleTile(8, xz / repeat, dx.xz / repeat, dy.xz / repeat);
            roughness += share * 0.94;
        } else if (look == LOOK_ROCK) {
            rockTint += share * tint;
            rockShare += share;
            rockScale += share * scale;
        } else if (look == LOOK_SCREE) {
            screeTint += share * tint;
            screeShare += share;
            screeScale += share * scale;
        } else if (look == LOOK_SNOW) {
            snowTint += share * tint;
            snowShare += share;
        } else {
            LayerSample one = layerTriplanar(slot, p, dx, dy, w);
            // Where grass grows on it, it takes the green of the blades as they thin.
            if (layerGrass(slot)) {
                one.color = tintMeadow(lerp(one.color, MEADOW_CANOPY_COLOR, canopyGrass), layerGrassColor(slot));
            }
            own += share * one.color;
            gradient += share * one.gradient;
            roughness += share * one.roughness;
        }
    }

    // Only what a pixel shows is worked out: the rock for a cliff, the gravel for a
    // scree, the snow for a snow field.
    float3 color = base + own;
    [branch] if (rockShare > 0) {
        // From three sides, as a cliff is not seen from above.
        float repeat = 8.0 * rockScale / rockShare;
        color += rockTint * 1.15 * triplanarRock(12, repeat, p, dx, dy, w);
        gradient += rockShare * triplanarSlope(0, repeat, p, dx, dy, w);
        roughness += rockShare * 0.78;
    }
    [branch] if (screeShare > 0) {
        float repeat = 3.2 * screeScale / screeShare;
        float3 gravel = sampleTile(15, xz / repeat, dx.xz / repeat, dy.xz / repeat);
        float2 grit = rockSlopes.SampleGrad(terrainSampler, float3(xz / repeat, 2), dx.xz / repeat * textureDetail.x, dy.xz / repeat * textureDetail.x);
        color += screeTint * gravel * float3(0.965, 0.94, 0.89);
        gradient += screeShare * float3(grit.x, 0, grit.y);
        roughness += screeShare * 0.94;
    }
    [branch] if (snowShare > 0) {
        color += snowTint * float3(0.795, 0.84, 0.87);
        roughness += snowShare * 0.72;
    }

    GeologySurface s;
    // The shares that were too small to draw are made up for by the others.
    s.color = color / drawn;
    s.roughness = roughness / drawn;
    gradient /= drawn;
    gradient -= n * dot(n,gradient);
    gradient /= max(1.0, length(gradient) / 1.35);
    s.normal = normalize(n - gradient);
    // Replace the mottled gaps between subpixel crowns with mean stand cover.
    float crownPixels = 6.5 * terrainParams.z / max(1, distance(camera.xyz, p));
    float canopy = land.b * canopyBlend(crownPixels) * (1 - snowShare) * dry;
    s.color = lerp(s.color, CANOPY_COLOR, canopy * 0.90);
    s.normal = normalize(lerp(s.normal, float3(0,1,0), canopy * 0.65));
    // Where the layer that the editor lights up is, bright; the rest, grey. The land
    // beyond the map has none.
    [branch] if (painted && groundHighlight < GROUND_LAYERS) {
        float grey = dot(s.color, float3(0.2126, 0.7152, 0.0722));
        s.color = lerp(grey.xxx * 0.5, float3(0.9, 0.2, 0.02), saturate(shares[groundHighlight]));
    }
    return s;
}
