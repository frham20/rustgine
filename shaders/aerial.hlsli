#include "atmosphere.hlsli"

// The air just above the horizon along a view direction is marched once a frame into a
// table (`horizon_table_ps`), which the pixels then read: across it, the angle from the Sun
// around the horizon, both sides of which are alike; down it, the height of the direction
// that is marched, with more of the table near the horizon.
static const uint2 HORIZON_TABLE = uint2(128, 64); // As `HORIZON_SIZE` in `layout.rs`.
static const float HORIZON_LOWEST = 0.0599; // The height marched for a level or falling view.
Texture2D<float4> horizonTable : register(t21);

float2 sunAzimuth() {
    float length2 = dot(sun.xz, sun.xz);
    return length2 > 1e-8 ? sun.xz * rsqrt(length2) : float2(1, 0);
}

float3 horizonFromTable(float3 dir) {
    float3 level = normalize(float3(dir.x, max(dir.y, 0.0) + 0.06, dir.z));
    float flat = length(level.xz);
    float toward = flat > 1e-4 ? dot(level.xz / flat, sunAzimuth()) : 1;
    float2 at = float2(acos(clamp(toward, -1, 1)) / 3.14159265,
                       sqrt(saturate((level.y - HORIZON_LOWEST) / (1 - HORIZON_LOWEST))))
        * (HORIZON_TABLE - 1);
    int2 first = min(int2(at), int2(HORIZON_TABLE) - 2);
    float2 share = at - first;
    return lerp(lerp(horizonTable.Load(int3(first, 0)).rgb,
                     horizonTable.Load(int3(first + int2(1, 0), 0)).rgb, share.x),
                lerp(horizonTable.Load(int3(first + int2(0, 1), 0)).rgb,
                     horizonTable.Load(int3(first + int2(1, 1), 0)).rgb, share.x), share.y);
}

// The air that the table holds at the pixel `position` of it.
float3 horizonAir(float3 eye, float2 position) {
    float2 at = (position - 0.5) / (HORIZON_TABLE - 1);
    float height = lerp(HORIZON_LOWEST, 1.0, at.y * at.y);
    float2 sunward = sunAzimuth();
    float2 toward = sunward * cos(at.x * 3.14159265)
        + float2(-sunward.y, sunward.x) * sin(at.x * 3.14159265);
    float2 flat = toward * sqrt(saturate(1 - height * height));
    aureoleLimit = 0.93;
    float3 air = sampleAtmosphere(float3(eye.x, max(0, eye.y), eye.z) * 0.001,
                                  float3(flat.x, height, flat.y), 1e8, 8).radiance;
    aureoleLimit = 1.0;
    return air;
}

// The sky seen just above the horizon along a view direction from the camera, in the units
// of the sky pass. Distant haze converges to exactly this colour, so terrain meets the sky
// without a seam.
float3 horizonRadiance(float3 dir) {
    float3 air = horizonFromTable(dir);
    // Away from the Sun the haze turns from green-grey to blue-violet.
    float shade = smoothstep(0.9, 0.1, dot(dir, sun.xyz)) * saturate(lookSky.z);
    return air * lerp(1.0, float3(0.98, 0.90, 1.08), shade);
}

// Share of the colour at the far end of the segment that is valley aerosol.
float aerosolHaze(float3 eye, float3 world) {
    float3 delta = world - eye;
    float meters = length(delta);
    // Integrate an exponential layer of valley aerosol along the segment.
    // The horizontal limit avoids cancellation when both endpoints are level.
    float2 h = max(0, float2(eye.y, world.y) - lakeLevel) / 950;
    float dh = abs(h.y - h.x);
    float density = exp(-min(h.x, h.y)) * (dh < 0.001 ? 1 - dh * 0.5 : (1 - exp(-dh)) / dh);
    return 1 - exp(-meters * (0.000026 + 0.00017 * density) * (0.4 + 0.6 * lookSky.z));
}

float3 aerialColor(float3 eye, float3 world, float3 color, float3 horizon) {
    float3 delta = world - eye;
    float meters = length(delta);
    float3 dir = delta / max(meters, 0.001);
    aureoleLimit = 0.93;
    AtmosphereSample air = sampleAtmosphere(float3(eye.x, max(0,eye.y), eye.z) * 0.001, dir, meters * 0.001, 3);
    aureoleLimit = 1.0;
    return lerp(air.radiance + air.transmittance * color, horizon, aerosolHaze(eye, world));
}

// Premultiplied cloud layer seen through the haze between the eye and the cloud deck:
// far clouds lose contrast and fade to the colour behind them, as the terrain does.
float4 hazedCloud(float3 eye, float3 dir, float entryKm, float4 cloud, float3 behind) {
    float3 world = eye * 1000 + dir * entryKm * 1000;
    float haze = aerosolHaze(eye * 1000, world);
    cloud.rgb = lerp(cloud.rgb, behind * (1 - cloud.a), haze);
    return cloud;
}
