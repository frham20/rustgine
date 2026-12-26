// Distances are in km. Density and extinction follow Bittner's shell raymarch.
// Two layers of clouds, each with a shape, between two altitudes above sea
// level. `src/clouds.rs` fills `cloudParams`.
Texture3D<float4> cloudNoise : register(t12);
Texture2D<float> cameraDepth : register(t11);
SamplerState cloudVolumeSampler : register(s1);
cbuffer CloudShadowPass : register(b1) { uint cloudShadowSize; }

static const int SHAPE_HEAPS = 0;
static const int SHAPE_TOWERS = 1;
static const int SHAPE_SHEET = 2;
static const int SHAPE_PUFFS = 3;
static const int SHAPE_STREAKS = 4;
static const uint CLOUD_LAYERS = 2;

struct CloudLayer {
    float base, top, cover, density;
    float invSize, detail, range;
    int shape; // Negative for a layer that is off.
    float2 windUv; // Drift in widths of the noise.
    float2 drift;
};

CloudLayer cloudLayerAt(uint index) {
    float4 a = cloudParams[3 * index], b = cloudParams[3 * index + 1], c = cloudParams[3 * index + 2];
    CloudLayer layer;
    layer.base = a.x;
    layer.top = a.y;
    layer.cover = a.z;
    layer.density = a.w;
    layer.invSize = b.x;
    layer.detail = b.y;
    layer.range = b.z;
    layer.shape = int(b.w);
    layer.windUv = c.xy;
    layer.drift = c.zw;
    return layer;
}

float2 cloudRenderSize(float2 viewportSize) {
    return ceil(viewportSize / cloudRenderDivisor);
}

float3 cameraRay(float2 uv) {
    float2 screen = (2 * uv - 1) * float2(1, -1);
    float3 right = viewProjection[0].xyz, up = viewProjection[1].xyz;
    return viewProjection[3].xyz + screen.x * right / dot(right, right)
                                 + screen.y * up / dot(up, up);
}

// Where a ray runs inside the shell of a layer, up to `limit`.
float2 cloudInterval(CloudLayer layer, float3 eye, float3 dir, float limit) {
    if (layer.shape < 0) return 0;
    float radial = radialOffsetSquared(eye);
    float projection = dot(eye, dir) + EARTH_RADIUS * dir.y;
    float bottom = layer.base * (2 * EARTH_RADIUS + layer.base) - radial;
    float top = layer.top * (2 * EARTH_RADIUS + layer.top) - radial;
    float det = projection * projection + top;
    if (det <= 0) return 0;
    float root = sqrt(det);
    float2 span = float2(max(0, -projection - root), min(min(limit, layer.range), -projection + root));
    det = projection * projection + bottom;
    if (det > 0) {
        // Select the nearest portion of the shell ahead of the viewer.
        root = sqrt(det);
        if (bottom > 0) span.x = max(span.x, -projection + root);
        else if (-projection - root >= 0) span.y = min(span.y, -projection - root);
    }
    // Below the deck, a downward ray may hit the planet before the far shell.
    if (projection < 0 && projection * projection >= radial) {
        span.y = min(span.y, radial / max(0.001, -projection + sqrt(max(0, projection * projection - radial))));
    }
    return span;
}

// From the nearest entry of the layers to their farthest exit.
float2 cloudExtent(float3 eye, float3 dir) {
    float2 extent = float2(1e9, 0);
    for (uint i = 0; i < CLOUD_LAYERS; ++i) {
        float2 span = cloudInterval(cloudLayerAt(i), eye, dir, 1e9);
        if (span.y > span.x) extent = float2(min(extent.x, span.x), max(extent.y, span.y));
    }
    return extent.y > 0 ? extent : 0;
}

// Altitude of the lowest base, for what lies in front of the clouds.
float cloudFloor() {
    float base = 1e9;
    for (uint i = 0; i < CLOUD_LAYERS; ++i) {
        CloudLayer layer = cloudLayerAt(i);
        if (layer.shape >= 0) base = min(base, layer.base);
    }
    return base;
}

// Whether the camera is above the lowest base, where clouds lie in front of the
// land.
bool cloudsAbove() {
    float lowest = cloudFloor();
    return radialOffsetSquared(camera.xyz * 0.001) >= lowest * (2 * EARTH_RADIUS + lowest);
}

