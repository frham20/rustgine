// What the previews of the editor share: the camera, the light, and the colours of the
// sky and the ground. The colours written are the ones of the display (sRGB), as the
// interface draws them.

// The same block as `Constants` in `renderer/preview.rs`.
cbuffer Preview : register(b0) {
    float3 eye;
    float tanHalfFov;
    float3 forward;
    float aspect;
    float3 right;
    uint mode;
    float3 up;
    uint ground;
    float3 sun;
    float footRadius; // Of what stands on the ground.
    float2 size;
    float height;
    float unused;
    float3 origin; // The point of a model that goes to the middle of the ground.
    float fit; // What the sizes of a model are multiplied by.
};
static const uint MODE_WIREFRAME = 1;
static const uint MODE_SKELETON = 2;
static const float NEAR_PLANE = 0.05;
static const float3 HORIZON = float3(0.74, 0.82, 0.89);
static const float3 ZENITH = float3(0.27, 0.45, 0.72);
static const float3 FAR_GROUND = float3(0.36, 0.42, 0.26);
// The squares of the ground, one metre wide.
static const float3 DARK_SQUARE = float3(0.40, 0.40, 0.41);
static const float3 LIGHT_SQUARE = float3(0.54, 0.54, 0.55);
static const float3 SKELETON_BACKGROUND = float3(0.09, 0.09, 0.10);
static const float3 SUNLIGHT = float3(2.6, 2.4, 2.05);
// The edges of the triangles, over what they belong to, dimmed.
static const float3 WIREFRAME = float3(1.2, 1.2, 1.2);
static const float WIREFRAME_DIM = 0.45;

// The light of the sky and the ground on a surface that faces `normal`.
float3 skylight(float3 normal) {
    return lerp(float3(0.06, 0.08, 0.05), float3(0.22, 0.30, 0.46), normal.y * 0.5 + 0.5);
}

// Reversed depth with no far plane: the depth is the near plane over the
// distance along the view.
float4 project(float3 position) {
    float3 v = position - eye;
    return float4(dot(v, right) / (tanHalfFov * aspect), dot(v, up) / tanHalfFov,
                  NEAR_PLANE, dot(v, forward));
}

// Filmic curve that keeps the sunlit needles from clipping, then the encoding
// of the display, for which gamma 2 stands.
float3 display(float3 color) {
    float3 mapped = (color * (2.51 * color + 0.03)) / (color * (2.43 * color + 0.59) + 0.14);
    return sqrt(saturate(mapped));
}
