#include "preview.hlsli"

// The sky and the ground behind a preview.

float4 preview_sky_vs(uint id : SV_VertexID) : SV_Position {
    return float4(id == 1 ? 3.0 : -1.0, id == 2 ? 3.0 : -1.0, 0.0, 1.0);
}

float4 preview_sky_ps(float4 position : SV_Position) : SV_Target {
    if (mode == MODE_SKELETON) {
        return float4(SKELETON_BACKGROUND, 1.0);
    }
    float2 ndc = float2(position.x / size.x * 2.0 - 1.0, 1.0 - position.y / size.y * 2.0);
    float3 ray = normalize(forward + right * ndc.x * tanHalfFov * aspect + up * ndc.y * tanHalfFov);
    if (ray.y > -1e-3) {
        return float4(lerp(HORIZON, ZENITH, sqrt(smoothstep(0.0, 0.7, ray.y))), 1.0);
    }
    if (!ground) {
        return float4(lerp(HORIZON, FAR_GROUND, 0.4), 1.0);
    }
    // The ground is the plane y = 0, with a soft oval for the shadow of
    // what stands on it and a darkening at its foot.
    float t = -eye.y / ray.y;
    float3 hit = eye + ray * t;
    float2 ahead = sun.xz;
    float2 toward = dot(ahead, ahead) > 1e-8 ? normalize(ahead) : float2(1.0, 0.0);
    float rise = max(sun.y, 0.25);
    float2 d = hit.xz + toward * height * 0.21 / rise;
    float along = dot(d, toward) / (1.0 + 0.5 / rise);
    float across = dot(d, float2(-toward.y, toward.x));
    float r = length(float2(along, across)) / max(footRadius * 0.9, 0.5);
    float shadow = 1.0 - 0.5 * (1.0 - smoothstep(0.5, 1.1, r));
    float foot = length(hit.xz) / max(footRadius * 0.35, 0.4);
    float contact = 1.0 - 0.35 * exp(-foot * foot);
    // The ground fades into the haze with distance.
    return float4(lerp(NEAR_GROUND * shadow * contact, HORIZON, smoothstep(25.0, 140.0, t)), 1.0);
}
