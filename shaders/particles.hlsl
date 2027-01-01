// The particles of the effects: a compute shader gives them birth and moves them, then
// each one is drawn as a quad that faces the camera. One emitter is one dispatch and one
// draw, over a ring of slots of its own in the buffer: the births take the slots after
// those of the last ones. See `src/particles.rs`.

#include "lighting.hlsli"

static const uint CURVE_SAMPLES = 16;

// As `Particle` of `src/particles.rs`, 48 bytes. One whose age is past its life is dead,
// and so is one that has none.
struct Particle {
    float3 position;
    float age;
    float3 velocity;
    float life;
    float size;
    float angle;
    float spin;
    uint seed;
};

// As `EmitterConstants` of `src/particles.rs`.
cbuffer Emitter : register(b1) {
    // The matrix of the emitter by rows: a row of its axes, then where it is.
    float4 worldX;
    float4 worldY;
    float4 worldZ;
    // Slots, the slot of the first birth, births, and the number of the first of them.
    uint4 births;
    // Shape, whether every particle that is not born now dies, seed, sprite.
    uint4 kind;
    float4 timing;     // Seconds to move by, time for the turbulence, drag, upward pull.
    float4 shape;      // Radius, then the sides of a box.
    float4 direction;  // Cosine of the spread, then unused.
    float4 ranges;     // Lifetime from, to; speed from, to.
    float4 sizes;      // Size from, to; spin from, to in radians per second.
    float4 motion;     // Turbulence, one over its size, stretch in seconds, intensity.
    float4 look;       // Lit, additive, the scale of the entity, then unused.
    float4 colors[CURVE_SAMPLES]; // Colour and opacity over the life.
    float4 growth[CURVE_SAMPLES / 4]; // The factor on the size over the life.
};

static const uint SHAPE_POINT = 0;
static const uint SHAPE_SPHERE = 1;
static const uint SHAPE_BOX = 2;
static const uint SHAPE_DISC = 3;
static const uint SPRITE_SOFT = 0;
static const uint SPRITE_PUFF = 1;

static const float TURN = 6.2831853;

uint scramble(uint value) {
    // PCG: one step, then its output permutation.
    uint state = value * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28) + 4u)) ^ state) * 277803737u;
    return (word >> 22) ^ word;
}

float next(inout uint state) {
    state = scramble(state);
    return (state >> 8) / 16777216.0;
}

float3 turned(float3 local) {
    return float3(dot(worldX.xyz, local), dot(worldY.xyz, local), dot(worldZ.xyz, local));
}

// A value from -1 to 1 for each axis, smooth over space.
float3 corner(int3 cell) {
    uint state = scramble((uint)cell.x * 73856093u ^ (uint)cell.y * 19349663u ^ (uint)cell.z * 83492791u);
    float x = next(state), y = next(state), z = next(state);
    return float3(x, y, z) * 2 - 1;
}

float3 swirl(float3 place) {
    int3 cell = (int3)floor(place);
    float3 part = frac(place);
    part = part * part * (3 - 2 * part);
    float3 low = lerp(lerp(corner(cell), corner(cell + int3(1, 0, 0)), part.x),
                      lerp(corner(cell + int3(0, 1, 0)), corner(cell + int3(1, 1, 0)), part.x), part.y);
    float3 high = lerp(lerp(corner(cell + int3(0, 0, 1)), corner(cell + int3(1, 0, 1)), part.x),
                       lerp(corner(cell + int3(0, 1, 1)), corner(cell + int3(1, 1, 1)), part.x), part.y);
    return lerp(low, high, part.z);
}

Particle born(uint number) {
    uint random = scramble(kind.z ^ scramble(number));
    // A direction on the whole sphere, for the sphere and for a place inside it.
    float up = next(random) * 2 - 1, around = next(random) * TURN;
    float level = sqrt(saturate(1 - up * up));
    float3 outward = float3(level * cos(around), up, level * sin(around));
    float3 place = 0;
    float3 inside = float3(next(random), next(random), next(random));
    if (kind.x == SHAPE_SPHERE) {
        place = outward * shape.x * pow(inside.x, 1.0 / 3.0);
    } else if (kind.x == SHAPE_BOX) {
        place = (inside - 0.5) * shape.yzw;
    } else if (kind.x == SHAPE_DISC) {
        float reach = shape.x * sqrt(inside.x), turn = inside.y * TURN;
        place = float3(reach * cos(turn), 0, reach * sin(turn));
    }
    // Evenly over the cap of the sphere that the spread leaves around +Y.
    float height = lerp(1, direction.x, next(random));
    float flat = sqrt(saturate(1 - height * height)), heading = next(random) * TURN;
    float3 away = kind.x == SHAPE_SPHERE
        ? outward
        : float3(flat * cos(heading), height, flat * sin(heading));

    Particle particle;
    particle.position = float3(worldX.w, worldY.w, worldZ.w) + turned(place);
    particle.velocity = turned(away) * lerp(ranges.z, ranges.w, next(random));
    particle.age = 0;
    particle.life = lerp(ranges.x, ranges.y, next(random));
    particle.size = lerp(sizes.x, sizes.y, next(random)) * look.z;
    particle.spin = lerp(sizes.z, sizes.w, next(random));
    particle.angle = (sizes.z != 0 || sizes.w != 0) ? next(random) * TURN : 0;
    particle.seed = random;
    return particle;
}

void advance(inout Particle particle, float seconds) {
    float3 pull = float3(0, timing.w, 0);
    [branch] if (motion.x > 0) {
        // The swirls rise and drift, so that a still particle is still pushed about.
        float3 drift = float3(0.31, -0.87, 0.19) * timing.y;
        pull += swirl(particle.position * motion.y + drift) * motion.x;
    }
    particle.velocity = (particle.velocity + pull * seconds) * exp(-timing.z * seconds);
    particle.position += particle.velocity * seconds;
    particle.angle += particle.spin * seconds;
    particle.age += seconds;
}

