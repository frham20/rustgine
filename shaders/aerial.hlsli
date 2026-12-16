#include "atmosphere.hlsli"

// The sky seen just above the horizon along a view direction, in the units of the sky pass.
// Distant haze converges to exactly this colour, so terrain meets the sky without a seam.
float3 horizonRadiance(float3 eye, float3 dir) {
    float3 level = normalize(float3(dir.x, max(dir.y, 0.0) + 0.06, dir.z));
    aureoleLimit = 0.93;
    float3 air = sampleAtmosphere(float3(eye.x, max(0, eye.y), eye.z) * 0.001, level, 1e8, 8).radiance;
    aureoleLimit = 1.0;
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
