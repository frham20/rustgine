// Beams of sunlight in the air. The haze along each view ray is marched at a
// quarter of the scene's size, and each step asks the shadow cascades and the
// cloud shadow map whether the Sun reaches it. The result is then laid over the
// lit scene: the air in the Sun glows. The air in shadow is left as it is, so
// that the clouds and the land do not cast dark beams of their own.

#include "lighting.hlsli"
#include "aerial.hlsli"
#include "clouds.hlsli"
#include "water.hlsli"

// Lit and whole scattering, the distance in metres, then the mean sunlight.
Texture2D<float4> raysLayer : register(t0);

static const uint RAYS_DIVISOR = 4; // As `GOD_RAYS_DIVISOR` in `renderer/layout.rs`.
static const float RAYS_REACH = 14000; // metres

// The distance to what is seen at a pixel of the scene, up to the reach of the rays.
float seenDistance(uint2 pixel, float rayLength) {
    float depth = cameraDepth.Load(int3(pixel, 0));
    float view = depth > 0 ? depthProjection.y / (depth + depthProjection.x) : 1e9;
    float4 water = waterTint.w > 0.5 ? waterSurface.Load(int3(pixel, 0)) : 0;
    if (water.z > 0) view = min(view, water.z);
    return min(view * rayLength, RAYS_REACH);
}

// The share of the Sun's light that reaches a point of the air, `range` metres away.
float airSunlight(float3 world, float range) {
    float lit = 1;
    if (range < shadowRanges.w) {
        uint slice = (uint)(range > shadowRanges.x) + (uint)(range > shadowRanges.y)
                   + (uint)(range > shadowRanges.z);
        float4 light = mul(lightProjection[slice], float4(world, 1));
        float3 p = light.xyz / light.w;
        float2 uv = p.xy * float2(0.5, -0.5) + 0.5;
        if (all(uv >= 0) && all(uv <= 1) && p.z > 0 && p.z < 1)
            lit = shadowDepth.SampleCmpLevelZero(shadowSampler, float3(uv, slice), p.z - 0.000015);
        float3 place;
        if (movingPlace(world, place))
            lit = min(lit, movingShadowDepth.SampleCmpLevelZero(shadowSampler, place.xy, place.z));
    }
    // The shadows of the clouds keep a fifth of the light, which the air does not.
    if (lit > 0) lit *= saturate((cloudVisibility(world) - 0.2) * 1.25);
    return lit;
}

// The sunlight that the clouds let through on average, around the camera. The
// beams stand out against it: under an even overcast there are none.
float meanSunlight() {
    if (cloudShadowSteps == 0) return 1;
    float mean = 0;
    [unroll] for (uint i = 0; i < 16; ++i) {
        float2 uv = (float2(i % 4, i / 4) + 0.5) / 4;
        mean += saturate((cloudShadowMap.SampleLevel(cloudSampler, uv, 0) - 0.2) * 1.25) / 16;
    }
    return lerp(1, mean, smoothstep(0.025, 0.12, sun.y));
}

float4 god_rays_march_ps(float4 position : SV_Position) : SV_Target {
    float2 size = float2(terrainParams.w, terrainParams.y);
    uint2 texel = uint2(position.xy);
    uint2 pixel = min(texel * RAYS_DIVISOR + RAYS_DIVISOR / 2, uint2(size) - 1);
    float3 ray = cameraRay((pixel + 0.5) / size);
    float rayLength = length(ray);
    float3 direction = ray / rayLength;
    float reach = seenDistance(pixel, rayLength);

    // Four starting offsets in a 2 x 2 pattern, which the filter of the
    // composite averages out.
    static const float offsets[4] = { 0.125, 0.625, 0.875, 0.375 };
    float offset = offsets[(texel.x & 1) + 2 * (texel.y & 1)];
    float perMetre = 0.00004 + 0.00008 * lookSky.z;
    uint steps = min(godRaySamples, 96u);
    float lit = 0, whole = 0, clear = 1;
    [loop] for (uint i = 0; i < steps; ++i) {
        // Steps lengthen with the distance.
        float u = (i + offset) / steps;
        float t = reach * u * u;
        float3 world = flattened(camera.xyz + direction * t);
        float density = exp(-max(world.y - lakeLevel, 0) / 1200);
        float passed = exp(-perMetre * density * reach * 2 * u / steps);
        float scattered = clear * (1 - passed);
        lit += scattered * airSunlight(world, t);
        whole += scattered;
        clear *= passed;
    }
    return float4(lit, whole, reach, meanSunlight());
}

// Blended as colour * alpha + light over the lit scene.
float4 god_rays_ps(float4 position : SV_Position) : SV_Target {
    float2 size = float2(terrainParams.w, terrainParams.y);
    float3 ray = cameraRay(position.xy / size);
    float rayLength = length(ray);
    float3 direction = ray / rayLength;
    float distance = seenDistance(uint2(position.xy), rayLength);

    // A tent two texels wide each way, favouring the texels that stop near
    // where this pixel does.
    int2 last = int2((uint2(size) + RAYS_DIVISOR - 1) / RAYS_DIVISOR) - 1;
    float2 at = position.xy / RAYS_DIVISOR - 0.5;
    int2 first = int2(floor(at)) - 1;
    float2 sum = 0;
    float total = 0;
    float mean = raysLayer.Load(int3(0, 0, 0)).w;
    [unroll] for (int y = 0; y < 4; ++y) {
        [unroll] for (int x = 0; x < 4; ++x) {
            int2 texel = first + int2(x, y);
            float2 near = max(0, 1 - abs(texel - at) * 0.5);
            float4 value = raysLayer.Load(int3(clamp(texel, 0, last), 0));
            float weight = near.x * near.y
                         * (0.001 + exp(-4 * abs(log(max(value.z, 1) / max(distance, 1)))));
            sum += weight * value.xy;
            total += weight;
        }
    }
    float2 scattering = sum / max(total, 1e-6);
    float lit = scattering.x, whole = scattering.y;

    float mu = dot(direction, sun.xyz);
    float daylight = smoothstep(0.015, 0.14, sun.y);
    float toward = lerp(0.35, 1.0, smoothstep(-0.2, 0.9, mu));
    // Air that gets more of the Sun than most brightens. Air in shadow is not
    // darkened: the beams only add light, so nothing dark hangs under a cloud.
    float gain = godRayIntensity * 10 * toward * (lit - 0.9 * mean * whole);
    gain = min(max(gain, 0) * 0.15, 0.12);
    float share = 1 + gain * daylight;

    // The haze sends most of the light on, a little deflected.
    const float g = 0.65;
    float phase = (1 - g * g) / (12.5663706 * pow(1 + g * g - 2 * g * mu, 1.5));
    float3 eye = float3(camera.x, max(camera.y, 0), camera.z) * 0.001;
    float radial = radialOffsetSquared(eye);
    float radius = sqrt(EARTH_RADIUS * EARTH_RADIUS + radial);
    float height = max(0, radial / (radius + EARTH_RADIUS));
    float3 tint = sunTransmittance(radius, dot(eye, sun.xyz) + EARTH_RADIUS * sun.y,
                                   exp(-height / RAYLEIGH_HEIGHT));
    float3 light = tint * (sun.w * daylight * godRayIntensity * 0.035 * phase * lit);
    return float4(light, share);
}
