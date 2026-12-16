#include "lighting.hlsli"
#include "aerial.hlsli"
#include "clouds.hlsli"
#include "gbuffer.hlsli"
#include "terrain_materials.hlsli"
#include "water.hlsli"

// The lit scene as it stands before the water gives its own colour. Under the
// water it already shows the bed, dimmed by the depth.
Texture2D<float4> sceneColor : register(t0);
Texture2D<float4> normalRoughMaterial : register(t10);
// What the clouds add along each ray and how much they let through.
Texture2D<float4> cloudSky : register(t19);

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
// model of the sky pass, with the clouds taken from the picture where that
// direction is on screen. The Sun itself is left out: its glitter is added on
// its own.
float3 skyReflection(float3 eye, float3 direction, float2 size) {
    float3 atmosphereEye = float3(eye.x, max(eye.y, 0), eye.z) * 0.001;
    AtmosphereSample atmosphere = sampleAtmosphere(atmosphereEye, direction, 1e8, 8);
    float3 color = atmosphere.radiance;
    float4 clip = mul(viewProjection, float4(direction, 0));
    // The disk is kept out of what is taken from the picture.
    float clear = smoothstep(2.0 * lookSky.x, 4.0 * lookSky.x, length(direction - sun.xyz));
    if (clip.w > 0.05) {
        float2 ndc = clip.xy / clip.w;
        float2 uv = ndc * float2(0.5, -0.5) + 0.5;
        float edge = 1 - smoothstep(0.85, 1.0, max(abs(ndc.x), abs(ndc.y)));
        if (edge > 0 && normalRoughMaterial.Load(int3(clamp(uv * size, 0, size - 1), 0)).w == 0) {
            color = lerp(color, sceneAt(uv, size), edge * clear);
        }
    }
    return color;
}

struct Trace {
    bool hit;
    float2 uv;
    float fade;
    // Where the ray found nothing to touch, the surface that stands for what it
    // went on to see, if there is one: the one that it went behind least, or else
    // the one at the edge of the picture where it left. The ray may not touch it,
    // and what lies past it is unknown, but a gap in a crown or at the edge of the
    // picture is far more likely to be more of the same than the bright sky that
    // fills the rest of a miss.
    bool stand;
    float2 standUv;
    float passedBehind;
};

// Marches the ray through the depth of the picture in steps of equal length on
// screen, and refines the first place where it passes behind a surface.
Trace traceReflection(float3 start, float3 direction, float2 size, float2 pixel) {
    Trace result;
    result.hit = false;
    result.uv = 0;
    result.fade = 0;
    result.stand = false;
    result.standUv = 0;
    result.passedBehind = 0;
    float range = waterReflection.w;
    if (waterReflection.x < 1) return result;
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
            float metres = range * reach * (hitRay - clip0.w) / max(1e-4, (1 / k1 - clip0.w));
            result.hit = true;
            result.uv = hitUv;
            result.fade = 1 - smoothstep(0.6, 1.0, metres / range);
            return result;
        }
        // A surface that the ray only passed behind: go on from here.
        float behind = hitRay - hitScene;
        if (surface && (result.passedBehind == 0 || behind < result.passedBehind)) {
            result.stand = true;
            result.standUv = hitUv;
            result.passedBehind = behind;
        }
        inFront = false;
    }
    if (!result.stand && last < 1 && inFront) {
        float2 edgeUv = clamp((from + step * last) / size, 0, 1);
        if (normalRoughMaterial.Load(int3(clamp(edgeUv * size, 0, size - 1), 0)).w != 0) {
            result.stand = true;
            result.standUv = edgeUv;
        }
    }
    return result;
}

// Whether the picture at this place shows the same water as at the pixel that
// looks through it, so that the bed there can stand in for the bed under the
// pixel. A shore, a tree or a rock in front of the water fails the test, and so
// does a bed or a surface at another depth, which a small shift never reaches.
bool seesBed(float2 uv, float2 size, float surfaceDepth, float bedDepth) {
    if (any(uv < 0) || any(uv >= 1)) return false;
    int3 pixel = int3(uv * size, 0);
    float candidate = waterSurface.Load(pixel).z;
    float bed = viewDepthAt(uv, size);
    return candidate > 0 && normalRoughMaterial.Load(pixel).w != 0 && candidate < bed
        && abs(candidate - surfaceDepth) < 0.05 * surfaceDepth + 0.5
        && abs(bed - bedDepth) < 0.25 * bedDepth + 1;
}

