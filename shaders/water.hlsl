#include "lighting.hlsli"
#include "aerial.hlsli"
#include "clouds.hlsli"
#include "gbuffer.hlsli"

// The lit scene as it stands before the water adds its reflection.
Texture2D<float4> sceneColor : register(t0);
Texture2D<float4> normalRoughMaterial : register(t10);
Texture2D<float> cameraDepth : register(t11);

static const float WATER_F0 = 0.02;
static const float NEAR_VIEW_DEPTH = 0.1;
static const uint REFINEMENT_STEPS = 6;

float interleavedNoise(float2 pixel) {
    return frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715))));
}

float viewDepthAt(float2 uv, float2 size) {
    int3 pixel = int3(clamp(uv * size, 0, size - 1), 0);
    return depthProjection.y / (cameraDepth.Load(pixel) + depthProjection.x);
}

float3 sceneAt(float2 uv, float2 size) {
    float2 inset = 0.5 / size;
    return sceneColor.SampleLevel(cloudSampler, clamp(uv, inset, 1 - inset), 0).rgb;
}

float2 screenOf(float4 clip, float2 size) {
    return (clip.xy / clip.w * float2(0.5, -0.5) + 0.5) * size;
}

// What the water mirrors when its ray finds nothing on screen: the sky by the
// model of the sky pass, with the clouds and the Sun taken from the picture where
// that direction is on screen.
float3 skyReflection(float3 eye, float3 direction, float2 size) {
    float3 atmosphereEye = float3(eye.x, max(eye.y, 0), eye.z) * 0.001;
    float3 color = sampleAtmosphere(atmosphereEye, direction, 1e8, 8).radiance;
    float4 clip = mul(viewProjection, float4(direction, 0));
    if (clip.w > 0.05) {
        float2 ndc = clip.xy / clip.w;
        float2 uv = ndc * float2(0.5, -0.5) + 0.5;
        float edge = 1 - smoothstep(0.85, 1.0, max(abs(ndc.x), abs(ndc.y)));
        if (edge > 0 && normalRoughMaterial.Load(int3(clamp(uv * size, 0, size - 1), 0)).w == 0) {
            color = lerp(color, sceneAt(uv, size), edge);
        }
    }
    return color;
}

struct Trace {
    bool hit;
    float2 uv;
    float fade;
};

// Marches the ray through the depth of the picture in steps of equal length on
// screen, and refines the first place where it passes behind a surface.
Trace traceReflection(float3 start, float3 direction, float2 size, float2 pixel) {
    Trace result;
    result.hit = false;
    result.uv = 0;
    result.fade = 0;
    float range = waterReflection.w;
    float4 clip0 = mul(viewProjection, float4(start, 1));
    float4 clip1 = mul(viewProjection, float4(start + direction * range, 1));
    if (clip0.w < NEAR_VIEW_DEPTH) return result;
    float reach = 1;
    if (clip1.w < NEAR_VIEW_DEPTH) reach = (clip0.w - NEAR_VIEW_DEPTH) / (clip0.w - clip1.w);
    clip1 = lerp(clip0, clip1, reach);
    float2 from = screenOf(clip0, size);
    float2 to = screenOf(clip1, size);
    float2 step = to - from;
    // Stop at the edge of the picture.
    float2 past = (step > 0 ? size - from : -from) / (abs(step) < 1e-4 ? 1e-4 : step);
    float last = min(1, min(past.x, past.y));
    if (last <= 0 || length(step) * last < 2) return result;
    // The reciprocal of the view depth is linear on screen, and so is a ray.
    float k0 = 1 / clip0.w, k1 = 1 / clip1.w;
    uint steps = min((uint)waterReflection.x, 96u);
    float stride = last / steps;
    float t = stride * (0.25 + 0.75 * interleavedNoise(pixel));
    float before = 0;
    bool inFront = true;
    [loop] for (uint i = 0; i < steps; ++i, t += stride) {
        float2 uv = (from + step * t) / size;
        float scene = viewDepthAt(uv, size);
        float ray = 1 / lerp(k0, k1, t);
        if (ray < scene) {
            inFront = true;
            before = t;
            continue;
        }
        if (!inFront) continue;
        // The ray went behind a surface in this step: find where.
        float lo = before, hi = t;
        [unroll] for (uint j = 0; j < REFINEMENT_STEPS; ++j) {
            float mid = 0.5 * (lo + hi);
            float midScene = viewDepthAt((from + step * mid) / size, size);
            if (1 / lerp(k0, k1, mid) < midScene) lo = mid;
            else hi = mid;
        }
        float2 hitUv = (from + step * hi) / size;
        float hitScene = viewDepthAt(hitUv, size);
        float hitRay = 1 / lerp(k0, k1, hi);
        float thickness = waterReflection.y + 0.02 * hitScene;
        bool surface = normalRoughMaterial.Load(int3(clamp(hitUv * size, 0, size - 1), 0)).w != 0;
        if (surface && hitRay - hitScene < thickness) {
            float2 border = min(hitUv, 1 - hitUv);
            float metres = range * reach * (hitRay - clip0.w) / max(1e-4, (1 / k1 - clip0.w));
            result.hit = true;
            result.uv = hitUv;
            result.fade = smoothstep(0, 0.008, min(border.x, border.y))
                        * (1 - smoothstep(0.6, 1.0, metres / range));
            return result;
        }
        // A surface that the ray only passed behind: go on from here.
        inFront = false;
    }
    return result;
}

float4 water_reflection_ps(float4 position : SV_Position) : SV_Target {
    int3 pixel = int3(position.xy, 0);
    float4 surface = normalRoughMaterial.Load(pixel);
    if (surface.w != MATERIAL_LAKE && surface.w != MATERIAL_UPLAND_WATER) discard;
    float2 size = float2(terrainParams.w, terrainParams.y);
    float3 ray = cameraRay(position.xy / size);
    float3 view = normalize(ray);
    float viewDepth = depthProjection.y / (cameraDepth.Load(pixel) + depthProjection.x);
    float3 world = camera.xyz + ray * viewDepth;
    float3 n = unpackNormal(surface.xy);
    float facing = saturate(dot(-view, n));
    float fresnel = WATER_F0 + (1 - WATER_F0) * pow(1 - facing, 5);
    float3 mirror = reflect(view, n);
    // Ripples must not send the ray under the surface.
    mirror = normalize(float3(mirror.x, max(mirror.y, 0.02), mirror.z));

    // The sky is seen through the air between the camera and the water. What the
    // ray hits already carries the haze of the picture.
    float3 horizon = horizonRadiance(camera.xyz, view);
    float3 sky = aerialColor(camera.xyz, world, skyReflection(camera.xyz, mirror, size), horizon);
    Trace trace = traceReflection(world + n * 0.05, mirror, size, position.xy);
    float3 color = sky;
    if (trace.hit) {
        // A ray that comes back toward the camera cannot see what lies behind the water.
        float away = smoothstep(-0.2, 0.25, dot(mirror, view));
        color = lerp(sky, sceneAt(trace.uv, size), trace.fade * away);
    }
    float weight = saturate(fresnel * waterReflection.z);
    // What light the water scatters back out of its depth is the part that the
    // mirror does not take, and the lit scene shows it at full strength: dim it
    // a little more than the mirror takes, as a real surface does at a glance.
    float body = 1 - (1 - weight) * (1 - weight);
    return float4(color * weight, body);
}
