#pragma once

// A layer of the ground has a slot, and `GROUND_VECTORS` vectors of the frame say what
// it is, as many as `GROUND_VECTORS` of `src/scene.rs`.
static const uint GROUND_LAYERS = 16;
static const uint GROUND_VECTORS = 12;

cbuffer Frame : register(b0) {
    column_major float4x4 viewProjection;
    column_major float4x4 lightProjection[5]; // The four cascades, then the layer of what moves.
    float4 camera;
    float4 sun;       // Surface-to-light direction and incident irradiance.
    float4 grassParams; // Wind time in seconds, then unused.
    float4 outputParams; // Exposure multiplier, HDR flag, paper white and peak in nits.
    float4 terrainParams; // Grid spacing, viewport height, pixel scale and viewport width.
    uint2 terrainGrid; // Grid cells per side and coarsest level of the quadtree.
    float2 terrainLod; // Reach of the finest level, then the least distance to any of the ground, in metres.
    uint4 fpsHud; // Glyph pixel scale (zero hides the HUD), then eight packed glyph indices.
    float2 depthProjection; // Perspective matrix Z coefficients for reconstructing view depth.
    float curvature; // How much a point drops per square metre of its distance to the camera.
    float lakeLevel; // Lake elevation in metres.
    float4 terrainFrustum[6]; // World-space inward planes of the view.
    float4 shadowRanges; // Outer radius of each shadow cascade, in metres.
    // Of the layer of what moves: the width of a texel in metres, zero without it, then the depth bias.
    float4 movingShadow;
    uint cloudRenderDivisor;
    uint cloudViewSteps;
    uint cloudLightSteps;
    uint cloudShadowSteps;
    uint godRaySamples; // Zero when the beams are turned off.
    float godRayIntensity;
    uint grassOff; // One when the blades of grass are turned off.
    float4 mapExtent; // UV per metre of the inner and outer landform maps, then the band that blends them.
    float4 waterReflection; // Ray steps, thickness in metres, intensity and farthest distance in metres.
    float4 waterOptics; // Absorption scale, visibility depth in metres and refraction scale.
    float4 waterTint; // Colour of deep water, then 1 if any water is drawn, 2 if open water reaches the horizon.
    float4 lookSky; // Angular radius of the Sun in radians, aureole, haze and sky depth.
    float4 lookLens; // Bloom, starburst, vignette and grain.
    float4 lookClouds; // Unused, then the softness of the Sun's rays.
    float4 cloudParams[9]; // The layers of clouds and their sky: see `src/clouds.rs`.
    uint lightCount; // Lights of the entities in `lights`, at most MAX_LIGHTS.
    // Three float4 per light: place and range; colour times intensity and the cosine
    // of the inner cone; direction and the cosine of the outer cone (-2: a point).
    float4 lights[96];
    // The layers of the ground of the map, as `GroundConstants` of `src/scene.rs`: the
    // vectors of each slot, then the slots of the stack from the bottom up.
    float4 groundLayers[GROUND_VECTORS * GROUND_LAYERS];
    uint4 groundOrder[4];
    uint groundCount;     // Layers in the stack.
    uint groundGrass;     // Bit of each slot whose layer grass grows on.
    uint groundPaintSide; // Texels per side of the paint, zero without any.
    // Four bits for each slot: the biome of its layer, 15 without any.
    uint groundBiomesLow;
    uint groundBiomesHigh;
    uint groundHighlight; // The slot of the layer that the editor lights up, 16 for none.
    // Of each of the eight biomes, as `GrassBiome` in scene.rs: the linear scale of the
    // colour of its grass and how dense it is next to the densest, then how tall.
    float4 grassBiomes[16];
    // For each biome, the blades of grass, then the plants among them, five rows each, as
    // `GrassSpecies` in scene.rs: the shape, share, cover and patch size; the height, width and the cells of the
    // atlas across and down; the colour and the roughness; the colour of the heart of a
    // flower and the strength of the relief; the flags of the material and its cutout.
    float4 grassSpecies[200];
    // The scale of the derivatives that the textures are sampled with, then the bias of
    // their mip level: sharper when the scene is upscaled. Then the pixels of the picture
    // for one of the scene, along a side, and one unused.
    float4 textureDetail;
    // The camera of the last frame, for its clouds to be found again, then where its
    // eye was and which texel of four of the clouds this frame marches, below zero to
    // march them all.
    column_major float4x4 previousViewProjection;
    float4 cloudReuse;
    // How many fragments the pool of the transparent surfaces holds, then three unused.
    uint4 transparencyRoom;
    // From the world to the map of the shadows of the particles, then the half width of
    // what it covers in metres (zero without the map) and its depth in metres.
    column_major float4x4 particleShadowProjection;
    float4 particleShadow;
    // The side of each cascade of the waves of the sea in metres, then one if the sea has
    // waves: see `ocean.hlsli`.
    float4 oceanPatch;
    // The first slice of the displacement of this frame, the variance of the slope of the
    // shortest waves, the speed of the wind and the significant height of the waves.
    float4 oceanState;
};
cbuffer ShadowPass : register(b3) { uint shadowSlice; }

