#include "preview.hlsli"

// The sky and the ground behind a preview.

float4 preview_sky_vs(uint id : SV_VertexID) : SV_Position {
    return float4(id == 1 ? 3.0 : -1.0, id == 2 ? 3.0 : -1.0, 0.0, 1.0);
}

// A checkerboard with sides of 1, averaged over a pixel that covers `width`, so that the
// far squares melt into one gray instead of shimmering. From 0 to 1.
float checkerboard(float2 place, float2 width) {
    width = max(width, 1e-4);
    float2 wave = abs(frac((place - 0.5 * width) * 0.5) - 0.5) - abs(frac((place + 0.5 * width) * 0.5) - 0.5);
    float2 mean = 2.0 * wave / width;
    // Squares near the size of a pixel would leave a false pattern.
    float seen = 1.0 - smoothstep(0.4, 1.0, max(width.x, width.y));
    return 0.5 - 0.5 * mean.x * mean.y * seen;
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
    // A pixel covers more ground along the ray than across it.
    float pixel = t * 2.0 * tanHalfFov / size.y;
    float2 width = pixel * (1.0 + abs(ray.xz) / -ray.y);
    float3 squares = lerp(DARK_SQUARE, LIGHT_SQUARE, checkerboard(hit.xz / fit, width / fit));
    // The ground fades into the haze with distance.
    return float4(lerp(squares * shadow * contact, HORIZON, smoothstep(25.0, 140.0, t)), 1.0);
}