// How far, in km, the surface of a pixel lies, or far past everything for the sky.
float surfaceKm(int2 pixel, float2 size) {
    float depth = cameraDepth.Load(int3(pixel, 0));
    if (depth <= 0) return 1e9;
    return length(cameraRay((pixel + 0.5) / size)) * depthProjection.y / (depth + depthProjection.x) * 0.001;
}

// How far the march goes in the texel of the sky's clouds that stands for a
// pixel: to the land where that stands in the clouds, or is seen from above
// them, else all the way.
float marchLimit(int2 pixel, float2 size) {
    float surface = surfaceKm(pixel, size);
    if (surface >= 1e8 || cloudsAbove()) return surface;
    float3 world = camera.xyz * 0.001 + normalize(cameraRay((pixel + 0.5) / size)) * surface;
    float lowest = cloudFloor();
    return radialOffsetSquared(world) >= lowest * (2 * EARTH_RADIUS + lowest) ? surface : 1e9;
}

// March samples cover a long segment along the ray and a much narrower
// cross-section at the pixel. Keep those axes separate for anisotropic sampling.
void cloudGradients(float3 dir, float stepKm, float beamKm, float invSize, out float3 dx, out float3 dy) {
    float3 tangent = normalize(cross(dir, abs(dir.y) < 0.9 ? float3(0,1,0) : float3(1,0,0)));
    dx = stepKm > beamKm ? dir * (stepKm * invSize) : cross(dir,tangent) * (beamKm * invSize);
    dy = tangent * (beamKm * invSize);
}

float4 cloudSample(float3 uv, float3 dx, float3 dy) {
    return cloudNoise.SampleGrad(cloudVolumeSampler, uv, dx, dy);
}

// A tower stands in some of the cells of a grid as wide as the size of the layer.
float4 towerRandom(int2 cell) {
    uint4 h = uint4(cell.x, cell.y, cell.x + 57, cell.y + 113);
    h = h * 1664525u + uint(cloudParams[8].x) * 2654435761u + 1013904223u;
    h.x += h.y * h.w; h.y += h.z * h.x; h.z += h.x * h.y; h.w += h.y * h.z;
    h ^= h >> 16;
    h.x += h.y * h.w; h.y += h.z * h.x; h.z += h.x * h.y; h.w += h.y * h.z;
    return float4(h >> 8) / 16777216.0;
}

struct Tower {
    float fill; // Above zero inside the smooth shape, up to one on its axis.
    float anvil;
    float height; // Share of the height of this tower.
    float2 along; // Position from the axis, along and across the wind.
    float gap; // Distance that can be skipped: no tower comes nearer.
};

Tower towerAt(CloudLayer layer, float3 p, float h) {
    float spacing = 1 / layer.invSize;
    float2 wind = cloudParams[6].xy;
    float2 position = p.xz - layer.drift;
    int2 first = int2(floor(position * layer.invSize - 0.5));
    Tower tower;
    tower.fill = -1;
    tower.anvil = 0;
    tower.height = h;
    tower.along = 0;
    tower.gap = 0.3 * spacing;
    for (int i = 0; i < 4; ++i) {
        int2 cell = first + int2(i & 1, i >> 1);
        float4 random = towerRandom(cell);
        if (random.x >= layer.cover * 0.75) continue;
        float2 center = (cell + 0.2 + 0.6 * random.yz) * spacing;
        float radius = spacing * (0.10 + 0.05 * random.w);
        float2 rel = position - center;
        tower.gap = min(tower.gap, length(rel) - 4.6 * radius);
        // Not every tower reaches the tropopause, where the anvils spread.
        float height = h / (0.78 + 0.22 * frac(random.w * 7.31));
        // Younger turrets crowd the flanks of the tower, lower than it.
        float turret = -1;
        for (int k = 0; k < 3; ++k) {
            float angle = 6.2831853 * frac(random.y * 5.0 + k * 0.381);
            float reach = 0.38 + 0.34 * frac(random.z * 7.0 + k * 0.57); // Its top.
            float level = h / reach;
            if (level >= 1) continue;
            float2 aside = rel - float2(cos(angle), sin(angle)) * radius * (1.15 + 0.25 * k);
            float round = radius * (0.95 - 0.12 * k) * sqrt(saturate(1 - level * level * level));
            turret = max(turret, 1 - length(aside) / max(round, 0.01));
        }
        if (turret > tower.fill) {
            tower.fill = turret;
            tower.anvil = 0;
            tower.height = h;
            tower.along = 0;
        }
        if (height >= 1) continue;
        float anvil = smoothstep(0.55, 0.9, height);
        // The wind aloft draws the anvil out ahead of the tower.
        rel -= wind * (1.1 * radius * anvil * anvil);
        float2 frame = float2(dot(rel, wind), dot(rel, float2(-wind.y, wind.x)));
        // A broad foot, turrets above it, then a trumpet into the anvil.
        float width = radius * (2.05 - 0.4 * smoothstep(0.05, 0.45, height)
                                + 0.22 * sin(height * 11.0 + random.w * 40.0) * (1 - anvil)
                                + 0.95 * anvil * anvil * anvil);
        float fill = 1 - length(frame * float2(lerp(1.0, 0.72, anvil), 1)) / width;
        if (fill > tower.fill) {
            tower.fill = fill;
            tower.anvil = anvil;
            tower.height = height;
            tower.along = frame;
        }
    }
    return tower;
}

