// Distances inside this model are in kilometers, with sea level at world y = 0.
static const float EARTH_RADIUS = 6360.0;
static const float ATMOSPHERE_HEIGHT = 60.0;
static const float RAYLEIGH_HEIGHT = 8.0;
static const float3 RAYLEIGH = float3(0.005802, 0.013558, 0.033100);
// The ozone layer, as the optical depth of a vertical ray through it. It takes
// green and orange out of a Sun that crosses it at a slant, which leaves the
// twilight its rose and blue instead of a yellow green.
static const float3 OZONE = float3(0.0098, 0.0282, 0.0013);
// The radiance of the Sun's disk, per unit of the light that reaches the ground.
static const float SUN_DISK_RADIANCE = 40.0;

// The aerosol, a low layer of haze that scatters mostly forward. It draws the
// aureole around the Sun and the warm, thick air along the horizon.
static const float AEROSOL_HEIGHT = 1.2;
static const float AEROSOL_SCATTER = 0.018; // Per kilometre at sea level.
// The farthest a level ray runs inside the layer before the planet curves away.
static const float AEROSOL_REACH = 110.0;

// How near the Sun the aerosol sees: the haze laid over the land keeps clear
// of the core of the aureole, or a low Sun would paint a column under itself.
static float aureoleLimit = 1.0;

struct AtmosphereSample {
    float3 radiance;
    float3 transmittance;
    bool hitsGround;
};

// Squared radius minus the squared Earth radius, without subtracting two large squares.
float radialOffsetSquared(float3 position) {
    return dot(position, position) + 2.0 * EARTH_RADIUS * position.y;
}

float3 sunTransmittance(float radius, float sunProjection, float density) {
    // Approximate the solar column by the secant law, bounded by the curved tangent column.
    float zenithCos = saturate(sunProjection / radius);
    float cosSquared = zenithCos * zenithCos;
    float tangentCorrection = (2.0 * RAYLEIGH_HEIGHT) / (3.14159265 * radius);
    float column = density * RAYLEIGH_HEIGHT * rsqrt(lerp(tangentCorrection, 1.0, cosSquared));
    // How many times the vertical ozone a slanting ray crosses, for a layer 25 km
    // up. The high Sun keeps the colour that it had without it.
    float ozonePath = rsqrt(cosSquared + 0.0079);
    return exp(-RAYLEIGH * column - OZONE * max(ozonePath - 1.0, 0.0));
}

// How low the Sun stands, for what only the twilight does.
float twilight() {
    return 1.0 - smoothstep(0.04, 0.40, sun.y);
}

float2 earthShadowInterval(float2 ray, float radialOffset, float projection,
                           float sunProjection, float viewSunCos, float3 direction) {
    float2 empty = float2(ray.x, ray.x);
    // Only the side of the planet facing away from the Sun can cast a shadow.
    float startSun = sunProjection + ray.x * viewSunCos;
    float endSun = sunProjection + ray.y * viewSunCos;
    if (min(startSun, endSun) >= 0) return empty;
    if (startSun > 0) ray.x = -sunProjection / viewSunCos;
    if (endSun > 0) ray.y = -sunProjection / viewSunCos;

    // Intersect the ray with Earth's cylindrical shadow for parallel sunlight.
    float3 crossSun = cross(direction, sun.xyz);
    float a = dot(crossSun, crossSun);
    float b = projection - sunProjection * viewSunCos;
    float c = radialOffset - sunProjection * sunProjection;
    if (a == 0) return c < 0 ? ray : empty;
    float discriminant = b * b - a * c;
    if (discriminant <= 0) return empty;

    // Use the stable quadratic form so the near root doesn't lose precision.
    float q = -b - (b >= 0 ? 1 : -1) * sqrt(discriminant);
    float2 roots = float2(q / a, c / q);
    return clamp(float2(min(roots.x, roots.y), max(roots.x, roots.y)), ray.x, ray.y);
}

// The share of the light that a lobe of forward scattering sends toward the eye.
float cornetteShanks(float mu, float g) {
    float g2 = g * g;
    return 3.0 / (8.0 * 3.14159265) * (1 - g2) * (1 + mu * mu)
        / ((2 + g2) * pow(abs(1 + g2 - 2 * g * mu), 1.5));
}