RWStructuredBuffer<Particle> slots : register(u0);

[numthreads(64, 1, 1)]
void particle_simulate(uint3 thread : SV_DispatchThreadID) {
    uint slot = thread.x, capacity = births.x;
    if (slot >= capacity) return;
    uint rank = (slot + capacity - births.y) % capacity;
    if (rank < births.z) {
        // The births are spread over the step, so that they do not come in layers.
        float age = timing.x * (1 - (rank + 0.5) / births.z);
        Particle particle = born(births.w + rank);
        advance(particle, age);
        slots[slot] = particle;
    } else if (kind.y != 0) {
        slots[slot] = (Particle)0;
    } else {
        Particle particle = slots[slot];
        if (particle.age >= particle.life) return;
        advance(particle, timing.x);
        slots[slot] = particle;
    }
}

StructuredBuffer<Particle> particles : register(t0);

struct Drawn {
    float4 position : SV_Position;
    float2 uv : UV;
    float4 color : COLOR;
    nointerpolation float seed : SEED;
};

// The light that a particle without a light of its own gets: the Sun and the sky as on a
// small cloud, which light from behind goes through, and the lights of the entities.
float3 lightAt(float3 world, float3 toCamera) {
    float irradiance = sun.w * 0.65 * smoothstep(0.0, 0.11, sun.y);
    float3 light = irradiance * float3(1.0, 0.926, 0.82) * 0.2;
    const float3 skyLight = float3(0.26, 0.30, 0.34), groundLight = float3(0.10, 0.09, 0.07);
    light += daylightFill() * lerp(groundLight, skyLight, 0.75);
    [branch] if (lightCount > 0) {
        light += entityLights(world, float3(0, 1, 0), toCamera, 1, 0, 1, 0, true, 1);
    }
    return light;
}

Drawn particle_vs(uint vertex : SV_VertexID, uint slot : SV_InstanceID) {
    Particle particle = particles[slot];
    Drawn drawn = (Drawn)0;
    // A dead one is a quad of no size.
    if (!(particle.age < particle.life)) return drawn;
    const float2 corners[6] = {
        float2(-1, -1), float2(-1, 1), float2(1, 1), float2(-1, -1), float2(1, 1), float2(1, -1),
    };
    float2 uv = corners[vertex];
    float time = saturate(particle.age / particle.life) * (CURVE_SAMPLES - 1);
    uint at = min((uint)time, CURVE_SAMPLES - 2);
    float part = time - at;
    float4 color = lerp(colors[at], colors[at + 1], part);
    float factor = lerp(growth[at / 4][at % 4], growth[(at + 1) / 4][(at + 1) % 4], part);
    float half_size = 0.5 * particle.size * factor;

    float3 centre = bent(particle.position);
    float3 toCamera = camera.xyz - centre;
    float3 forward = toCamera / max(length(toCamera), 1e-4);
    float3 side = cross(float3(0, 1, 0), forward);
    side = dot(side, side) > 1e-6 ? normalize(side) : float3(1, 0, 0);
    float3 top = cross(forward, side);
    float angle = particle.angle, sine, cosine;
    sincos(angle, sine, cosine);
    float3 right = side * cosine + top * sine;
    float3 above = top * cosine - side * sine;
    float tall = half_size;
    [branch] if (motion.z > 0) {
        // Drawn along the way it goes, as far as the camera sees that way.
        float3 across = particle.velocity - forward * dot(particle.velocity, forward);
        float speed = length(across);
        if (speed > 1e-3) {
            above = across / speed;
            right = cross(above, forward);
            tall += 0.5 * speed * motion.z;
        }
    }
    float3 world = centre + right * (uv.x * half_size) + above * (uv.y * tall);
    drawn.position = mul(viewProjection, float4(world, 1));
    drawn.uv = uv;
    color.rgb *= motion.w;
    if (look.x > 0) color.rgb *= lightAt(particle.position, forward);
    drawn.color = color;
    drawn.seed = (particle.seed & 1023) / 8.0;
    return drawn;
}

float speckle(float2 place) {
    int2 cell = (int2)floor(place);
    float2 part = frac(place);
    part = part * part * (3 - 2 * part);
    float a = corner(int3(cell, 0)).x, b = corner(int3(cell + int2(1, 0), 0)).x;
    float c = corner(int3(cell + int2(0, 1), 0)).x, d = corner(int3(cell + int2(1, 1), 0)).x;
    return lerp(lerp(a, b, part.x), lerp(c, d, part.x), part.y);
}

struct Laid {
    float4 color : SV_Target0;
    // What the upscaling takes from the new frame, as it has no motion of a particle.
    float reactive : SV_Target1;
};

Laid particle_ps(Drawn drawn) {
    float edge = saturate(1 - dot(drawn.uv, drawn.uv));
    float alpha;
    if (kind.w == SPRITE_SOFT) {
        alpha = edge * edge;
    } else if (kind.w == SPRITE_PUFF) {
        float2 place = drawn.uv * 2.2 + drawn.seed;
        float broken = 0.65 * speckle(place) + 0.35 * speckle(place * 2.3);
        alpha = saturate(edge * edge * (1.25 + 1.4 * broken));
    } else {
        alpha = smoothstep(0.0, 0.35, edge);
    }
    alpha *= drawn.color.a;
    Laid laid;
    // Premultiplied: what adds its light covers nothing of what is behind.
    laid.color = float4(drawn.color.rgb * alpha, look.y > 0 ? 0 : alpha);
    laid.reactive = min(alpha, 0.9);
    return laid;
}
