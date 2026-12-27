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

// A value and its analytic world-space gradient. Carrying both through the
// warped bedding avoids screen-quad steps and keeps highlights fixed in space.
float4 geologyNoise(float4 u, float4 v, float3 dx, float3 dy) {
    float2 cell = floor(float2(u.w,v.w));
    float2 t = frac(float2(u.w,v.w)), f = t*t*(3-2*t);
    float a = terrainHash(cell), b = terrainHash(cell + float2(1,0));
    float c = terrainHash(cell + float2(0,1)), d = terrainHash(cell + 1);
    float2 slope = 6*t*(1-t) * float2(lerp(b-a,d-c,f.y),lerp(c-a,d-b,f.x));
    float2 duvDx = float2(dot(u.xyz, dx), dot(v.xyz, dx));
    float2 duvDy = float2(dot(u.xyz, dy), dot(v.xyz, dy));
    float weight = noiseWeight(max(length(duvDx), length(duvDy)));
    return float4(weight * (slope.x*u.xyz + slope.y*v.xyz),
                  lerp(0.5, lerp(lerp(a,b,f.x),lerp(c,d,f.x),f.y), weight));
}

struct GeologySurface {
    float3 color;
    float3 normal;
    float roughness;
};

float3 sampleTile(uint layer, float2 uv, float2 dx, float2 dy) {
    // Give adjacent variants different orientations without changing a tile's projection as it blends.
    const float2x2 rotation = float2x2(0.8, -0.6, 0.6, 0.8);
    if ((layer & 1) != 0) {
        uv = mul(rotation, uv) + float2(0.37, 0.71);
        dx = mul(rotation, dx);
        dy = mul(rotation, dy);
    }
    return terrainTiles.SampleGrad(terrainSampler, float3(uv, layer), dx * textureDetail.x, dy * textureDetail.x).rgb;
}

float3 sampleFamily(uint firstLayer, float selector, float repeatMeters, float2 xz, float2 dx, float2 dy) {
    float blend = saturate(selector) * 3;
    uint variant = min(uint(blend), 2u);
    float t = smoothstep(0.0, 1.0, blend - variant);
    float2 uv = xz / repeatMeters;
    return lerp(sampleTile(firstLayer + variant, uv, dx / repeatMeters, dy / repeatMeters),
                sampleTile(firstLayer + variant + 1, uv, dx / repeatMeters, dy / repeatMeters), t);
}