float4 water_ps(float4 position : SV_Position) : SV_Target {
    int3 pixel = int3(position.xy, 0);
    float4 surface = waterSurface.Load(pixel);
    bool sky = normalRoughMaterial.Load(pixel).w == 0;
    float bedDepth = viewDepthAt(position.xy / float2(terrainParams.w, terrainParams.y), float2(terrainParams.w, terrainParams.y));
    if (surface.z <= 0 || (!sky && surface.z >= bedDepth)) discard;
    float2 size = float2(terrainParams.w, terrainParams.y);
    float2 uv = position.xy / size;
    float3 ray = cameraRay(uv);
    float3 view = normalize(ray);
    float3 world = camera.xyz + ray * surface.z;
    float3 n = waterNormal(surface);
    float depth = sky ? 400 : max(world.y - (camera.y + ray.y * bedDepth), 0);

    // What the water lets through is the lit scene under it, already dimmed by its depth.
    float3 through = sceneColor.Load(pixel).rgb;
    // Flat water already bends the view, and shows the bed a little shallower:
    // that is a smooth change of the whole picture. What the waves add is the
    // difference between their bent ray and the flat one, which is small. Only
    // that is applied, and no more than a few pixels, so that the sample stays
    // near the pixel and never takes in what is not the bed.
    if (!sky && depth > 0.02 && waterOptics.z > 0) {
        float3 bent = refract(view, n, 1 / WATER_INDEX);
        float3 flat = refract(view, float3(0, 1, 0), 1 / WATER_INDEX);
        float4 bedBent = mul(viewProjection, float4(world + bent * (depth / max(-bent.y, 0.05)), 1));
        float4 bedFlat = mul(viewProjection, float4(world + flat * (depth / max(-flat.y, 0.05)), 1));
        if (bedBent.w > 0.05 && bedFlat.w > 0.05) {
            float2 shift = (bedBent.xy / bedBent.w - bedFlat.xy / bedFlat.w) * float2(0.5, -0.5) * waterOptics.z;
            float reach = 8.0 / size.y;
            shift *= min(1, reach / max(length(shift), 1e-5));
            [unroll] for (uint k = 0; k < 3; ++k) {
                float2 at = uv + shift * (1 - k / 3.0);
                if (seesBed(at, size, surface.z, bedDepth)) {
                    through = sceneColor.Load(int3(at * size, 0)).rgb;
                    break;
                }
            }
        }
    }

    float facing = saturate(dot(-view, n));
    float fresnel = WATER_F0 + (1 - WATER_F0) * pow(1 - facing, 5);
    float3 mirror = reflect(view, n);
    // Ripples must not send the ray under the surface.
    mirror = normalize(float3(mirror.x, max(mirror.y, 0.02), mirror.z));

    // The sky is seen through the air between the camera and the water. What the
    // ray hits already carries the haze of the picture.
    float3 horizon = horizonRadiance(camera.xyz, view);
    float3 reflection = aerialColor(camera.xyz, world, skyReflection(camera.xyz, mirror, size), horizon);
    Trace trace = traceReflection(world + n * 0.05, mirror, size, position.xy);
    if (trace.hit) {
        // A ray that comes back toward the camera cannot see what lies behind the water.
        float away = smoothstep(-0.2, 0.25, dot(mirror, view));
        reflection = lerp(reflection, sceneAt(trace.uv, size), trace.fade * away);
    } else if (trace.stand) {
        float away = smoothstep(-0.2, 0.25, dot(mirror, view));
        reflection = lerp(reflection, sceneAt(trace.standUv, size), away);
    }
    // From above the clouds, they stand in front of the water. The bed already
    // lies behind them; what the surface mirrors must too.
    float behindClouds = 1;
    float3 cloudLight = 0;
    if (cloudViewSteps > 0 && cloudsAbove()) {
        float4 cloud = cloudSky.SampleLevel(cloudSampler, uv, 0);
        float2 deck = cloudExtent(camera.xyz * 0.001, view);
        if (deck.y > deck.x) cloud = hazedCloud(camera.xyz * 0.001, view, deck.x, cloud, horizon);
        reflection = cloud.rgb + cloud.a * reflection;
        behindClouds = cloud.a;
        cloudLight = cloud.rgb;
    }
    float weight = saturate(fresnel * waterReflection.z);
    float3 color = lerp(through, reflection, weight);
    float meters = distance(world, camera.xyz);
    // Where the ray meets the land, the Sun is hidden behind it.
    float3 glitter = sunGlitter(n, view, waterRoughness(meters)) * (trace.hit ? 1 - trace.fade : 1);
    [branch] if (any(glitter > 0.001)) {
        float sunlit = visibility(world, float3(0, 1, 0)) * cloudVisibility(world);
        color += glitter * (sunlit * behindClouds * waterReflection.z * 0.7
                            * (1 - 0.8 * aerosolHaze(camera.xyz, world)));
    }
    // The water thins to nothing where it meets the shore.
    color = lerp(sceneColor.Load(pixel).rgb, color, smoothstep(0.0, 0.15, depth));

    // Foam, white and lit as the Sun and the sky light it, where a river falls.
    float kind = surface.w;
    float foam = saturate(kind - 2);
    if (foam > 0) {
        float detail = 1 - smoothstep(90, 760, distance(world, camera.xyz));
        foam *= 0.35 + 0.65 * detail * mottling(world.xz * 0.45);
        float sunlit = sun.y > 0.025 ? visibility(world, float3(0, 1, 0)) * cloudVisibility(world) : 0;
        float3 foamColor = aerialColor(camera.xyz, world, 0.55 * daylightFill() * (0.48 + 0.52 * sunlit), horizon);
        color = lerp(color, foamColor, foam);
    }
    // Toward the horizon the water fades into the colour that the sky above it
    // fades into, so that no line parts them.
    // Only far off: a lake or a river near at hand is also seen at a low angle,
    // and its shore must not turn pale.
    float band = exp(-abs(view.y) / 0.022) * smoothstep(3000, 9000, meters) * saturate(lookSky.z);
    return float4(lerp(color, cloudLight + behindClouds * horizon, band), 1);
}