// The land and the water are flat in the world, where they are lit, shaded and
// edited. The camera sees them as they lie on a round Earth: lowered with the
// distance. `bent` is a place as it is seen, `flattened` gives it back.
float earthDrop(float3 world) {
    float2 away = world.xz - camera.xz;
    return dot(away, away) * curvature;
}
float3 bent(float3 world) { return float3(world.x, world.y - earthDrop(world), world.z); }
float3 flattened(float3 world) { return float3(world.x, world.y + earthDrop(world), world.z); }
float4 projectView(float3 world) { return mul(viewProjection, float4(bent(world), 1)); }

// The angle below level at which a sea meets the sky.
float horizonDip() { return sqrt(4 * curvature * max(camera.y - lakeLevel, 0)); }

// The direction in which the model of the air is asked for what is seen along
// `direction`. Its planet has the horizon of the real Earth: when the land is
// drawn rounder than that, the rays below level are lifted to match.
float3 skyDirection(float3 direction) {
    float dip = horizonDip();
    float real = sqrt(max(camera.y, 0) / 3180000.0); // sqrt(2 h / radius)
    if (direction.y >= 0 || dip <= real) return direction;
    return normalize(float3(direction.x, direction.y * real / dip, direction.z));
}
Texture2DArray<float> shadowDepth : register(t1);
SamplerComparisonState shadowSampler : register(s0);
Texture2D<float> cloudShadowMap : register(t15);
Texture2D<float> movingShadowDepth : register(t20);
SamplerState cloudSampler : register(s2);

float sampleShadow(float3 world, uint slice, float bias) {
    float4 light = mul(lightProjection[slice], float4(world, 1));
    float3 p = light.xyz / light.w;
    float2 uv = p.xy * float2(0.5, -0.5) + 0.5;
    if (any(uv < 0) || any(uv > 1) || p.z <= 0 || p.z >= 1) return 1;
    float sum = 0;
    [unroll] for (int y = -1; y <= 1; ++y) {
        [unroll] for (int x = -1; x <= 1; ++x) {
            sum += shadowDepth.SampleCmpLevelZero(shadowSampler, float3(uv, slice), p.z - bias, int2(x, y));
        }
    }
    return sum / 9;
}

// Where `world` is in the map of what Play moves, which the cascades do not hold, and
// the depth to compare there; false outside of it. A receiver past the far side of the
// box, along the light, is as shaded as one that is on it.
bool movingPlace(float3 world, out float3 place) {
    float4 light = mul(lightProjection[4], float4(world, 1));
    place = float3(light.xy * float2(0.5, -0.5) + 0.5, min(light.z, 1) - movingShadow.y);
    return movingShadow.x > 0 && all(place.xy >= 0) && all(place.xy <= 1) && light.z > 0;
}

float movingVisibility(float3 world) {
    float3 place;
    if (!movingPlace(world, place)) return 1;
    float sum = 0;
    [unroll] for (int y = -1; y <= 1; ++y) {
        [unroll] for (int x = -1; x <= 1; ++x) {
            sum += movingShadowDepth.SampleCmpLevelZero(shadowSampler, place.xy, place.z, int2(x, y));
        }
    }
    return sum / 9;
}

// What the particles that cast shadows let through of the Sun: how much in the first
// channel, and in the last how near to the Sun the nearest of them is.
Texture2D<float4> particleShadowMap : register(t17);

// How much of the Sun the particles let through to `world`. The particles do not ask
// for it: they would shade themselves.
float particleVisibility(float3 world) {
    if (particleShadow.x <= 0) return 1;
    float4 light = mul(particleShadowProjection, float4(world, 1));
    float2 uv = light.xy * float2(0.5, -0.5) + 0.5;
    if (any(uv < 0) || any(uv > 1)) return 1;
    float4 cast = particleShadowMap.SampleLevel(cloudSampler, uv, 0);
    // What stands nearer to the Sun than every particle is not in their shade, which
    // comes in over half a metre below them.
    float under = saturate((min(light.z, 1) - cast.a) * particleShadow.y * 2);
    float edge = max(abs(2 * uv.x - 1), abs(2 * uv.y - 1));
    return lerp(1, cast.r, under * (1 - smoothstep(0.85, 1, edge)));
}