// The ground at a place with a unit normal: the layers that lie there, composed. From
// far, the looks of the program of the meadow, the forest floor, the earth and the
// tiles of the rock turn into `farColor`, `farBlend` of the way. A pixel shader calls
// it outside any branch, as it takes the derivatives of `p`.
GeologySurface groundSurfaceAt(float3 p, float3 n, float3 farColor, float farBlend, bool painted) {
    float3 dx = ddx(p), dy = ddy(p);
    float footprint = max(length(dx.xz), length(dy.xz));
    float2 xz = p.xz;
    GroundPaint paint = (GroundPaint)0;
    [branch] if (painted) paint = groundPaintAt(xz, footprint);
    float4 land = landformsAt(xz, dx.xz, dy.xz);
    GroundPlace place = groundPlace(p, n, land, footprint);
    float shares[GROUND_LAYERS];
    groundShares(place, paint, shares);

    float3 w = planeShares(n);
    float slope = length(n.xz);
    float dry = dryGround(p.y);
    float4 x = float4(1,0,0,p.x), y = float4(0,1,0,p.y), z = float4(0,0,1,p.z);
    float4 massField = geologyNoise(x * 0.0043, z * 0.0043, dx, dy);
    float mass = massField.w;
    // The blades grow where the layers have grass.
    float grass = grassShare(shares);
    float distanceBlend = smoothstep(8.0, 38.0, distance(camera.xyz, p));
    // This blend stands for the blades at a distance, and goes with them.
    float canopyGrass = grassOff != 0 ? 0 : 0.58 * distanceBlend * grass;
    float3 canopyColor = meadowCanopyColor(meadowVariation(xz, footprint));

    // The looks of the program that are tiles, their share, and the materials and colours.
    float3 base = 0, own = 0, gradient = 0;
    float baseShare = 0, roughness = 0;
    // What the program draws of the rock, the scree and the snow, weighted by the tint
    // of their layers, and their shares.
    float3 rockTint = 0, screeTint = 0, snowTint = 0;
    float rockShare = 0, screeShare = 0, snowShare = 0;
    float screeScale = 0;
    float drawn = 0;
    [loop] for (uint slot = 0; slot < GROUND_LAYERS; ++slot) {
        float share = shares[slot];
        if (share <= 0.002) continue;
        drawn += share;
        uint look = layerLook(slot);
        float3 tint = layerData(slot, 0).rgb;
        // Of a look of the program: how much larger than its own its pictures repeat.
        float scale = layerData(slot, 1).x;
        if (look == LOOK_MEADOW) {
            float3 meadow = 0;
            float variation = meadowVariation(xz, footprint);
            [branch] if (farBlend < 1) {
                float selector = 0.55 * (1.0 - place.moisture) + 1.3 * variation - 0.30;
                meadow = sampleFamily(0, selector, 2.0 * scale, xz, dx.xz, dy.xz);
            }
            // The same meadow palette as the blades as their coverage thins.
            meadow = lerp(meadow, meadowCanopyColor(variation), canopyGrass);
            base += share * tint * tintMeadow(meadow, layerGrassColor(slot));
            baseShare += share;
            roughness += share * 0.97;
        } else if (look == LOOK_FOREST_FLOOR) {
            float variation = filteredMottling(xz * 0.069 + float2(75, 29), footprint * 0.069);
            float litter = 1.45 * variation + 0.45 * (1.0 - place.moisture) - 0.25;
            [branch] if (farBlend < 1) base += share * tint * sampleFamily(4, litter, 1.7 * scale, xz, dx.xz, dy.xz);
            baseShare += share;
            roughness += share * 0.98;
        } else if (look == LOOK_EARTH) {
            float variation = filteredMottling(xz * 0.058 + float2(34, 12), footprint * 0.058);
            float selector = 1.4 * variation + 0.42 * slope - 0.24;
            // Under the water, the sand and the gravel only: not the compacted earth.
            selector = lerp(lerp(0.34, 1.0, saturate(selector)), selector, dry);
            [branch] if (farBlend < 1) base += share * tint * sampleFamily(8, selector, 1.35 * scale, xz, dx.xz, dy.xz);
            baseShare += share;
            roughness += share * 0.94;
        } else if (look == LOOK_ROCK) {
            // Some of the ground of the slope shows through the rock.
            float variation = filteredMottling(xz * 0.034 + float2(8, 56), footprint * 0.034);
            // Under the water, the limestone and the shale only: not the lichen.
            float selector = 1.5 * variation - 0.25;
            selector = lerp(min(selector, 0.30), selector, dry);
            [branch] if (farBlend < 1) base += 0.2 * share * tint * sampleFamily(12, selector, 3.6 * scale, xz, dx.xz, dy.xz);
            baseShare += 0.2 * share;
            rockTint += 0.8 * share * tint;
            rockShare += 0.8 * share;
        } else if (look == LOOK_SCREE) {
            screeTint += share * tint;
            screeShare += share;
            screeScale += share * scale;
        } else if (look == LOOK_SNOW) {
            snowTint += share * tint;
            snowShare += share;
        } else {
            LayerSample one = layerTriplanar(slot, p, dx, dy, w);
            // The broad masses of a cliff, which one repeating picture does not have.
            one.color *= lerp(1, lerp(0.82, 1.18, mass), smoothstep(30.0, 50.0, place.slope));
            // Where grass grows on it, it takes the green of the blades as they thin.
            if (layerGrass(slot)) {
                one.color = tintMeadow(lerp(one.color, canopyColor, canopyGrass), layerGrassColor(slot));
            }
            own += share * one.color;
            gradient += share * one.gradient;
            roughness += share * one.roughness;
        }
    }

    // Retain broad color variation past the distance where the texture mips average out.
    float broadVariation = lerp(0.78, 1.12, filteredMottling(xz * 0.007 + 7, footprint * 0.007));
    // Distant slopes resolve into forest floor and broad rock faces as the individual
    // tile variations become too small to distinguish. What was painted keeps its look.
    base = lerp(base * broadVariation, farColor * baseShare, farBlend * (1 - paint.coverage));

    // Only what a pixel shows is worked out: the rock for a cliff, the gravel for a
    // scree, the snow for a snow field.
    // Tilted bedding is visible at valley scale. A second, oblique family of joints
    // breaks it into blocks. Remove subpixel bands before differencing.
    float4 strike = 0.83*x - 0.56*z;
    float4 bed = 0.44*x + y - 0.26*z + 85 * (massField - float4(0,0,0,0.5));
    float4 foldField = 0;
    [branch] if (rockShare > 0 || snowShare > 0) foldField = geologyNoise(strike * 0.014, bed * 0.014, dx, dy);
    float fold = foldField.w;
    float3 color = base + own * broadVariation;
    [branch] if (rockShare > 0) {
        float4 beds = geologyNoise(strike * 0.012 + 1.3*foldField, bed * 0.051 + 2.6*foldField, dx, dy);
        float4 joint = geologyNoise((strike + 0.34*y)*0.035 + foldField*1.9, (bed - 0.15*strike)*0.009 + massField*1.9, dx, dy);
        float edge = saturate((abs(joint.w - 0.48) - 0.018) / 0.112);
        float jointWidth = abs(dot(joint.xyz,dx)) + abs(dot(joint.xyz,dy));
        float broken = (1 - smoothstep(0.045, 0.19, jointWidth))
                     * (1 - smoothstep(5, 26, length(dx) + length(dy))) * smoothstep(0.18, 0.70, fold);
        float joints = (1 - edge*edge*(3-2*edge)) * broken;
        float3 limestone = triplanarRock(12, 8, p, dx, dy, w);
        float3 shale = triplanarRock(13, 15, p, dx, dy, w);
        // Metre-scale grain disappears naturally in the mips. Broader fractured
        // slabs retain relief on the same faces when seen from across the lake.
        float3 macro = p + float3(24 * fold, 17 * mass, 0);
        float3 macroDx = dx + float3(24 * dot(foldField.xyz,dx), 17 * dot(massField.xyz,dx), 0);
        float3 macroDy = dy + float3(24 * dot(foldField.xyz,dy), 17 * dot(massField.xyz,dy), 0);
        float3 blocks = triplanarRock(13, 185, macro, macroDx, macroDy, w);
        float relief = dot(blocks, float3(0.22, 0.70, 0.08));
        float lithology = smoothstep(0.22, 0.82, 0.48 * beds.w + 0.32 * mass + 0.20 * fold);
        float3 stone = lerp(shale * float3(0.93,0.95,0.98), limestone * 1.22, lithology);
        stone *= (0.69 + 2.5 * relief + 0.26 * fold) * (1 - 0.29 * joints);

        float3 rockGradient = 1.9 * beds.xyz + 5.0 * foldField.xyz
            + 2.7 * broken * sign(joint.w - 0.48) * (6*edge*(1-edge) / 0.112) * joint.xyz;
        rockGradient += triplanarSlope(1, 185, macro, macroDx, macroDy, w);
        rockGradient += 0.75 * lerp(triplanarSlope(1,15,p,dx,dy,w), triplanarSlope(0,8,p,dx,dy,w), lithology);
        color += rockTint * stone;
        gradient += rockShare * rockGradient;
        roughness += rockShare * 0.78;
    }
    [branch] if (screeShare > 0) {
        float repeat = 3.2 * screeScale / screeShare;
        float3 gravel = terrainTiles.SampleGrad(terrainSampler, float3(xz / repeat, 15), dx.xz / repeat * textureDetail.x, dy.xz / repeat * textureDetail.x).rgb;
        float fan = geologyNoise(strike * 0.022, bed * 0.006, dx, dy).w;
        gravel *= lerp(float3(0.75,0.77,0.80), float3(1.18,1.11,0.98), fan);
        float2 grit = rockSlopes.SampleGrad(terrainSampler, float3(xz / repeat, 2), dx.xz / repeat * textureDetail.x, dy.xz / repeat * textureDetail.x);
        color += screeTint * gravel;
        gradient += screeShare * float3(grit.x, 0, grit.y);
        roughness += screeShare * 0.94;
    }
    [branch] if (snowShare > 0) {
        float3 snow = lerp(float3(0.69,0.76,0.82), float3(0.90,0.92,0.92), 0.65 * fold + 0.35 * mass);
        color += snowTint * snow;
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