float towerDensity(CloudLayer layer, float3 p, float h, bool detailed, float3 dx, float3 dy) {
    Tower tower = towerAt(layer, p, h);
    if (tower.fill < -0.6 || tower.height >= 1) return 0;
    // The gradients are in widths of the layer: the noise of a tower is finer.
    float finer = 1 / (layer.invSize * 5.0);
    float3 uv = float3(p.x - layer.drift.x, p.y, p.z - layer.drift.y) / 5.0;
    dx *= finer;
    dy *= finer;
    float4 shape = cloudSample(uv * 0.5, dx * 0.5, dy * 0.5);
    float billow = cloudSample(uv * 1.4, dx * 1.4, dy * 1.4).g;
    float lumps = (shape.r - 0.5) * 2.2 + (billow - 0.5) * 1.2;
    float field = tower.fill * 1.5 + lumps * (1 - 0.45 * tower.anvil);
    // Fibres of ice along the anvil.
    if (tower.anvil > 0) {
        float3 stretched = float3(tower.along.x / 18.0, tower.along.y / 3.0, 0.4);
        float3 step = float3(length(dx) * 0.3, length(dy) * 1.6, 0);
        field += (cloudSample(stretched, step, step.yxz).r - 0.5) * 0.9 * tower.anvil;
    }
    if (detailed && field > -0.2)
        field -= layer.detail * 0.45 * (1 - cloudSample(uv * 4, dx * 4, dy * 4).g) * (1 - 0.5 * tower.anvil);
    float window = smoothstep(0, 0.035, tower.height) * (1 - smoothstep(0.93, 1, tower.height));
    return saturate(field * 3.0) * window * lerp(1.0, 0.4, tower.anvil);
}

