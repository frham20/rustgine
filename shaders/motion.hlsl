// What the upscaling needs besides the scene: the motion of what is on screen since
// the last frame, from each pixel of the scene to where it was, in coordinates of the
// picture from 0 to 1 and without the jitter of either frame. And the depth of the
// scene at the size of the picture, for what is drawn over it.
#include "lighting.hlsli"

cbuffer Motion : register(b1) {
    // For the camera, from the clip space of this frame to that of the last one. For what
    // moves, the view projection of the last frame.
    column_major float4x4 previous;
    float2 jitterNdc;   // What the jitter adds to the device coordinates of this frame.
    float2 pictureSize; // In pixels.
};
Texture2D<float> cameraDepth : register(t30);
Texture2D<float4> waterSurface : register(t31);
// Where the waves of the sea were at the last frame, from where they are, on its pixels.
Texture2D<float4> seaMotion : register(t32);

static const float2 TO_PICTURE = float2(0.5, -0.5);

// The motion that the camera alone gives to what stands still.
float2 motion_camera_ps(float4 position : SV_Position) : SV_Target {
    int3 pixel = int3(position.xy, 0);
    float depth = cameraDepth.Load(pixel);
    // Water is seen at its surface, not at what lies under it.
    float3 wave = 0;
    float along = 0;
    if (waterTint.w > 0.5) {
        along = waterSurface.Load(pixel).z;
        if (along > 0) {
            depth = max(depth, depthProjection.y / along - depthProjection.x);
            float4 sea = seaMotion.Load(pixel);
            if (sea.w > 0) wave = sea.xyz;
        }
    }
    float2 ndc = position.xy / float2(terrainParams.w, terrainParams.y) * float2(2, -2) + float2(-1, 1);
    // A depth of zero is the sky: a direction, which only the turn of the camera moves.
    float4 clip = float4(ndc, depth, 1);
    // The waves moved what the pixel shows, besides what the camera did.
    if (any(wave != 0)) clip = clip * along + mul(viewProjection, float4(wave, 0));
    float4 before = mul(previous, clip);
    if (before.w <= 0) return 0;
    return (before.xy / before.w - (ndc - jitterNdc)) * TO_PICTURE;
}

// The models that moved: they are drawn again, with their places of both frames.
struct Placement { float4 x, y, z; };
// Of one copy: its matrix, then one for each bone; then the same as they were.
StructuredBuffer<Placement> places : register(t2);
cbuffer Mover : register(b2) {
    uint firstPlace;
    uint placeCount; // Of one frame.
};

struct Moved {
    float4 position : SV_Position;
    float3 now : NOW;
    float3 before : BEFORE;
};

float3 at(Placement place, float3 p) {
    float4 point1 = float4(p, 1);
    return float3(dot(place.x, point1), dot(place.y, point1), dot(place.z, point1));
}

Moved moved(float3 now, float3 before) {
    Moved o;
    o.position = projectView(now);
    o.now = now;
    o.before = before;
    return o;
}

Moved motion_model_vs(float3 p : POSITION) {
    return moved(at(places[firstPlace], p), at(places[firstPlace + placeCount], p));
}

Moved motion_posed_vs(float3 p : POSITION, uint4 bones : BONES, float4 weights : WEIGHTS) {
    float3 now = 0, before = 0;
    for (uint i = 0; i < 4; i++) {
        now += weights[i] * at(places[firstPlace + bones[i]], p);
        before += weights[i] * at(places[firstPlace + placeCount + bones[i]], p);
    }
    return moved(now, before);
}

float2 motion_model_ps(Moved input) : SV_Target {
    float4 now = projectView(input.now);
    float4 before = mul(previous, float4(bent(input.before), 1));
    if (now.w <= 0 || before.w <= 0) return 0;
    return (before.xy / before.w - (now.xy / now.w - jitterNdc)) * TO_PICTURE;
}

// The depth of the scene, at the size of the picture and without the jitter.
float picture_depth_ps(float4 position : SV_Position) : SV_Depth {
    uint2 size;
    cameraDepth.GetDimensions(size.x, size.y);
    float2 uv = position.xy / pictureSize + jitterNdc * TO_PICTURE;
    return cameraDepth.Load(int3(clamp(uv * size, 0, size - 1.0), 0));
}
