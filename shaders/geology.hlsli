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

// What the materials of the ground give to its geology.
struct GroundCover {
    float3 color;     // Of the meadow, the forest floor, the earth and the rock that shows,
    float roughness;  // their roughness,
    float3 gradient;  // and the relief of those that wear their own materials.
    float rock;       // The share of rock among them.
    float keep;       // The share of what the ground places that the paint leaves to it.
    float2 deposits;  // Scree and snow that were painted.
};

GeologySurface geologySurface(float3 p, float3 n, GroundCover ground, GroundPaint paint) {
    float3 dx = ddx(p), dy = ddy(p);
    float footprint = max(length(dx), length(dy));
    float3 w = planeShares(n);
    bool ownRock = layerOwn(LAYER_ROCK), ownScree = layerOwn(LAYER_SCREE), ownSnow = layerOwn(LAYER_SNOW);
    float altitude = p.y - lakeLevel;
    float timberline = smoothstep(365, 575, altitude);
    float slope = length(n.xz);
    float steepness = slope * groundRules[1].y;
    float4 x = float4(1,0,0,p.x), y = float4(0,1,0,p.y), z = float4(0,0,1,p.z);
    float4 massField = geologyNoise(x * 0.0043, z * 0.0043, dx, dy);
    float mass = massField.w;
    // The share of the materials under the painted scree and snow that the paint leaves
    // to the ground.
    float keptBelow = ground.keep / max(1 - ground.deposits.x - ground.deposits.y, 1e-3);
    // A material of the map covers all of the rock; the look of the program lets some of
    // the ground of the slope show through.
    float cliff = max(ground.rock * (ownRock ? 1.0 : 0.8),
                      saturate(keptBelow) * smoothstep(0.51, 0.79, steepness + 0.27 * timberline + 0.07 * (mass - 0.5)));
    float4 land = landformsAt(p.xz, dx.xz, dy.xz);
    float2 deposit = depositsAt(p, n, land.rg, max(length(dx.xz),length(dy.xz)));
    if (ground.keep < 1 || any(ground.deposits > 0)) {
        // Where the brush painted, scree and snow are shares of the whole ground: what
        // the ground places, in what the paint leaves to it, and what was painted. Snow
        // lies over scree below, so the scree takes its share of what the snow leaves.
        float snowShare = deposit.y * ground.keep + ground.deposits.y;
        float screeShare = deposit.x * (1 - deposit.y) * ground.keep + ground.deposits.x;
        deposit = float2(saturate(screeShare / max(1 - snowShare, 1e-3)), saturate(snowShare));
    }

    // Only what a pixel shows is worked out: the rock for a cliff, the gravel for
    // a scree or a shingle, the snow for a snow field. A weight of exactly 0 takes
    // nothing from a term, so skipping it leaves the colour as it was.
    // Tilted bedding is visible at valley scale. A second, oblique family of
    // joints breaks it into blocks. Remove subpixel bands before differencing.
    float4 strike = 0.83*x - 0.56*z;
    float4 bed = 0.44*x + y - 0.26*z + 85 * (massField - float4(0,0,0,0.5));
    float4 foldField = 0;
    [branch] if (cliff > 0 || deposit.y > 0) foldField = geologyNoise(strike * 0.014, bed * 0.014, dx, dy);
    float fold = foldField.w;
    float3 stone = 0, rockGradient = 0;
    float rockRoughness = 0.78;
    [branch] if (cliff > 0 && ownRock) {
        LayerSample own = layerTriplanar(LAYER_ROCK, p, dx, dy, w);
        // The broad masses of the rock, which one repeating picture does not have.
        stone = own.color * lerp(0.82, 1.18, mass);
        rockRoughness = own.roughness;
        rockGradient = own.gradient;
    } else if (cliff > 0) {
        float4 beds = geologyNoise(strike * 0.012 + 1.3*foldField, bed * 0.051 + 2.6*foldField, dx, dy);
        float4 joint = geologyNoise((strike + 0.34*y)*0.035 + foldField*1.9, (bed - 0.15*strike)*0.009 + massField*1.9, dx, dy);
        float edge = saturate((abs(joint.w - 0.48) - 0.018) / 0.112);
        float jointWidth = abs(dot(joint.xyz,dx)) + abs(dot(joint.xyz,dy));
        float broken = (1 - smoothstep(0.045, 0.19, jointWidth))
                     * (1 - smoothstep(5, 26, footprint)) * smoothstep(0.18, 0.70, fold);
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
        stone = lerp(shale * float3(0.93,0.95,0.98), limestone * 1.22, lithology);
        stone *= (0.69 + 2.5 * relief + 0.26 * fold) * (1 - 0.29 * joints);

        rockGradient = 1.9 * beds.xyz + 5.0 * foldField.xyz
            + 2.7 * broken * sign(joint.w - 0.48) * (6*edge*(1-edge) / 0.112) * joint.xyz;
        rockGradient += triplanarSlope(1, 185, macro, macroDx, macroDy, w);
        rockGradient += 0.75 * lerp(triplanarSlope(1,15,p,dx,dy,w), triplanarSlope(0,8,p,dx,dy,w), lithology);
    }

    // Shingle along rivers and lakes, broken up at its edges and dark when wet.
    float patches = filteredMottling(p.xz * 0.09, footprint * 0.09);
    float shingle = smoothstep(0.04, 0.50, land.a * (0.45 + 1.1 * patches))
                  * (1 - smoothstep(0.55, 0.85, slope)) * (1 - deposit.y) * ground.keep;
    float3 gravel = 0, gravelGradient = 0;
    float gravelRoughness = 0.94, shingleRoughness = 0.85;
    [branch] if ((deposit.x > 0 || shingle > 0) && ownScree) {
        LayerSample own = layerFlat(LAYER_SCREE, p.xz, dx.xz, dy.xz);
        gravel = own.color;
        gravelGradient = own.gradient;
        gravelRoughness = shingleRoughness = own.roughness;
    } else if (deposit.x > 0 || shingle > 0) {
        gravel = terrainTiles.SampleGrad(terrainSampler, float3(p.xz / 3.2, 15), dx.xz / 3.2 * textureDetail.x, dy.xz / 3.2 * textureDetail.x).rgb;
        float fan = geologyNoise(strike * 0.022, bed * 0.006, dx, dy).w;
        gravel *= lerp(float3(0.75,0.77,0.80), float3(1.18,1.11,0.98), fan);
        float2 grit = 0;
        [branch] if (deposit.x > 0) grit = rockSlopes.SampleGrad(terrainSampler, float3(p.xz / 3.2,2), dx.xz / 3.2 * textureDetail.x, dy.xz / 3.2 * textureDetail.x);
        gravelGradient = float3(grit.x,0,grit.y);
    }
    float3 snow = lerp(float3(0.69,0.76,0.82), float3(0.90,0.92,0.92), 0.65 * fold + 0.35 * mass);
    float3 snowGradient = 0;
    float snowRoughness = 0.72;
    [branch] if (deposit.y > 0 && ownSnow) {
        LayerSample own = layerFlat(LAYER_SNOW, p.xz, dx.xz, dy.xz);
        snow = own.color;
        snowGradient = own.gradient;
        snowRoughness = own.roughness;
    }
    GeologySurface s;
    s.color = lerp(lerp(lerp(ground.color, stone, cliff), gravel, deposit.x), snow, deposit.y);
    s.roughness = lerp(lerp(lerp(ground.roughness, rockRoughness, cliff), gravelRoughness, deposit.x),
                       snowRoughness, deposit.y);

    float3 gradient = lerp(cliff * rockGradient, gravelGradient, deposit.x) * (1 - deposit.y);
    gradient += ground.gradient * ((1 - cliff) * (1 - deposit.x) * (1 - deposit.y))
              + snowGradient * deposit.y;
    gradient -= n * dot(n,gradient);
    gradient /= max(1.0, length(gradient) / 1.35);
    s.normal = normalize(n - gradient);
    s.color = lerp(s.color, gravel * (1.0 - 0.4 * smoothstep(0.55, 1.0, land.a)), shingle);
    s.roughness = lerp(s.roughness, shingleRoughness, shingle);
    // The paint layers go over all that the ground places.
    [branch] if (paint.extra > 0) {
        LayerSample over = (LayerSample)0;
        float total = 0;
        float distanceBlend = smoothstep(8.0, 38.0, distance(camera.xyz, p));
        float3 canopyColor = tintMeadow(meadowCanopyColor(meadowVariation(p.xz, footprint)), grassParams.yzw);
        for (uint k = 0; k < 4; ++k) {
            float weight = paint.weights[k];
            if (weight <= 0) continue;
            uint layer = paint.layers[k];
            LayerSample one = layerTriplanar(layer, p, dx, dy, w);
            // Where grass grows on it, it takes the green of the blades as they thin.
            if (grassOff == 0 && layerGrass(layer)) one.color = lerp(one.color, canopyColor, 0.58 * distanceBlend);
            over.color += weight * one.color;
            over.roughness += weight * one.roughness;
            over.gradient += weight * one.gradient;
            total += weight;
        }
        over.gradient /= total;
        over.gradient -= n * dot(n, over.gradient);
        s.color = lerp(s.color, over.color / total, paint.extra);
        s.roughness = lerp(s.roughness, over.roughness / total, paint.extra);
        s.normal = normalize(lerp(s.normal, normalize(n - over.gradient), paint.extra));
    }
    // Replace the mottled gaps between subpixel crowns with mean stand cover.
    float crownPixels = 6.5 * terrainParams.z / max(1, distance(camera.xyz, p));
    float canopy = land.b * canopyBlend(crownPixels) * (1 - deposit.y) * dryGround(p.y);
    s.color = lerp(s.color, CANOPY_COLOR, canopy * 0.90);
    s.normal = normalize(lerp(s.normal, float3(0,1,0), canopy * 0.65));
    return s;
}