float cloudDensity(CloudLayer layer, float3 p, bool detailed, float3 dx, float3 dy) {
    float altitude = radialOffsetSquared(p) / (2 * EARTH_RADIUS);
    if (altitude <= layer.base || altitude >= layer.top) return 0;
    float h = (altitude - layer.base) / (layer.top - layer.base);
    if (layer.shape == SHAPE_TOWERS) return towerDensity(layer, p, h, detailed, dx, dy) * layer.density;
    float3 uv = p * layer.invSize;
    uv.xz -= layer.windUv;
    float4 shape = cloudSample(uv, dx, dy);
    if (layer.shape == SHAPE_SHEET) {
        float weather = cloudSample(float3(uv.xz * 0.35, 0.61), float3(dx.xz * 0.35, 0), float3(dy.xz * 0.35, 0)).b;
        float field = (layer.cover - 0.55) * 0.8 + (shape.r - 0.5) * 0.6 + (weather - 0.5) * 0.4;
        // Rolls that lie across the wind.
        float roll = dot(p.xz - layer.drift, cloudParams[6].xy) * layer.invSize;
        field += sin(roll * 34.0 + shape.a * 6.0) * 0.06 * layer.detail;
        if (detailed && field > 0)
            field -= layer.detail * 0.22 * (1 - cloudSample(uv * 4, dx * 4, dy * 4).g);
        // The sheet is deeper and heavier in places, which shows from below.
        float heavy = saturate((weather - 0.5) * 1.6 + (shape.a - 0.5) * 0.9 + 0.5);
        float profile = smoothstep(0, 0.2, h) * (1 - smoothstep(0.35 + 0.35 * heavy, 0.65 + 0.35 * heavy, h));
        return saturate(field * 3.0) * profile * (0.35 + 1.3 * heavy) * layer.density;
    }
    if (layer.shape == SHAPE_PUFFS) {
        float profile = smoothstep(0, 0.3, h) * (1 - smoothstep(0.5, 1, h));
        float cells = cloudSample(uv * 2.3 + 0.5, dx * 2.3, dy * 2.3).g;
        float patches = cloudSample(float3(uv.xz * 0.13, 0.29), float3(dx.xz * 0.13, 0), float3(dy.xz * 0.13, 0)).b;
        float field = (cells - 0.6) * 1.3 + (shape.r - 0.5) * 0.6 + (patches - 0.5) * 1.2
                    + (layer.cover - 0.65) * 0.8 + 0.06;
        if (detailed && field > 0)
            field -= layer.detail * 0.12 * (1 - cloudSample(uv * 6, dx * 6, dy * 6).g);
        return saturate(field * 3.5) * profile * layer.density;
    }
    float profile = smoothstep(0, 0.13, h) * (1 - smoothstep(0.45, 1, h));
    float weather = cloudSample(float3(uv.xz * 0.5, 0.37),
                                float3(dx.xz * 0.5, 0), float3(dy.xz * 0.5, 0)).b;
    float field = shape.r + 0.48 * (weather - 0.5) - 0.39 - 0.42 * (1 - profile)
                - 0.25 * (1 - layer.cover);
    if (detailed && field > 0) {
        float4 erosion = cloudSample(uv * 3, dx * 3, dy * 3);
        field -= layer.detail * (0.16 * (1 - erosion.g) + 0.05 * (1 - shape.a));
    }
    return saturate(field * 4.0) * profile * layer.density;
}

// The share of the light that turns by an angle of cosine `cosine` in a droplet.
float cloudPhase(float cosine, float g) {
    return (1 - g*g) / (12.56637 * pow(abs(1 + g*g - 2*g*cosine), 1.5));
}

// What lights a layer along one view ray.
struct CloudLight {
    float3 sunlight, ambient;
    float phase, rim, daylight;
};

CloudLight cloudLighting(CloudLayer layer, float3 dir) {
    CloudLight light;
    float cosine = dot(dir, sun.xyz);
    // Two lobes: the body of the cloud scatters widely, and the thin edges
    // send the Sun on ahead, which lines them with light against it.
    light.phase = lerp(cloudPhase(cosine, cloudParams[7].y), cloudPhase(cosine, -0.2), 0.2);
    light.rim = min(cloudPhase(cosine, 0.86), 1.2) * cloudParams[6].z;
    light.daylight = smoothstep(-0.025, 0.09, sun.y);
    light.sunlight = sunTransmittance(EARTH_RADIUS + layer.base,
        EARTH_RADIUS * sun.y, exp(-layer.base / RAYLEIGH_HEIGHT)) * sun.w * light.daylight;
    light.ambient = float3(0.070, 0.105, 0.175) * daylightFill() * cloudParams[6].w;
    return light;
}

