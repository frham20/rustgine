#include "lighting.hlsli"
#include "aerial.hlsli"
#include "clouds.hlsli"
#include "gbuffer.hlsli"
#include "water.hlsli"

Texture2D<float4> cloudLayer : register(t0);
float4 filteredClouds(float2 uv, float2 size) {
    // With the clouds off their layer is not drawn, and holds an old picture.
    if (cloudViewSteps == 0) return float4(0, 0, 0, 1);
    float2 inset = 0.5 / cloudRenderSize(size);
    return cloudLayer.SampleLevel(cloudSampler, clamp(uv, inset, 1 - inset), 0);
}

// The clouds in front of what lies `surface` km away. Where the land stands in
// them, or is seen from above, a texel of their layer stops at the land of one
// of the pixels that it covers: those that stop near where this pixel does count
// most.
float4 cloudsBefore(float2 uv, float2 size, float surface) {
    if (cloudViewSteps == 0) return float4(0, 0, 0, 1);
    float2 cloudSize = cloudRenderSize(size);
    float2 at = uv * cloudSize - 0.5;
    int2 first = int2(floor(at));
    float2 part = at - first;
    int2 texels[4];
    float limits[4];
    bool open = true;
    [unroll] for (uint i = 0; i < 4; ++i) {
        texels[i] = clamp(first + int2(i & 1, i >> 1), 0, int2(cloudSize) - 1);
        limits[i] = marchLimit(min(int2((texels[i] + 0.5) / cloudSize * size), int2(size) - 1), size);
        open = open && limits[i] >= 1e8;
    }
    // Over the open sky the layer holds the whole of every ray.
    if (open) return filteredClouds(uv, size);
    float4 sum = 0;
    float total = 0;
    [unroll] for (uint j = 0; j < 4; ++j) {
        float2 share = lerp(1 - part, part, float2(j & 1, j >> 1));
        float weight = (share.x * share.y + 0.001) / (0.02 + abs(log(limits[j]) - log(surface)));
        sum += weight * cloudLayer.Load(int3(texels[j], 0));
        total += weight;
    }
    return sum / total;
}

Texture2D<float4> albedoMetal : register(t9);
Texture2D<float4> normalRoughMaterial : register(t10);

static const float SUN_SHAFT_STRENGTH = 0.070;

float shaftOcclusion(float2 uv, float2 inset) {
    return saturate(normalRoughMaterial.SampleLevel(cloudSampler, clamp(uv, inset, 1 - inset), 0).w);
}

