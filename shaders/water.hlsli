// The surface of the water on screen, drawn over the scene by the geometry pass:
// the horizontal parts of its normal, its distance along the view and its kind
// (0 for a lake, 1 for a river above the water level, 2 to 3 for foam). A zero
// distance means that no water covers the pixel.
Texture2D<float4> waterSurface : register(t18);

static const float WATER_INDEX = 1.33;
// Absorption of light by clear water, in 1/m, for red, green and blue.
static const float3 WATER_ABSORPTION = float3(0.42, 0.065, 0.028);
static const float3 RIVER_TINT = float3(0.018, 0.075, 0.075);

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
    return bed * transmittance + tint * lighting * scatter;
}