// Premultiplied in-scattered radiance and remaining transmittance of one layer
// whose shape has a volume, and the mean distance of what is seen of it.
float4 marchVolume(CloudLayer layer, float3 eye, float3 dir, float2 span, float pixelAngle, out float depth) {
    float4 cloud = float4(0, 0, 0, 1);
    float sum = 0;
    bool towers = layer.shape == SHAPE_TOWERS;
    float stepKm = max(2.6, span.y - span.x) / cloudViewSteps;
    CloudLight lighting = cloudLighting(layer, dir);
    // Some shapes are darker underneath than the march toward the Sun finds.
    float darkening = saturate(cloudParams[7].x
        + (towers ? 0.5 : layer.shape == SHAPE_SHEET ? 0.3 : 0));
    // Thin layers need fewer samples toward the Sun.
    bool thin = layer.shape == SHAPE_SHEET || layer.shape == SHAPE_PUFFS;
    uint lightSteps = thin ? (cloudLightSteps + 1) / 2 : cloudLightSteps;
    // Redistribute samples over the same 1.8 km of cloud toward the sun.
    float lightGrowth = exp2(4.0 / max(1u, lightSteps));
    float firstLightStep = 0.12 * (lightGrowth - 1);
    float t = span.x;
    // Deep layers need short steps near the viewer, which lengthen with the
    // distance. Towers skip the air between them.
    bool deep = towers || layer.top - layer.base > 2.0;
    uint steps = deep ? cloudViewSteps * 4 : cloudViewSteps;
    float fine = 40.0 / cloudViewSteps;
    [loop] for (uint i = 0; i < steps && t < span.y && cloud.a > 0.012; ++i) {
        float ds = min(stepKm, span.y - t);
        if (deep) ds = min((0.16 + 0.011 * t) * fine, span.y - t);
        if (towers) {
            float gap = towerAt(layer, eye + dir * t, 0.5).gap;
            if (gap > 0.05) {
                t += max(gap, 0.25);
                continue;
            }
        }
        float3 p = eye + dir * (t + 0.5 * ds);
        float beam = (t + 0.5 * ds) * pixelAngle;
        float3 dx, dy;
        cloudGradients(dir, ds, beam, layer.invSize, dx, dy);
        float density = cloudDensity(layer, p, true, dx, dy);
        if (density > 0.001) {
            float opticalDepth = 0;
            if (lighting.daylight > 0) {
                float lightStep = firstLightStep;
                float offset = 0;
                [loop] for (uint j = 0; j < lightSteps; ++j) {
                    cloudGradients(sun.xyz, lightStep, beam, layer.invSize, dx, dy);
                    opticalDepth += lightStep * cloudDensity(layer, p + sun.xyz * (offset + 0.5 * lightStep), false, dx, dy);
                    offset += lightStep;
                    lightStep *= lightGrowth;
                }
            }
            float attenuation = exp(-3.6 * opticalDepth);
            // The bellies turn away from the sky too, and go darker and bluer.
            float height = saturate((radialOffsetSquared(p) / (2 * EARTH_RADIUS) - layer.base)
                                    / (layer.top - layer.base));
            float3 light = lighting.ambient * (0.65 + 0.7 * height)
                + lighting.sunlight * ((0.060 + lighting.phase) * (0.10 + 0.90 * attenuation)
                                       + lighting.rim * exp(-9.0 * opticalDepth));
            light *= 1 - darkening * (1 - smoothstep(0, 0.6, height));
            float opacity = 1 - exp(-3.6 * density * ds);
            // Distant clouds dissolve into the existing atmospheric horizon.
            opacity *= 1 - smoothstep(0.375 * layer.range, layer.range, t);
            sum += cloud.a * opacity * t;
            cloud.rgb += cloud.a * opacity * light;
            cloud.a *= 1 - opacity;
        }
        t += ds;
    }
    depth = sum / max(1 - cloud.a, 0.0001);
    return cloud;
}

// A slice through the noise, stretched over `length` km along the first axis of
// `frame` and `width` km along the second.
float4 cloudSlice(float2 frame, float length, float width, float slice, float beam) {
    float2 scale = float2(1 / length, 1 / width);
    return cloudSample(float3(frame * scale, slice), float3(beam * scale.x, 0, 0), float3(0, beam * scale.y, 0));
}

// Share of the sky that the filaments of a thin layer hide, seen from above or
// below, at a point of its shell. `beam` is the width of a pixel there.
float streakCover(CloudLayer layer, float3 p, float beam) {
    float2 wind = cloudParams[6].xy;
    float2 position = p.xz - layer.drift;
    float2 frame = float2(dot(position, wind), dot(position, float2(-wind.y, wind.x)));
    float width = 1 / layer.invSize;
    // Bend the fibres into hooks, as winds that differ with height do.
    frame.y += (cloudSlice(frame, width * 3.0, width * 2.2, 0.13, beam).r - 0.5) * width * 0.45;
    frame.y += (cloudSlice(frame, width * 0.9, width * 0.7, 0.47, beam).r - 0.5) * width * 0.05;
    float patches = cloudSlice(frame, width * 3.6, width * 2.4, 0.29, beam).b;
    float bands = cloudSlice(frame, width * 5.0, width * 0.7, 0.61, beam).r;
    float fibres = cloudSlice(frame, width * 1.8, width * 0.2, 0.83, beam).g;
    float threads = cloudSlice(frame, width * 0.9, width * 0.065, 0.07, beam).r;
    // Where there is ice, then how it is combed out. They are multiplied, not
    // added, so that the fibres thin out without drawing outlines.
    float field = (patches - 0.5) * 2.2 + (bands - 0.5) * 1.1 + (layer.cover - 0.7) * 1.2;
    float gusts = cloudSlice(frame, width * 0.7, width * 0.4, 0.71, beam).r;
    float combed = 1 - 0.5 * min(layer.detail, 1.0)
                 + ((fibres - 0.5) * 1.3 + (threads - 0.5) * 0.9 + (gusts - 0.5) * 1.2) * layer.detail;
    return smoothstep(-0.15, 0.85, field) * saturate(combed);
}

