// The surface of the water on screen, drawn over the scene by the geometry pass:
// the horizontal parts of its normal, its distance along the view and its kind
// (0 for a lake, 1 for a river above the water level, 2 to 3 for foam, -1 to 0 for the
// foam of the sea). A zero
// distance means that no water covers the pixel.
Texture2D<float4> waterSurface : register(t18);

static const float WATER_INDEX = 1.33;
// Absorption of light by clear water, in 1/m, for red, green and blue.
static const float3 WATER_ABSORPTION = float3(0.42, 0.065, 0.028);
static const float3 RIVER_TINT = float3(0.018, 0.075, 0.075);
// What the deep open sea scatters back, as a share of the colour of shallow water.
static const float3 DEEP_SEA = float3(0.30, 0.20, 0.34);

// Whether the sea of this frame has waves: `oceanState` is empty without them.
bool wavySea() { return oceanState.z > 0; }

float3 waterNormal(float4 surface) {
    return float3(surface.x, sqrt(max(0, 1 - dot(surface.xy, surface.xy))), surface.y);
}

float riverShare(float kind) { return saturate(kind - 1); }

// What a bed that lies `depth` metres under the surface looks like through the
// water: its light dimmed by what the water absorbs, along the way down for the
// Sun and back up for the eye, plus the light that the water scatters back on
// the way, which is all that remains of a bed that is deep enough.
float3 throughWater(float3 bed, float depth, float3 view, float lighting, float kind) {
    float cosView = sqrt(1 - (1 - saturate(-view.y) * saturate(-view.y)) / (WATER_INDEX * WATER_INDEX));
    float sunHeight = clamp(sun.y, 0.05, 1);
    float cosSun = sqrt(1 - (1 - sunHeight * sunHeight) / (WATER_INDEX * WATER_INDEX));
    float visibility = waterOptics.y;
    float3 sigma = WATER_ABSORPTION * waterOptics.x + 0.3 / visibility;
    float3 transmittance = exp(-sigma * depth * (1 / cosView + 0.6 / cosSun));
    float scatter = 1 - exp(-1.2 * depth / (visibility * cosView));
    float3 tint = lerp(waterTint.rgb, RIVER_TINT, riverShare(kind));
    // The open sea turns from the colour of its shallows to a dark blue with its depth,
    // wholly before the depth where the bed stops being drawn, so that no edge shows.
    if (wavySea() && kind < 0.5) tint *= lerp(float3(1, 1, 1), DEEP_SEA, smoothstep(1, 30, depth));
    return bed * transmittance + tint * lighting * scatter;
}

// The Sun on the waves: a lobe around the mirrored direction whose width is the
// spread of their slopes, `rough`. Seen at a grazing angle it draws the long
// column of glitter that leads to the Sun. `view` points from the eye.
float3 sunGlitter(float3 n, float3 view, float rough) {
    if (sun.y <= 0) return 0;
    float3 halfway = normalize(sun.xyz - view);
    float nh = max(dot(n, halfway), 0.05);
    float nv = max(dot(n, -view), 0.04);
    float a2 = rough * rough;
    float spread = exp((nh * nh - 1) / (a2 * nh * nh)) / (3.14159265 * a2 * nh * nh * nh * nh);
    float mirrored = 0.02 + 0.98 * pow(1 - saturate(dot(-view, halfway)), 5);
    float3 light = sunTransmittance(EARTH_RADIUS, EARTH_RADIUS * sun.y, 1.0)
        * sun.w * smoothstep(0.0, 0.11, sun.y);
    return light * min(mirrored * spread / (4 * nv), 40.0);
}

// The spread of the Sun on waves whose slopes vary by `variance` along each axis
// around the normal that is lit.
float seaRoughness(float variance) { return sqrt(2 * variance + 0.0004); }

// The variance of the slope along each axis that the wind of `oceanState` gives the
// whole sea, as Cox and Munk measured it.
float openSeaVariance() { return 0.5 * (0.003 + 0.00512 * oceanState.z); }

// The farther the water, the more waves share a pixel, and the wider they
// spread the Sun.
float waterRoughness(float meters) {
    return lerp(0.035, 0.20, smoothstep(50.0, 5000.0, meters));
}
