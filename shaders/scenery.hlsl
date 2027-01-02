#include "lighting.hlsli"
#include "gbuffer.hlsli"
#include "terrain_materials.hlsli"
#include "aerial.hlsli"
#include "geology.hlsli"
#include "ocean.hlsli"

struct Vertex { float3 p : POSITION; float3 n : NORMAL; };
struct Surface {
    float4 position : SV_Position;
    float3 world : WORLD;
    float3 normal : NORMAL;
    float3 base : COLOR;
};

cbuffer SceneryDraw : register(b1) { uint drawFlags; } // 0 for the camera, 1 for the shadows.

Surface projectSurface(float3 world, float3 normal, float3 base) {
    Surface o;
    o.world = world;
    o.normal = normal;
    o.base = base;
    o.position = drawFlags == 1 ? mul(lightProjection[shadowSlice], float4(world, 1)) : projectView(world);
    return o;
}

Surface land_vs(Vertex v) {
    return projectSurface(v.p, v.n, 0);
}

// The layers of the map go on beyond it.
GeologySurface mountainSurface(Surface input) {
    return groundSurfaceAt(input.world, normalize(input.normal), false);
}

GBuffer land_ps(Surface input) {
    GeologySurface s = mountainSurface(input);
    return materialSample(s.color, s.normal, 0, s.roughness,
                          classWithSpecular(MATERIAL_MATTE_GROUND, s.specular));
}

// The normal stores the depth of the bed, then 0 for the water plane, 1 for a
// lake above it or 2 to 3 for a river and its foam. The surface is drawn over
// the scene without hiding it, so that the lighting can see the bed under it:
// this writes the normal of the ripples, the distance along the view and the kind.
Surface lake_vs(Vertex v) { return projectSurface(v.p, float3(0,1,0), v.n); }

// The sea with its waves: the normal of the water surface from their slopes.
float4 ocean_flat_ps(Surface input) : SV_Target {
    float3 n = seaNormal(seaSlope(input.world.xz).slope);
    return float4(n.x, n.z, input.position.w, input.base.y);
}

float4 lake_ps(Surface input) : SV_Target {
    float2 p = input.world.xz;
    float time = grassParams.x * 0.65;
    float dist = distance(input.world, camera.xyz);
    float detail = 1 - smoothstep(90, 760, dist);
    float4 phase = float4(dot(p,float2(0.064,0.093)), dot(p,float2(-0.055,0.081)),
                          dot(p,float2(0.83,0.22)), dot(p,float2(0.49,-0.63)));
    // Fade each wave out as its projected period shrinks from about 50 to 12 pixels:
    // sampled sparsely, a regular wave shows as bands across the distance.
    float4 resolved = 1 - smoothstep(0.12, 0.5, fwidth(phase));
    float2 ripple = resolved.xy * float2(0.014 * sin(phase.x + time), 0.011 * cos(phase.y - time));
    ripple += detail * resolved.zw * float2(0.019 * cos(phase.z + time*2), 0.012 * sin(phase.w - time*2));
    float3 n = normalize(float3(ripple.x, 1, ripple.y));
    return float4(n.x, n.z, input.position.w, input.base.y);
}