// A thin layer is taken at one point, in the middle of where the ray crosses it.
float4 shadeStreaks(CloudLayer layer, float3 eye, float3 dir, float2 span, float pixelAngle) {
    float t = 0.5 * (span.x + span.y);
    float3 p = eye + dir * t;
    // A slanting ray crosses more of the layer.
    float path = clamp((span.y - span.x) / (layer.top - layer.base), 1.0, 4.0);
    float beam = t * pixelAngle * min(path, 2.0);
    float cover = streakCover(layer, p, beam);
    float opacity = 1 - pow(abs(1 - min(0.62 * cover * layer.density, 0.95)), path);
    opacity *= 1 - smoothstep(0.375 * layer.range, layer.range, t);
    CloudLight lighting = cloudLighting(layer, dir);
    // Ice lets most light through, and halos ring the Sun at 22 degrees.
    float ring = (dot(dir, sun.xyz) - 0.9272) / 0.0085;
    float3 light = lighting.ambient * 1.5
        + lighting.sunlight * (0.085 + 0.9 * lighting.phase + 0.25 * lighting.rim + 0.16 * exp(-ring * ring));
    return float4(light * opacity, 1 - opacity);
}

// The silver lining: the Sun sent on ahead by the thin edges of a cloud that
// stands near it. It goes to the fringe of a cloud, where the ray still lets two
// thirds of the light pass, and leaves the clear air and the thick heart as
// they are, whatever the march found toward the Sun.
float3 silverLining(CloudLayer layer, float3 dir, float transmission) {
    float a = saturate(transmission);
    float thin = 2.5 * a * a * (1 - a); // At most 0.37.
    CloudLight lighting = cloudLighting(layer, dir);
    // Rays that skim a layer take few steps in it, and its bands would show.
    float skim = lerp(0.3, 1.0, smoothstep(0.03, 0.2, abs(dir.y)));
    return lighting.sunlight * (cloudPhase(dot(dir, sun.xyz), 0.66) * thin * skim * cloudParams[6].z * 0.55);
}

// Premultiplied in-scattered radiance and remaining transmittance of the sky's
// layers up to `limit`, the nearer one over the farther one, and the mean distance
// of what is seen of them.
float4 marchSky(float3 eye, float3 dir, float limit, float pixelAngle, out float distance) {
    float4 cloud = float4(0, 0, 0, 1);
    float sum = 0;
    float2 spans[CLOUD_LAYERS];
    for (uint i = 0; i < CLOUD_LAYERS; ++i) spans[i] = cloudInterval(cloudLayerAt(i), eye, dir, limit);
    bool2 seen = bool2(spans[0].y > spans[0].x, spans[1].y > spans[1].x);
    uint first = seen.y && (!seen.x || spans[1].x < spans[0].x) ? 1 : 0;
    [loop] for (uint k = 0; k < CLOUD_LAYERS; ++k) {
        uint i = k == 0 ? first : 1 - first;
        if (!seen[i] || cloud.a <= 0.012 || cloudViewSteps == 0) continue;
        CloudLayer layer = cloudLayerAt(i);
        float4 found;
        float depth = spans[i].x;
        float mean = 0.5 * (spans[i].x + spans[i].y);
        if (layer.shape == SHAPE_STREAKS) found = shadeStreaks(layer, eye, dir, spans[i], pixelAngle);
        else {
            found = marchVolume(layer, eye, dir, spans[i], pixelAngle, mean);
            found.rgb += silverLining(layer, dir, found.a);
            // A tower can stand far beyond where the ray enters its layer.
            if (layer.shape == SHAPE_TOWERS) depth = mean;
        }
        // The whole is hazed as far as the nearest entry: what lies farther
        // takes here what the air from there adds.
        if (found.a < 1 && depth > spans[first].x) {
            float nearHaze = aerosolHaze(eye * 1000, (eye + dir * spans[first].x) * 1000);
            // Towers rise far above the haze of the valleys, and show much farther.
            float farHaze = layer.shape == SHAPE_TOWERS
                ? max(nearHaze, 0.85 * (1 - exp(-depth * (0.4 + 0.6 * lookSky.z) / 80)))
                : aerosolHaze(eye * 1000, (eye + dir * depth) * 1000);
            float extra = saturate((farHaze - nearHaze) / max(1 - nearHaze, 0.001));
            found.rgb = lerp(found.rgb, horizonRadiance(camera.xyz, dir) * (1 - found.a), extra);
        }
        sum += cloud.a * (1 - found.a) * mean;
        cloud.rgb += cloud.a * found.rgb;
        cloud.a *= found.a;
    }
    distance = sum / max(1 - cloud.a, 0.0001);
    return cloud;
}

