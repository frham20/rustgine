// The preview of the tree editor: a sky and a ground drawn from the camera's
// rays, the tree as two draws (bark and needle cards), its triangle edges, and
// its skeleton. It draws into a 4x multisampled target of display colours.

cbuffer Preview : register(b0) {
    float4x4 viewProjection;
    float4 eyeTone;     // xyz: the eye, w: the tint of the needles, 0 to 1
    float4 sunGround;   // xyz: toward the Sun, w: 1 with a ground
    float4 forwardTan;  // xyz: where the camera looks, w: tangent of half the field of view
    float4 rightAspect; // xyz: to the right, w: width over height
    float4 up;          // xyz: up
    float4 sceneInfo;   // x: crown radius, y: height of the tree, z: width in pixels, w: height in pixels
    float4 modes;       // x: 0 lit, 1 wireframe, 2 skeleton
};

cbuffer Draw : register(b1) {
    uint material; // 0 bark, 1 needles, 2 trunk line, 3 branch line
};

Texture2D<float4> spray : register(t0);
SamplerState spraySampler : register(s0);

static const float3 HORIZON = float3(0.74, 0.82, 0.89);
static const float3 ZENITH = float3(0.27, 0.45, 0.72);
static const float3 SKELETON_BACKGROUND = float3(0.09, 0.09, 0.10);
static const float PI = 3.14159265;

struct Vertex {
    float3 position : POSITION;
    float3 normal : NORMAL;
    float2 uv : TEXCOORD;
    float occlusion : OCCLUSION;
};

struct Surface {
    float4 position : SV_Position;
    float3 normal : NORMAL;
    float2 uv : TEXCOORD;
    float occlusion : OCCLUSION;
};

Surface tree_vs(Vertex v) {
    Surface s;
    s.position = mul(viewProjection, float4(v.position, 1));
    s.normal = v.normal;
    s.uv = v.uv;
    s.occlusion = v.occlusion;
    return s;
}

float4 tree_line_vs(float3 position : POSITION) : SV_Position {
    return mul(viewProjection, float4(position, 1));
}

float4 tree_line_ps() : SV_Target {
    return material == 2 ? float4(0.82, 0.63, 0.43, 1) : float4(0.47, 0.78, 0.55, 1);
}

float4 tree_wire_ps() : SV_Target {
    return float4(0.95, 0.95, 0.95, 1);
}

// Filmic curve that keeps the sunlit needles from clipping.
float3 tonemap(float3 x) {
    return (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
}

struct SurfaceOut {
    float4 color : SV_Target;
    uint coverage : SV_Coverage;
};

SurfaceOut tree_ps(Surface input) {
    float3 albedo;
    float alpha = 1;
    if (material == 1) {
        float4 texel = spray.Sample(spraySampler, input.uv);
        alpha = texel.a;
        // Gamma 2 stands for sRGB.
        float3 tint = lerp(float3(0.7, 1.0, 1.15), float3(1.5, 1.3, 0.6), eyeTone.w);
        albedo = texel.rgb * texel.rgb * tint * 0.3;
    } else {
        float grain = 0.8 + 0.2 * sin(input.uv.x * 2.0 * PI * 6.0 + input.uv.y * 2.0);
        albedo = float3(0.11, 0.07, 0.045) * grain;
    }
    float3 normal = normalize(input.normal);
    float3 sun = sunGround.xyz;
    float facing = dot(normal, sun);
    // Foliage is lit round the edge of its shade, since light goes through needles.
    float direct = material == 1 ? saturate((facing + 0.45) / 1.45) : saturate(facing);
    float upward = normal.y * 0.5 + 0.5;
    float3 skyLight = lerp(float3(0.06, 0.08, 0.05), float3(0.22, 0.30, 0.46), upward);
    float occlusion = input.occlusion;
    float shade = occlusion * occlusion * occlusion;
    float3 color = albedo * (float3(2.6, 2.4, 2.05) * direct * shade + skyLight * occlusion);
    if (modes.x == 1) color *= 0.45;
    SurfaceOut o;
    o.color = float4(sqrt(saturate(tonemap(color))), 1);
    // The needles' alpha is a share of the samples of the pixel, spread by pixel
    // so that the cards do not all keep the same samples. The alpha channel of
    // the target stays 1, since the interface blends with it.
    uint covered = (uint)(saturate(alpha) * 4.0 + 0.5);
    if (covered == 0) discard;
    uint mask = (1u << covered) - 1u;
    uint turn = ((uint)input.position.x + 2u * (uint)input.position.y) & 3u;
    o.coverage = ((mask << turn) | (mask >> (4u - turn))) & 15u;
    return o;
}

float smoothStep01(float low, float high, float x) {
    float t = saturate((x - low) / (high - low));
    return t * t * (3.0 - 2.0 * t);
}

// The sky and the ground behind the tree, in display colours.
float4 tree_background_ps(float4 pixel : SV_Position) : SV_Target {
    if (modes.x == 2) return float4(SKELETON_BACKGROUND, 1);
    float ndcX = pixel.x / sceneInfo.z * 2.0 - 1.0;
    float ndcY = 1.0 - pixel.y / sceneInfo.w * 2.0;
    float3 ray = normalize(forwardTan.xyz
        + rightAspect.xyz * ndcX * forwardTan.w * rightAspect.w
        + up.xyz * ndcY * forwardTan.w);
    float3 sky = lerp(HORIZON, ZENITH, sqrt(smoothStep01(0.0, 0.7, ray.y)));
    if (ray.y > -0.001) return float4(sky, 1);
    if (sunGround.w < 0.5) return float4(lerp(HORIZON, float3(0.36, 0.42, 0.26), 0.4), 1);
    float t = -eyeTone.y / ray.y;
    float3 hit = eyeTone.xyz + ray * t;
    float crownRadius = sceneInfo.x;
    float height = sceneInfo.y;
    float3 sun = sunGround.xyz;
    float2 toward = normalize(sun.xz + float2(1e-6, 0));
    float sunY = max(sun.y, 0.25);
    float2 shadowShift = -toward * height * 0.42 / sunY;
    float2 d = hit.xz - shadowShift * 0.5;
    float along = dot(d, toward) / (1.0 + 0.5 / sunY);
    float across = dot(d, float2(-toward.y, toward.x));
    float r = sqrt(along * along + across * across) / max(crownRadius * 0.9, 0.5);
    float shadow = 1.0 - 0.5 * smoothStep01(1.1, 0.5, r);
    float trunk = length(hit.xz) / max(crownRadius * 0.35, 0.4);
    float contact = 1.0 - 0.35 * exp(-trunk * trunk);
    float3 ground = float3(0.37, 0.43, 0.27) * shadow * contact;
    // The ground fades into the haze with distance.
    return float4(lerp(ground, HORIZON, smoothStep01(25.0, 140.0, t)), 1);
}