float visibility(float3 world, float3 n) {
    float range = distance(world, camera.xyz);
    if (range >= shadowRanges.w) return 1;
    uint slice = (uint)(range > shadowRanges.x) + (uint)(range > shadowRanges.y) + (uint)(range > shadowRanges.z);
    uint width, height, layers;
    shadowDepth.GetDimensions(width, height, layers);
    float texel = 2.04 * shadowRanges[slice] / width;
    // A world-space receiver offset follows the footprint of each cascade.
    float shadow = sampleShadow(world + n * (0.65 * texel), slice, 0.000015);
    float blend = smoothstep(0.86 * shadowRanges[slice], shadowRanges[slice], range);
    if (blend > 0) {
        float next = 1;
        if (slice < 3) {
            float nextTexel = 2.04 * shadowRanges[slice + 1] / width;
            next = sampleShadow(world + n * (0.65 * nextTexel), slice + 1, 0.000015);
        }
        shadow = lerp(shadow, next, blend);
    }
    return min(shadow, movingVisibility(world + n * (0.65 * movingShadow.x)));
}

static const float CLOUD_SHADOW_TEXEL = 96; // metres on the reference lake plane
float2 cloudShadowOrigin() {
    return floor(camera.xz / CLOUD_SHADOW_TEXEL) * CLOUD_SHADOW_TEXEL;
}

float cloudVisibility(float3 world) {
    if (cloudShadowSteps == 0 || sun.y <= 0.025) return 1;
    uint w, h;
    cloudShadowMap.GetDimensions(w, h);
    float2 reference = world.xz - (world.y - lakeLevel) * sun.xz / max(sun.y, 0.025);
    float2 uv = 0.5 + (reference - cloudShadowOrigin()) / (CLOUD_SHADOW_TEXEL * float2(w,h));
    float edge = max(abs(2 * uv.x - 1), abs(2 * uv.y - 1));
    if (edge >= 1) return 1;
    float transmission = cloudShadowMap.SampleLevel(cloudSampler, uv, 0);
    // Above the deck only the cloud column above the receiver can block sunlight.
    float below = 1 - smoothstep(cloudParams[7].z, cloudParams[7].w, world.y);
    float weight = below * (1 - smoothstep(0.91, 1, edge)) * smoothstep(0.025, 0.12, sun.y);
    return lerp(1, transmission, weight);
}

// How much of the Sun's own light, its disk and its glitter, comes through
// clouds that let `transmission` of a ray pass. The disk is hundreds of times
// as bright as a cloud, so that it goes much faster than what lies behind
// does: a thin veil leaves it whole, a thick cloud hides it. The march of the
// sky stops at 0.012, which is as thick as a cloud gets.
float sunBeam(float transmission) {
    float open = saturate((transmission - 0.012) / 0.988);
    return open * open * open;
}

// The beam at a place of the cloud shadows, which keep a fifth of the light
// under any cloud.
float shadowBeam(float2 uv) {
    return sunBeam(saturate((cloudShadowMap.SampleLevel(cloudSampler, uv, 0) - 0.2) / 0.8));
}

// The same toward the Sun from a point on the water. Beyond the reach of the
// cloud shadows, the sky is taken to be as covered as it is on average within.
float sunOnWater(float3 world) {
    if (cloudShadowSteps == 0 || sun.y <= 0) return 1;
    uint w, h;
    cloudShadowMap.GetDimensions(w, h);
    float2 reference = world.xz - (world.y - lakeLevel) * sun.xz / max(sun.y, 0.025);
    float2 uv = 0.5 + (reference - cloudShadowOrigin()) / (CLOUD_SHADOW_TEXEL * float2(w,h));
    float beyond = smoothstep(0.91, 1, max(abs(2 * uv.x - 1), abs(2 * uv.y - 1)));
    float beam = 1;
    if (beyond < 1) beam = shadowBeam(uv);
    [branch] if (beyond > 0) {
        float mean = 0;
        [unroll] for (uint i = 0; i < 16; ++i) mean += shadowBeam((float2(i % 4, i / 4) + 0.5) / 4) / 16;
        beam = lerp(beam, mean, beyond);
    }
    float below = 1 - smoothstep(cloudParams[7].z, cloudParams[7].w, world.y);
    // Unlike the shadows on the land, the glitter keeps no light under a low Sun.
    return lerp(1, beam, below);
}

float3 fresnel(float cosTheta, float3 f0) {
    return f0 + (1 - f0) * pow(1 - saturate(cosTheta), 5);
}

float daylightFill() {
    return lerp(0.025, 1.0, smoothstep(-0.18, 0.15, sun.y));
}