// Each texel stops where the pixel at its middle does, so that the land costs no
// march of its own.
float texelLimit(int2 texel, float2 size) {
    float2 full = float2(terrainParams.w, terrainParams.y);
    return marchLimit(min(int2((texel + 0.5) / size * full), int2(full) - 1), full);
}

// The angle that a texel of the clouds covers.
float cloudTexelAngle(float2 size) { return terrainParams.y / (size.y * terrainParams.z); }

float4 marchTexel(int2 texel, float2 size, float limit, out float distance) {
    float3 dir = normalize(cameraRay((texel + 0.5) / size));
    return marchSky(camera.xyz * 0.001, dir, limit, cloudTexelAngle(size), distance);
}

// The clouds of the frame, and how far the march of each texel went.
struct CloudPicture {
    float4 cloud : SV_Target0;
    float limit : SV_Target1;
};

// Marches every texel: the first frame of a view.
CloudPicture clouds_ps(float4 position : SV_Position) {
    float2 size = cloudRenderSize(float2(terrainParams.w, terrainParams.y));
    CloudPicture picture;
    picture.limit = texelLimit(int2(position.xy), size);
    float distance;
    picture.cloud = marchTexel(int2(position.xy), size, picture.limit, distance);
    return picture;
}

// The frames after march one texel of each square of four, a different one at each.
static const int2 CLOUD_ORDER[4] = { int2(0, 0), int2(1, 1), int2(1, 0), int2(0, 1) };

int2 cloudMarched() { return CLOUD_ORDER[uint(cloudReuse.w)]; }

struct FreshClouds {
    float4 cloud : SV_Target0;
    float distance : SV_Target1; // Km, to what is seen of them.
};

FreshClouds clouds_fresh_ps(float4 position : SV_Position) {
    float2 size = cloudRenderSize(float2(terrainParams.w, terrainParams.y));
    int2 texel = min(int2(position.xy) * 2 + cloudMarched(), int2(size) - 1);
    FreshClouds fresh;
    fresh.cloud = marchTexel(texel, size, texelLimit(texel, size), fresh.distance);
    return fresh;
}

Texture2D<float4> cloudPast : register(t26);      // The clouds of the last frame.
Texture2D<float> cloudPastLimit : register(t27);  // And how far their march went.
Texture2D<float4> cloudFresh : register(t28);     // The texels that this frame marched.
Texture2D<float> cloudFreshDistance : register(t29); // And how far what they see lies.
SamplerState cloudPictureSampler : register(s2);