float3 sunShafts(float2 uv, float2 size, float3 direction, float3 eye, float airPath) {
    // Keep the GPU work bounded to the ranges in SunShaftQuality.
    uint segments = min(sunShaftRadialSamples, 48u);
    if (segments == 0) return 0;
    uint refinement = min(sunShaftEdgeRefinement, 8u);
    float daylight = smoothstep(0.015, 0.14, sun.y);
    float forward = smoothstep(0.70, 1.0, dot(direction, sun.xyz));
    forward *= forward;
    if (daylight * forward * airPath <= 0) return 0;

    // Project an infinite direction using the same perspective as the solar disk.
    float4 clip = mul(viewProjection, float4(sun.xyz, 0));
    if (clip.w <= 0.05) return 0;
    float2 ndc = clip.xy / clip.w;
    float screenFade = 1 - smoothstep(0.80, 1.0, max(abs(ndc.x), abs(ndc.y)));
    if (screenFade <= 0) return 0;
    float2 sunUv = ndc * float2(0.5, -0.5) + 0.5;

    const float falloff = 0.65;
    float segmentWidth = 1.0 / segments;
    float2 radialSpan = 0.88 * (sunUv - uv);
    float2 inset = 0.5 / size;
    float visible = 0;
    float start = 0;
    float startMask = shaftOcclusion(uv, inset);
    [loop] for (uint i = 1; i <= segments; ++i) {
        float end = i * segmentWidth;
        float endMask = shaftOcclusion(uv + end * radialSpan, inset);
        bool startOpen = startMask < 0.5;
        bool endOpen = endMask < 0.5;
        [branch] if (startOpen || endOpen) {
            float2 open = float2(start, end);
            [branch] if (startOpen != endOpen) {
                // Resolve the skyline within the interval so crossing a tap cannot
                // add or remove an entire interval of light at once.
                float lo = start, hi = end;
                float loMask = startMask, hiMask = endMask;
                [loop] for (uint j = 0; j < refinement; ++j) {
                    float mid = (lo + hi) * 0.5;
                    float mask = shaftOcclusion(uv + mid * radialSpan, inset);
                    if ((mask < 0.5) == startOpen) {
                        lo = mid;
                        loMask = mask;
                    } else {
                        hi = mid;
                        hiMask = mask;
                    }
                }
                float crossing = lerp(lo, hi, (0.5 - loMask) / (hiMask - loMask));
                if (startOpen) open.y = crossing;
                else open.x = crossing;
            }
            float center = (open.x + open.y) * 0.5;
            float weight = (open.y - open.x) * (1 - falloff * center);
            visible += weight * filteredClouds(uv + center * radialSpan, size).a;
        }
        start = end;
        startMask = endMask;
    }
    float transmission = saturate(visible / (1 - 0.5 * falloff));
    float radial = radialOffsetSquared(eye);
    float radius = sqrt(EARTH_RADIUS * EARTH_RADIUS + radial);
    float height = max(0, radial / (radius + EARTH_RADIUS));
    float3 tint = sunTransmittance(radius, dot(eye, sun.xyz) + EARTH_RADIUS * sun.y,
                                  exp(-height / RAYLEIGH_HEIGHT));
    return tint * (SUN_SHAFT_STRENGTH * sun.w * daylight * forward * screenFade * airPath
                   * transmission * transmission);
}