// What a surface returns of a unit of light from `l` toward `v`, times the cosine
// at the surface: the diffuse and the specular terms of the GGX model. `specular` scales
// the second, and what it takes from the first.
float3 surfaceResponse(float3 l, float3 v, float3 n, float3 base, float metal, float rough, float specular,
                       bool matteGround) {
    const float pi = 3.14159265;
    float3 h = normalize(v + l);
    float nl = saturate(dot(n, l)), nv = max(saturate(dot(n, v)), 0.001);
    float nh = saturate(dot(n, h)), vh = saturate(dot(v, h));
    float a = rough * rough, a2 = a * a;
    float d = nh * nh * (a2 - 1) + 1;
    float distribution = a2 / (pi * d * d);
    float gv = nl * sqrt(nv * nv * (1 - a2) + a2);
    float gl = nv * sqrt(nl * nl * (1 - a2) + a2);
    float smith = 0.5 / max(gv + gl, 0.00001);
    float3 f0 = lerp(matteGround ? 0.025 : 0.04, base, metal);
    float3 f = fresnel(vh, f0);
    float3 diffuse = (1 - f * specular) * (1 - metal) * base / pi;
    float3 highlight = distribution * smith * f * (matteGround ? 0.45 : 1.0) * specular;
    return (diffuse + highlight) * nl;
}

// The light of the entities' point and spot lights on a surface. A light reaches
// as far as its range and falls off with the square of the distance; a spot fades
// between the whole of its cone and four fifths of it. Nothing casts a shadow
// from them. `blades` is the share of the surface that is thin blades of grass: a
// lamp near the ground shines along it, where the cosine of one normal would light
// a few blades and leave their neighbours black. Light goes through a blade, and
// there are blades of every heading, so the cosine is wrapped round the normal.
float3 entityLights(float3 world, float3 n, float3 v, float3 base, float metal, float rough, float specular,
                    bool matteGround, float blades) {
    float3 sum = 0;
    [loop] for (uint i = 0; i < lightCount; ++i) {
        float4 place = lights[3 * i];
        float3 toLight = place.xyz - world;
        float d2 = dot(toLight, toLight);
        float range2 = place.w * place.w;
        if (d2 >= range2) continue;
        float4 color = lights[3 * i + 1];
        float4 cone = lights[3 * i + 2];
        float3 l = toLight * rsqrt(max(d2, 1e-8));
        float spot = 1;
        if (cone.w > -1) spot = smoothstep(cone.w, color.w, dot(-l, cone.xyz));
        float facing = dot(n, l);
        if (spot <= 0 || (facing <= 0 && blades <= 0)) continue;
        float reach = saturate(1 - d2 * d2 / (range2 * range2));
        float irradiance = reach * reach * spot / (d2 + 1);
        float3 response = surfaceResponse(l, v, n, base, metal, rough, specular, matteGround);
        float3 wrapped = base * ((0.5 + 0.5 * facing) / 3.14159265);
        sum += lerp(response, wrapped, blades) * color.rgb * irradiance;
    }
    return sum * 0.65;
}

// `lift` is how far toward the Sun the shadow of `world` is looked up (`billboardLift`), and
// `sunlit` what the Sun on it is scaled by for the shade of the model that it is part of, which
// its shadow map does not tell (1 for all but billboards, see `billboardSunFactor`).
float3 shadeSurface(float3 world, float3 n, float3 base, float metal, float rough, float specular,
                    bool matteGround, float blades, float lift, float sunlit) {
    float3 v = normalize(camera.xyz - world);
    float3 l = sun.xyz;
    float irradiance = sun.w * 0.65 * smoothstep(0.0, 0.11, l.y);
    float3 color = 0;
    if (irradiance > 0.0 && dot(n, l) > 0.0) {
        color = surfaceResponse(l, v, n, base, metal, rough, specular, matteGround) * irradiance
              * float3(1.0, 0.926, 0.82) * visibility(world + l * lift, n) * cloudVisibility(world)
              * particleVisibility(world) * sunlit;
    }
    [branch] if (lightCount > 0) {
        color += entityLights(world, n, v, base, metal, rough, specular, matteGround, blades);
    }

    // The light of the sky and of the ground around, which every surface shares.
    const float3 skyLight = float3(0.26, 0.30, 0.34), groundLight = float3(0.10, 0.09, 0.07);
    float fill = daylightFill();
    color += fill * (1 - metal) * base * lerp(groundLight, skyLight, 0.5 + 0.5 * n.y);
    // Soil and foliage reflect none of it, which would whiten them at grazing angles.
    if (matteGround) return color;

    // The others mirror it, the rougher the more blurred and the less at grazing
    // angles. The normals of foliage can face away from the camera: they count as if
    // they faced it.
    float3 f0 = lerp(0.04, base, metal);
    float grazing = pow(saturate(1 - abs(dot(n, v))), 5);
    float3 mirrored = f0 + (max((float3)(1 - rough), f0) - f0) * grazing;
    float3 reflected = reflect(-v, n);
    float up = smoothstep(-0.22 - rough, 0.35 + rough, reflected.y);
    color += fill * mirrored * lerp(groundLight, skyLight, up);
    return color;
}