// Adds the aerosol between the eye and `end` to the light of the clean air.
void addAerosol(inout AtmosphereSample air, float3 eye, float3 direction, float end,
                float mu, float sunProjection, float share) {
    float height = max(0, eye.y);
    float reach = min(end, AEROSOL_REACH);
    // A ray above the horizon leaves the layer by its slope.
    float slope = air.hitsGround || end < AEROSOL_REACH ? direction.y : max(direction.y, 0.0);
    float fall = slope * reach / AEROSOL_HEIGHT;
    float path = reach * (abs(fall) < 1e-3 ? 1 - 0.5 * fall : (1 - exp(-fall)) / fall);
    float depth = AEROSOL_SCATTER * share * lookSky.z * exp(-height / AEROSOL_HEIGHT) * path;
    if (depth <= 0) return;
    float scattered = 1 - exp(-depth);
    float toward = min(mu, aureoleLimit);
    float phase = lerp(cornetteShanks(toward, 0.76), cornetteShanks(toward, 0.94), 0.10);
    float3 light = sunTransmittance(EARTH_RADIUS + height, sunProjection, exp(-height / RAYLEIGH_HEIGHT))
        * float3(0.42, 0.31, 0.20) * sun.w * smoothstep(-0.04, 0.08, sun.y)
        // The longer the path in the haze, the warmer what comes out of it,
        // and the band that lies along the horizon under the Sun most of all.
        * pow(float3(0.98, 0.84, 0.66), min(depth, 4.0))
        * lerp(1.0, float3(1.10, 0.62, 0.36),
               exp(-abs(direction.y) / 0.11) * smoothstep(0.2, 1.0, mu) * saturate(lookSky.z));
    // Under a low Sun the haze turns from amber to rose.
    light *= lerp(1.0, float3(1.04, 0.84, 1.02), twilight());
    // What the haze scatters from the rest of the sky, bluish in the shade.
    float3 fill = float3(0.042, 0.048, 0.092) * smoothstep(-0.12, 0.25, sun.y);
    // The finer aerosol of the higher air keeps the aureole wide high in the sky.
    float high = 0.14 * share * (1 - exp(-reach / 8.0)) * saturate(lookSky.z);
    float kept = exp(-0.6 * depth);
    air.radiance = air.radiance * kept + light * (phase * lookSky.y * (scattered + high))
        + fill * scattered;
    air.transmittance *= kept;
}

AtmosphereSample sampleAtmosphere(float3 eye, float3 direction, float limit, uint steps) {
    AtmosphereSample result;
    result.radiance = 0;
    result.transmittance = 1;
    result.hitsGround = false;

    float radialOffset = radialOffsetSquared(eye);
    float projection = dot(eye, direction) + EARTH_RADIUS * direction.y;
    float groundDiscriminant = projection * projection - radialOffset;
    float topDiscriminant = groundDiscriminant
        + ATMOSPHERE_HEIGHT * (2.0 * EARTH_RADIUS + ATMOSPHERE_HEIGHT);
    if (topDiscriminant < 0) return result;

    float topRoot = sqrt(topDiscriminant);
    float start = max(0, -projection - topRoot);
    float end = min(limit, -projection + topRoot);
    if (projection < 0 && groundDiscriminant >= 0) {
        float ground = radialOffset / (-projection + sqrt(groundDiscriminant));
        result.hitsGround = ground <= end;
        end = min(end, ground);
    }
    if (end <= start) return result;

    float mu = dot(direction, sun.xyz);
    float sunProjection = dot(eye, sun.xyz) + EARTH_RADIUS * sun.y;
    float2 shadow = earthShadowInterval(float2(start, end), radialOffset, projection,
                                        sunProjection, mu, direction);
    float previous = start;
    [unroll] for (uint i = 1; i <= steps; ++i) {
        // Smaller intervals near the viewer resolve the denser air in long sky rays.
        float fraction = float(i) / float(steps);
        float next = lerp(start, end, fraction * fraction);
        float3 position = eye + (0.5 * (previous + next)) * direction;
        float offset = radialOffsetSquared(position);
        float radius = sqrt(EARTH_RADIUS * EARTH_RADIUS + offset);
        float height = max(0, offset / (radius + EARTH_RADIUS));
        float density = exp(-height / RAYLEIGH_HEIGHT);
        float3 extinction = RAYLEIGH * density;
        float3 transmittance = exp(-extinction * (next - previous));
        float2 clippedShadow = clamp(shadow, previous, next);
        // A segment can be partly lit. Integrate each lit end with its own view attenuation.
        if (clippedShadow.y - clippedShadow.x < next - previous) {
            float3 lit = 1.0 - transmittance;
            if (clippedShadow.y > clippedShadow.x) {
                lit = (1.0 - exp(-extinction * (clippedShadow.x - previous)))
                    + exp(-extinction * (clippedShadow.y - previous))
                    * (1.0 - exp(-extinction * (next - clippedShadow.y)));
            }
            float sunAtSample = sunProjection + (0.5 * (previous + next)) * mu;
            float3 sunLight = sunTransmittance(radius, sunAtSample, density);
            result.radiance += result.transmittance * lit * sunLight;
        }
        result.transmittance *= transmittance;
        previous = next;
    }
    float phase = (3.0 / (16.0 * 3.14159265)) * (1.0 + mu * mu);
    result.radiance *= sun.w * phase;
    // Away from the Sun the blue goes deeper, mostly while the Sun is low.
    float deep = lookSky.w * smoothstep(0.9, -0.6, mu) * lerp(1.0, 0.5, saturate(sun.y));
    result.radiance *= lerp(1.0, float3(0.30, 0.45, 0.72), deep);
    // A path that ends on a surface takes less of it: the valley haze that is
    // laid over the surfaces is the same air.
    addAerosol(result, eye, direction, end, mu, sunProjection, limit < 1e7 ? 0.22 : 1.0);
    // Warm haze over the blue of the air adds up to green, which the sky at
    // dusk never shows: single scattering misses what would prevent it.
    float excess = max(result.radiance.g - 0.5 * (result.radiance.r + result.radiance.b), 0.0);
    result.radiance.g -= excess * twilight();
    return result;
}