float4 deferred_ps(float4 position : SV_Position) : SV_Target {
    float2 size = float2(terrainParams.w, terrainParams.y);
    float2 uv = position.xy / size;
    float3 ray = cameraRay(uv);
    int3 pixel = int3(position.xy, 0);
    float4 surface = normalRoughMaterial.Load(pixel);
    float rayLength = length(ray);
    float3 direction = ray / rayLength;
    float3 atmosphereEye = float3(camera.x, max(camera.y, 0), camera.z) * 0.001;
    float viewDepth = 0;
    if (surface.w != 0) viewDepth = depthProjection.y / (cameraDepth.Load(pixel) + depthProjection.x);
    // Water over a surface, or over the sky where nothing lies under it, is seen
    // from its own surface, and what lies under it is dimmed by its depth.
    float4 water = waterTint.w > 0.5 ? waterSurface.Load(pixel) : 0;
    bool wet = water.z > 0 && (surface.w == 0 || water.z < viewDepth);
    float distance = rayLength * (wet ? water.z : viewDepth);
    // Only air in front of a surface can scatter light into its pixel.
    float airPath = surface.w == 0 && !wet ? 1 : smoothstep(120.0, 4200.0, distance);
    float3 shafts = sunShafts(uv, size, direction, atmosphereEye, airPath);
    // Over the open sky the aureole of the haze carries the glow by itself:
    // the shafts would lay a second one there, with a visible rim.
    if (surface.w == 0 && !wet) shafts *= lerp(1.0, 0.12, saturate(lookSky.z * lookSky.y));
    if (surface.w == 0 && !wet) {
        AtmosphereSample sky = sampleAtmosphere(atmosphereEye, direction, 1e8, 8);
        float4 cloud = cloudsBefore(uv, size, 1e9);
        // Just above the horizon the sky takes the colour that the haze of the
        // land tends to, so that the two meet without a line.
        float band = exp(-max(direction.y, 0.0) / 0.035) * saturate(lookSky.z);
        [branch] if (band > 0.01) {
            sky.radiance = lerp(sky.radiance, horizonRadiance(camera.xyz, direction), band);
        }
        float2 deck = cloudExtent(atmosphereEye, direction);
        if (deck.y > deck.x) cloud = hazedCloud(atmosphereEye, direction, deck.x, cloud, sky.radiance);
        // The procedural scene covers only a small part of the planet.
        if (sky.hitsGround) {
            float3 ground = sky.radiance + sky.transmittance * float3(0.16, 0.20, 0.09) * daylightFill();
            // Beyond the last water that is drawn, a sea goes on to the horizon,
            // which the haze of the water that is drawn tends to.
            if (waterTint.w > 1.5) {
                ground = horizonRadiance(camera.xyz, direction);
                float height = camera.y - lakeLevel;
                if (direction.y < -1e-4 && height > 0) {
                    float3 world = camera.xyz + direction * (height / -direction.y);
                    ground += sunGlitter(float3(0, 1, 0), direction, 0.20) * sunOnWater(world)
                        * 0.7 * (1 - 0.8 * aerosolHaze(camera.xyz, world))
                        * (1 - exp(-abs(direction.y) / 0.022));
                }
            }
            return float4(cloud.rgb + cloud.a * ground + shafts, 1);
        }

        // Filter the edge of the Sun's disk over roughly one pixel. The real
        // disk spans 0.53 degrees, and the setting may show it larger.
        float sunRadius = 2.0 * sin(lookSky.x * 0.5);
        float edge = 0.5 / (terrainParams.z * rayLength);
        float separation = length(direction - sun.xyz);
        float disk = 1.0 - smoothstep(sunRadius - edge, sunRadius + edge, separation);
        // The centre is brighter than the rim.
        float limb = 0.75 + 0.25 * sqrt(saturate(1 - separation * separation / (sunRadius * sunRadius)));
        float3 sunlight = sky.transmittance * (SUN_DISK_RADIANCE * sun.w * disk * limb);
        // The disk goes behind the clouds faster than the sky around it.
        return float4(cloud.rgb + cloud.a * sky.radiance + sunBeam(cloud.a) * sunlight + shafts, 1);
    }

    float3 view = ray * viewDepth;
    float3 world = camera.xyz + view;
    float4 albedo = albedoMetal.Load(pixel);
    bool matteGround = surface.w == MATERIAL_MATTE_GROUND;
    float3 n = unpackNormal(surface.xy);
    float3 color;
    if (wet) {
        float3 surfaceWorld = camera.xyz + ray * water.z;
        float3 bed = 0;
        float depth = 400;
        if (surface.w != 0) {
            bed = shadeSurface(world, n, albedo.rgb, albedo.a, surface.z, matteGround);
            depth = max(surfaceWorld.y - world.y, 0);
        }
        float sunlit = sun.y > 0.025 ? visibility(surfaceWorld, float3(0, 1, 0)) * cloudVisibility(surfaceWorld) : 0;
        color = throughWater(bed, depth, direction, daylightFill() * (0.48 + 0.52 * sunlit), water.w);
        world = surfaceWorld;
    } else {
        color = shadeSurface(world, n, albedo.rgb, albedo.a, surface.z, matteGround);
    }
    float3 horizon = horizonRadiance(camera.xyz, direction);
    color = aerialColor(camera.xyz, world, color, horizon);
    float3 eye = camera.xyz * 0.001;
    float lowest = cloudFloor();
    if (cloudViewSteps > 0 && (cloudsAbove()
            || radialOffsetSquared(world * 0.001) >= lowest * (2 * EARTH_RADIUS + lowest))) {
        float2 span = cloudExtent(eye, direction);
        float limit = distance * 0.001;
        if (min(span.y, limit) > span.x) {
            float4 cloud = cloudsBefore(uv, size, limit);
            // Clouds that stand partly in front of the land are not hazed: the
            // haze of their nearest part would be too much for them.
            if (limit >= span.y) cloud = hazedCloud(eye, direction, span.x, cloud, horizon);
            color = cloud.rgb + cloud.a * color;
        }
    }
    return float4(color + shafts, 1);
}