// The whole picture: the texels that were just marched, and the others as the last frame
// saw them, found again where the turn and the move of the camera put them.
CloudPicture clouds_reuse_ps(float4 position : SV_Position) {
    float2 size = cloudRenderSize(float2(terrainParams.w, terrainParams.y));
    int2 texel = int2(position.xy);
    int2 marched = cloudMarched();
    CloudPicture picture;
    picture.limit = texelLimit(texel, size);
    if (all((texel & 1) == marched)) {
        picture.cloud = cloudFresh.Load(int3(texel >> 1, 0));
        return picture;
    }
    // What was just marched around the texel: the range of what it can show, and how
    // far that lies, which the most opaque of them tells best.
    float2 freshSize = ceil(size / 2);
    int2 near = (texel - marched + 1) >> 1;
    float4 low = 1e9, high = -1e9;
    float distance = 0, clearest = 1;
    [unroll] for (int y = -1; y <= 1; ++y) {
        [unroll] for (int x = -1; x <= 1; ++x) {
            int3 at = int3(clamp(near + int2(x, y), 0, int2(freshSize) - 1), 0);
            float4 fresh = cloudFresh.Load(at);
            low = min(low, fresh);
            high = max(high, fresh);
            if (fresh.a < clearest) {
                clearest = fresh.a;
                distance = cloudFreshDistance.Load(at);
            }
        }
    }
    float3 dir = normalize(cameraRay((texel + 0.5) / size));
    // Clear sky all around: where the ray enters the layers will do.
    if (clearest > 0.999) distance = max(cloudExtent(camera.xyz * 0.001, dir).x, 0.3);
    distance = clamp(distance, 0.05, picture.limit);
    float4 before = mul(previousViewProjection, float4(camera.xyz + dir * (distance * 1000), 1));
    float2 past = before.xy / before.w * float2(0.5, -0.5) + 0.5;
    float4 sum = 0;
    float total = 0;
    if (before.w > 0 && all(past >= 0) && all(past <= 1)) {
        // The four texels around that place, but those whose march the land stopped
        // elsewhere, which saw something else.
        float2 at = past * size - 0.5;
        // A camera that stands still must find each texel again, not a blend that the
        // rounding leaves of it and its neighbours.
        at = abs(at - round(at)) < 0.01 ? round(at) : at;
        float2 share = frac(at);
        int2 first = int2(floor(at));
        [unroll] for (int i = 0; i < 4; ++i) {
            int3 old = int3(clamp(first + int2(i & 1, i >> 1), 0, int2(size) - 1), 0);
            float limit = cloudPastLimit.Load(old);
            bool alike = (limit >= 1e8 && picture.limit >= 1e8)
                || abs(limit - picture.limit) <= 0.1 * picture.limit + 0.05;
            float weight = ((i & 1) ? share.x : 1 - share.x) * ((i >> 1) ? share.y : 1 - share.y);
            if (!alike) continue;
            sum += weight * cloudPast.Load(old);
            total += weight;
        }
    }
    if (total < 0.05) {
        float2 at = (texel - marched) * 0.5 + 0.5;
        picture.cloud = cloudFresh.SampleLevel(cloudPictureSampler, clamp(at, 0.5, freshSize - 0.5) / freshSize, 0);
        return picture;
    }
    picture.cloud = sum / total;
    // A camera that moves far in a frame can put an old texel a little off: it is then
    // kept within what was just marched around it.
    float shift = length(camera.xyz - cloudReuse.xyz) * 0.001 / (distance * cloudTexelAngle(size));
    picture.cloud = lerp(picture.cloud, clamp(picture.cloud, low, high), saturate(shift - 0.25));
    return picture;
}

float cloud_shadow_ps(float4 position : SV_Position) : SV_Target {
    float2 xz = cloudShadowOrigin() + (position.xy - 0.5 * cloudShadowSize) * CLOUD_SHADOW_TEXEL;
    float3 eye = float3(xz.x, lakeLevel, xz.y) * 0.001;
    float texel = CLOUD_SHADOW_TEXEL * 0.001;
    float opticalDepth = 0;
    [loop] for (uint k = 0; k < CLOUD_LAYERS; ++k) {
        CloudLayer layer = cloudLayerAt(k);
        float2 span = cloudInterval(layer, eye, sun.xyz, 1e9);
        if (span.y <= span.x) continue;
        if (layer.shape == SHAPE_STREAKS) {
            // Ice high up only dims the Sun.
            float3 p = eye + sun.xyz * (0.5 * (span.x + span.y));
            opticalDepth += 0.12 * streakCover(layer, p, 0.5) * layer.density;
            continue;
        }
        // Towers are deep, and take twice the samples.
        uint steps = layer.shape == SHAPE_TOWERS ? cloudShadowSteps * 2 : cloudShadowSteps;
        float stepKm = (span.y - span.x) / steps;
        float3 dx, dy;
        cloudGradients(sun.xyz, stepKm, texel, layer.invSize, dx, dy);
        [loop] for (uint i = 0; i < steps; ++i) {
            opticalDepth += cloudDensity(layer, eye + sun.xyz * (span.x + (i + 0.5) * stepKm), false, dx, dy) * stepKm;
        }
    }
    // Broad, low-frequency extinction from the same moving density field as the sky.
    return 0.20 + 0.80 * exp(-3.6 * opticalDepth);
}
