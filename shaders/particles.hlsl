// The particles of the effects: compute shaders give them birth, move them and sort them,
// then each one is drawn as a quad that faces the camera. An emitter is one dispatch over
// a ring of slots of its own in the buffer: the births take the slots after those of the
// last ones. See `src/renderer/particles.rs`.

#include "terrain_surface.hlsli"
#include "aerial.hlsli"

static const uint CURVE_SAMPLES = 16;

// As `Particle` of `src/renderer/particles.rs`, 48 bytes. One whose age is past its life
// is dead, and so is one that has none.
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

// As `EmitterConstants` of `src/renderer/particles.rs`, 768 bytes.
struct EmitterData {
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
    float4 direction;  // Cosine of the spread, the wind that carries (x, z), bounce.
    float4 ranges;     // Lifetime from, to; speed from, to.
    float4 sizes;      // Size from, to; spin from, to in radians per second.
    float4 motion;     // Turbulence, one over its size, stretch in seconds, intensity.
    float4 look;       // Lit, additive, the scale of the entity, the force fields (a bit each).
    uint4 picture;     // Place of the texture plus one (0: none), columns, rows, collision.
    float4 flipbook;   // Times through the pictures over a life, flat on the ground, a ribbon, then unused.
    float4 colors[CURVE_SAMPLES]; // Colour and opacity over the life.
    float4 growth[CURVE_SAMPLES / 4]; // The factor on the size over the life.
    // What moved the entity in the step, by rows, for the particles that follow it.
    float4 movedX;
    float4 movedY;
    float4 movedZ;
    float4 path;       // From the emitter to where it was a step ago, then the vortex in radians per second.
    float4 carried;    // The velocity that a birth takes from the entity, then whether particles follow it.
    float4 spins[CURVE_SAMPLES / 4]; // The factor on the spin over the life.
    // 0: for one born from deaths, births at each, whether only at hits, and the part of
    // its speed that they take. 1: for a ribbon, the first slot, the slots, and that of
    // the next birth.
    // 2: whether it collides with what the last frame saw.
    float4 spare[5];
    // The camera of the depth that it collides with, and its inverse.
    column_major float4x4 seen;
    column_major float4x4 unseen;
    float4 room[8];
};

// One emitter for the compute shaders, all of those of the frame for the draw.
ConstantBuffer<EmitterData> emitter : register(b1);
StructuredBuffer<EmitterData> emitters : register(t1, space2);

// As `FieldData` of `src/renderer/particles.rs`: a force field of the world.
struct Field {
    float4 place; // Where it is, then its radius.
    float4 axis;  // Its axis, then its strength.
    uint4 kind;
};
StructuredBuffer<Field> fields : register(t4, space2);
static const uint FIELD_VORTEX = 1;
static const uint FIELD_PULL = 2;
// How fast a wind or a vortex takes a particle along at its middle, per second.
static const float FIELD_GRIP = 3;

// What a dispatch or a draw is told beside the emitter: see each entry.
cbuffer Given : register(b2) { uint4 given; }

// A particle in the order of the draw: the square of its distance to the camera, below 0
// for a dead one, then the place of its emitter and its slot.
struct Entry {
    float key;
    uint id;
};
static const uint SLOT_BITS = 20;

static const uint SHAPE_SPHERE = 1;
static const uint SHAPE_BOX = 2;
static const uint SHAPE_DISC = 3;
static const uint SHAPE_CONE = 4;
static const uint SPRITE_SOFT = 0;
static const uint SPRITE_PUFF = 1;
static const uint SPRITE_DISC = 2;
static const uint COLLISION_BOUNCE = 1;
static const uint COLLISION_DIE = 3;

static const float TURN = 6.2831853;

// The age of a particle that died: one that met the ground or the sea and was stopped
// there has `HIT` or more, and one whose death has been seen has `GONE`.
static const float HIT = 1e6;
static const float GONE = 2e9;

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
    return float3(dot(emitter.worldX.xyz, local), dot(emitter.worldY.xyz, local), dot(emitter.worldZ.xyz, local));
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

Particle born(uint number, float3 origin) {
    uint random = scramble(emitter.kind.z ^ scramble(number));
    // A direction on the whole sphere, for the sphere and for a place inside it.
    float up = next(random) * 2 - 1, around = next(random) * TURN;
    float level = sqrt(saturate(1 - up * up));
    float3 outward = float3(level * cos(around), up, level * sin(around));
    float3 place = 0;
    float3 inside = float3(next(random), next(random), next(random));
    // How far from the middle of a cone, from 0 to 1, and around which way.
    float from = sqrt(inside.x), turn = inside.y * TURN;
    if (emitter.kind.x == SHAPE_SPHERE) {
        place = outward * emitter.shape.x * pow(inside.x, 1.0 / 3.0);
    } else if (emitter.kind.x == SHAPE_BOX) {
        place = (inside - 0.5) * emitter.shape.yzw;
    } else if (emitter.kind.x == SHAPE_DISC || emitter.kind.x == SHAPE_CONE) {
        float reach = emitter.shape.x * from;
        place = float3(reach * cos(turn), 0, reach * sin(turn));
    }
    // Evenly over the cap of the sphere that the spread leaves around +Y.
    float height = lerp(1, emitter.direction.x, next(random));
    float flat = sqrt(saturate(1 - height * height)), heading = next(random) * TURN;
    float3 away = float3(flat * cos(heading), height, flat * sin(heading));
    if (emitter.kind.x == SHAPE_SPHERE) away = outward;
    if (emitter.kind.x == SHAPE_CONE) {
        float lean = from * acos(clamp(emitter.direction.x, -1, 1));
        away = float3(sin(lean) * cos(turn), cos(lean), sin(lean) * sin(turn));
    }

    Particle particle;
    particle.position = origin + turned(place);
    particle.velocity = turned(away) * lerp(emitter.ranges.z, emitter.ranges.w, next(random));
    particle.velocity += emitter.carried.xyz;
    particle.age = 0;
    particle.life = lerp(emitter.ranges.x, emitter.ranges.y, next(random));
    particle.size = lerp(emitter.sizes.x, emitter.sizes.y, next(random)) * emitter.look.z;
    particle.spin = lerp(emitter.sizes.z, emitter.sizes.w, next(random));
    particle.angle = (emitter.sizes.z != 0 || emitter.sizes.w != 0) ? next(random) * TURN : 0;
    particle.seed = random;
    return particle;
}

// Keeps a particle over the ground and the sea, as its emitter says.
void collide(inout Particle particle) {
    uint mode = emitter.picture.w;
    [branch] if (mode == 0) return;
    float4 ground = groundSurface(particle.position.xz);
    float height = ground.x;
    float3 normal = ground.yzw;
    if (waterTint.w > 0.5 && lakeLevel > height) {
        height = lakeLevel;
        normal = float3(0, 1, 0);
    }
    if (particle.position.y >= height) return;
    if (mode == COLLISION_DIE) {
        particle.age = HIT;
        return;
    }
    particle.position.y = height;
    float into = dot(particle.velocity, normal);
    if (into >= 0) return;
    // Bouncing throws it back with a part of its speed; sliding only takes away what
    // goes into the ground.
    if (mode == COLLISION_BOUNCE) {
        particle.velocity = (particle.velocity - 2 * into * normal) * emitter.direction.w;
    } else {
        particle.velocity -= into * normal;
    }
}

Texture2D<float> sceneDepth : register(t2, space2);

// How far behind what is seen a particle can be and still have hit it, in metres.
static const float THICKNESS = 0.5;

// Where the surface at a pixel of the last frame is.
float3 seenPoint(int2 pixel, float2 size, float depth) {
    float2 ndc = ((pixel + 0.5) / size) * float2(2, -2) + float2(-1, 1);
    float4 place = mul(emitter.unseen, float4(ndc, depth, 1));
    return flattened(place.xyz / place.w);
}

// The way along the surface from a pixel to its neighbour `step` away, from whichever
// side is nearer, so that the edge of an object does not count.
float3 seenSlope(int2 pixel, int2 step, float2 size, float3 here) {
    float after = sceneDepth.Load(int3(pixel + step, 0)), before = sceneDepth.Load(int3(pixel - step, 0));
    float3 ahead = seenPoint(pixel + step, size, max(after, 1e-7)) - here;
    float3 behind = here - seenPoint(pixel - step, size, max(before, 1e-7));
    return dot(ahead, ahead) < dot(behind, behind) ? ahead : behind;
}

// Keeps a particle out of what the last frame saw: models, vehicles, trees. Only what
// was in view, and no farther behind it than `THICKNESS`.
void collideSeen(inout Particle particle) {
    uint mode = emitter.picture.w;
    [branch] if (emitter.spare[2].x == 0 || particle.age >= particle.life) return;
    float4 clip = mul(emitter.seen, float4(bent(particle.position), 1));
    if (clip.w <= 0.1) return;
    float2 ndc = clip.xy / clip.w;
    if (any(abs(ndc) >= 0.99)) return;
    uint width, height;
    sceneDepth.GetDimensions(width, height);
    float2 size = float2(width, height);
    int2 pixel = int2((ndc * float2(0.5, -0.5) + 0.5) * size);
    float depth = sceneDepth.Load(int3(pixel, 0));
    if (depth <= 0) return;
    float behind = clip.w - depthProjection.y / (depth + depthProjection.x);
    if (behind < 0.02 || behind > THICKNESS) return;
    if (mode == COLLISION_DIE) {
        particle.age = HIT;
        return;
    }
    float3 here = seenPoint(pixel, size, depth);
    float3 normal = cross(seenSlope(pixel, int2(1, 0), size, here), seenSlope(pixel, int2(0, 1), size, here));
    float area = length(normal);
    if (area < 1e-10) return;
    normal /= area;
    if (dot(normal, camera.xyz - here) < 0) normal = -normal;
    particle.position = here + normal * 0.02;
    float into = dot(particle.velocity, normal);
    if (into >= 0) return;
    if (mode == COLLISION_BOUNCE) {
        particle.velocity = (particle.velocity - 2 * into * normal) * emitter.direction.w;
    } else {
        particle.velocity -= into * normal;
    }
}

// A value of a curve of one number, `age` of the way through a life.
float sampled(float4 curve[CURVE_SAMPLES / 4], float age) {
    float time = saturate(age) * (CURVE_SAMPLES - 1);
    uint at = min((uint)time, CURVE_SAMPLES - 2);
    return lerp(curve[at / 4][at % 4], curve[(at + 1) / 4][(at + 1) % 4], time - at);
}

float3 rotated(float3 v, float3 axis, float sine, float cosine) {
    return v * cosine + cross(axis, v) * sine + axis * (dot(axis, v) * (1 - cosine));
}

// What the force fields that reach its emitter do to a particle in `seconds`.
void pushed(inout Particle particle, float seconds) {
    uint left = (uint)emitter.look.w;
    [loop] while (left != 0) {
        Field field = fields[firstbitlow(left)];
        left &= left - 1;
        float3 away = particle.position - field.place.xyz;
        // All of it in the middle, none of it at the radius.
        float near = 1 - dot(away, away) / (field.place.w * field.place.w);
        if (near <= 0) continue;
        float3 axis = field.axis.xyz;
        float strength = field.axis.w;
        float grip = near * (1 - exp(-FIELD_GRIP * seconds));
        if (field.kind.x == FIELD_PULL) {
            float far = length(away);
            if (far > 0.05) particle.velocity -= away / far * (strength * near * seconds);
        } else if (field.kind.x == FIELD_VORTEX) {
            float3 radial = away - axis * dot(away, axis);
            float around = length(radial);
            if (around > 0.05) {
                float3 outward = radial / around;
                float3 along = cross(axis, outward);
                float speed = dot(particle.velocity, along);
                particle.velocity += along * ((strength - speed) * grip);
                // What holds it on its circle.
                particle.velocity -= outward * (speed * speed / max(around, 0.5) * near * seconds);
            }
        } else {
            particle.velocity += axis * ((strength - dot(particle.velocity, axis)) * grip);
        }
    }
}

// Takes a particle along with the entity that it follows.
void follow(inout Particle particle) {
    float4 place = float4(particle.position, 1);
    particle.position = float3(dot(emitter.movedX, place), dot(emitter.movedY, place), dot(emitter.movedZ, place));
    float3 velocity = particle.velocity;
    particle.velocity = float3(dot(emitter.movedX.xyz, velocity), dot(emitter.movedY.xyz, velocity),
                               dot(emitter.movedZ.xyz, velocity));
}

void advance(inout Particle particle, float seconds) {
    float3 pull = float3(0, emitter.timing.w, 0);
    [branch] if (emitter.motion.x > 0) {
        // The swirls rise and drift, so that a still particle is still pushed about.
        float3 drift = float3(0.31, -0.87, 0.19) * emitter.timing.y;
        pull += swirl(particle.position * emitter.motion.y + drift) * emitter.motion.x;
    }
    float3 velocity = particle.velocity + pull * seconds;
    float keep = exp(-emitter.timing.z * seconds);
    // The drag holds a particle back against the air, which the wind moves. The wind
    // takes along even a particle that has next to no drag.
    float2 air = emitter.direction.yz;
    float along = any(air != 0) ? exp(-max(emitter.timing.z, 0.7) * seconds) : keep;
    velocity.y *= keep;
    velocity.xz = air + (velocity.xz - air) * along;
    particle.velocity = velocity;
    pushed(particle, seconds);
    particle.position += particle.velocity * seconds;
    [branch] if (emitter.path.w != 0) {
        float3 origin = float3(emitter.worldX.w, emitter.worldY.w, emitter.worldZ.w);
        float3 axis = normalize(turned(float3(0, 1, 0)));
        float sine, cosine;
        sincos(emitter.path.w * seconds, sine, cosine);
        particle.position = origin + rotated(particle.position - origin, axis, sine, cosine);
        particle.velocity = rotated(particle.velocity, axis, sine, cosine);
    }
    particle.angle += particle.spin * sampled(emitter.spins, particle.age / particle.life) * seconds;
    particle.age += seconds;
    collide(particle);
    collideSeen(particle);
}

RWStructuredBuffer<Particle> slots : register(u0);
// The slots of the emitter that one born from deaths is born from.
RWStructuredBuffer<Particle> parents : register(u2);

[numthreads(64, 1, 1)]
void particle_simulate(uint3 thread : SV_DispatchThreadID) {
    uint slot = thread.x, capacity = emitter.births.x;
    if (slot >= capacity) return;
    uint per_death = (uint)emitter.spare[0].x;
    [branch] if (per_death > 0 && emitter.timing.x > 0) {
        // Each slot of the other has `per_death` of these. It was moved before.
        Particle parent = parents[slot / per_death];
        float least = emitter.spare[0].y > 0 ? HIT : parent.life;
        if (parent.life > 0 && parent.age >= least && parent.age < GONE) {
            float3 place = parent.position + float3(0, 0.02, 0);
            Particle child = born(slot ^ parent.seed, place);
            child.velocity += parent.velocity * emitter.spare[0].z;
            slots[slot] = child;
            return;
        }
    }
    uint rank = (slot + capacity - emitter.births.y) % capacity;
    if (rank < emitter.births.z) {
        // The births are spread over the step, so that they do not come in layers. The
        // step of an effect that starts is long, and is taken in parts.
        float age = emitter.timing.x * (1 - (rank + 0.5) / emitter.births.z);
        float3 origin = float3(emitter.worldX.w, emitter.worldY.w, emitter.worldZ.w);
        Particle particle = born(emitter.births.w + rank, origin);
        // Along the way that the entity came, so that a trail has no gaps.
        if (emitter.timing.x > 0) particle.position += emitter.path.xyz * (age / emitter.timing.x);
        uint parts = clamp((uint)ceil(age * 15), 1u, 64u);
        [loop] for (uint part = 0; part < parts && particle.age < particle.life; ++part) {
            advance(particle, age / parts);
        }
        slots[slot] = particle;
    } else if (emitter.kind.y != 0) {
        slots[slot] = (Particle)0;
    } else {
        Particle particle = slots[slot];
        if (particle.age >= particle.life) {
            // Those born from its death have seen it.
            if (emitter.timing.x > 0 && particle.life > 0 && particle.age < GONE) {
                particle.age = GONE;
                slots[slot] = particle;
            }
            return;
        }
        if (emitter.carried.w > 0) follow(particle);
        if (emitter.timing.x > 0) advance(particle, emitter.timing.x);
        slots[slot] = particle;
    }
}

// --- The order of the draw: the far ones first. ---

RWStructuredBuffer<Entry> keys : register(u1);

// Writes an entry for each slot of an emitter, from `given.x` of the order. Its slots
// start at `given.y` of the buffer, and it is the emitter `given.z` of the frame.
[numthreads(64, 1, 1)]
void particle_keys(uint3 thread : SV_DispatchThreadID) {
    uint slot = thread.x;
    if (slot >= emitter.births.x) return;
    Particle particle = slots[slot];
    float3 away = particle.position - camera.xyz;
    Entry entry;
    entry.key = particle.age < particle.life ? dot(away, away) : -1;
    entry.id = (given.z << SLOT_BITS) | (given.y + slot);
    keys[given.x + slot] = entry;
}

// Fills `given.y` entries from `given.x` with dead ones, up to a power of two.
[numthreads(64, 1, 1)]
void particle_pad(uint3 thread : SV_DispatchThreadID) {
    if (thread.x >= given.y) return;
    Entry entry;
    entry.key = -1;
    entry.id = 0;
    keys[given.x + thread.x] = entry;
}

// A bitonic sort, from the largest key to the smallest. A group sorts a block of entries
// in its own memory; what spans more than a block goes through the buffer.
static const uint BLOCK = 1024; // As `BLOCK` of `particles.rs`.
groupshared Entry block[BLOCK];

void order_block(uint a, uint b) {
    Entry first = block[a], second = block[b];
    if (first.key < second.key) {
        block[a] = second;
        block[b] = first;
    }
}

// Orders the pairs half of `height` apart, within each run of `height` of the block.
void disperse_block(uint pair, uint height) {
    uint half_height = height / 2;
    uint first = (pair / half_height) * height + pair % half_height;
    order_block(first, first + half_height);
}

void load_block(uint pair, uint start) {
    block[pair] = keys[start + pair];
    block[pair + BLOCK / 2] = keys[start + pair + BLOCK / 2];
}

void store_block(uint pair, uint start) {
    keys[start + pair] = block[pair];
    keys[start + pair + BLOCK / 2] = block[pair + BLOCK / 2];
}

// Sorts a block.
[numthreads(512, 1, 1)]
void particle_sort_block(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID) {
    uint pair = local.x, start = group.x * BLOCK;
    load_block(pair, start);
    for (uint height = 2; height <= BLOCK; height *= 2) {
        GroupMemoryBarrierWithGroupSync();
        // The first pass of a height compares each entry with its mirror in the run.
        uint half_height = height / 2;
        uint run = (pair / half_height) * height, offset = pair % half_height;
        order_block(run + offset, run + height - 1 - offset);
        for (uint smaller = half_height; smaller > 1; smaller /= 2) {
            GroupMemoryBarrierWithGroupSync();
            disperse_block(pair, smaller);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    store_block(pair, start);
}

// Ends a height that is larger than a block, within each block.
[numthreads(512, 1, 1)]
void particle_sort_merge(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID) {
    uint pair = local.x, start = group.x * BLOCK;
    load_block(pair, start);
    for (uint height = BLOCK; height > 1; height /= 2) {
        GroupMemoryBarrierWithGroupSync();
        disperse_block(pair, height);
    }
    GroupMemoryBarrierWithGroupSync();
    store_block(pair, start);
}

// One pass over the buffer, of the height `given.y`: against the mirror in the run if
// `given.z` is 0, else half of the height apart.
[numthreads(64, 1, 1)]
void particle_sort_pass(uint3 thread : SV_DispatchThreadID) {
    uint pair = thread.x, height = given.y, half_height = height / 2;
    uint run = (pair / half_height) * height, offset = pair % half_height;
    uint a = run + offset;
    uint b = given.z == 0 ? run + height - 1 - offset : a + half_height;
    Entry first = keys[a], second = keys[b];
    if (first.key < second.key) {
        keys[a] = second;
        keys[b] = first;
    }
}

// --- The draw. ---

StructuredBuffer<Particle> particles : register(t0, space2);
StructuredBuffer<Entry> order : register(t3, space2);
Texture2D<float4> pictures[32] : register(t0, space1); // As `PARTICLE_PICTURES` of `layout.rs`.
SamplerState pictureSampler : register(s0, space1);

struct Drawn {
    float4 position : SV_Position;
    float2 uv : UV;
    float4 color : COLOR;
    // The air between the camera and the particle: what it adds, and what it lets through.
    float3 veil : VEIL;
    float3 through : THROUGH;
    float depth : DEPTH; // Along the view, in metres.
    nointerpolation float soft : SOFT; // How far in front of what is behind it it fades.
    nointerpolation float seed : SEED;
    nointerpolation uint4 mode : MODE; // Sprite, additive, texture plus one, frame.
    nointerpolation uint2 grid : GRID;
};

// The light that a particle without a light of its own gets: the Sun and the sky as on a
// small cloud, which light from behind goes through, and the lights of the entities and
// of the effects.
float3 lightAt(float3 world, float3 toCamera) {
    float irradiance = sun.w * 0.65 * smoothstep(0.0, 0.11, sun.y);
    float3 light = 0;
    [branch] if (irradiance > 0) {
        light = irradiance * float3(1.0, 0.926, 0.82) * 0.2 * visibility(world, sun.xyz) * cloudVisibility(world);
    }
    const float3 skyLight = float3(0.26, 0.30, 0.34), groundLight = float3(0.10, 0.09, 0.07);
    light += daylightFill() * lerp(groundLight, skyLight, 0.75);
    [branch] if (lightCount > 0) {
        light += entityLights(world, float3(0, 1, 0), toCamera, 1, 0, 1, 0, true, 1);
    }
    return light;
}

float4 coloured(uint index, float age) {
    float time = age * (CURVE_SAMPLES - 1);
    uint at = min((uint)time, CURVE_SAMPLES - 2);
    return lerp(emitters[index].colors[at], emitters[index].colors[at + 1], time - at);
}

float grown(uint index, float age) {
    float time = age * (CURVE_SAMPLES - 1);
    uint at = min((uint)time, CURVE_SAMPLES - 2);
    return lerp(emitters[index].growth[at / 4][at % 4], emitters[index].growth[(at + 1) / 4][(at + 1) % 4], time - at);
}

// The farthest that two births of a ribbon are apart without it being cut, in metres.
static const float RIBBON_BREAK = 30;

// The slot of a ribbon `steps` births from `slot`: after it, or before it if below 0.
uint along(uint slot, int steps, uint3 ring) {
    return ring.x + (slot - ring.x + ring.y + steps) % ring.y;
}

// Whether the particle of `other` is the one that comes right after that of `one`.
bool joined(Particle one, Particle other) {
    float3 apart = other.position - one.position;
    float reach = dot(apart, apart);
    return one.age < one.life && other.age < other.life && one.age >= other.age
        && reach > 1e-8 && reach < RIBBON_BREAK * RIBBON_BREAK;
}

// The corner `vertex` of the strip from the birth before `slot` to its particle. Where
// they are, how wide, and which particle of the two is at this corner.
bool ribbon(uint vertex, uint slot, uint index, out Particle end, out float3 world, out float half_size) {
    uint3 ring = (uint3)emitters[index].spare[1].xyz;
    end = particles[slot];
    world = 0;
    half_size = 0;
    // The slot of the next birth holds the oldest, which nothing comes before.
    if (slot - ring.x == ring.z) return false;
    uint before = along(slot, -1, ring);
    Particle older = particles[before];
    if (!joined(older, end)) return false;
    // The way of the ribbon at each end is that from its neighbour to its other one, so
    // that two strips meet without a gap.
    float3 from = older.position, to = end.position;
    if (vertex >> 1) {
        uint next = along(slot, 1, ring);
        Particle newer = particles[next];
        if (next - ring.x != ring.z && joined(end, newer)) to = newer.position;
        from = older.position;
    } else {
        end = older;
        if (before - ring.x != ring.z) {
            Particle oldest = particles[along(before, -1, ring)];
            if (joined(oldest, older)) from = oldest.position;
        }
    }
    float age = saturate(end.age / end.life);
    half_size = 0.5 * end.size * grown(index, age);
    float3 centre = bent(end.position);
    float3 side = cross(to - from, camera.xyz - centre);
    float wide = length(side);
    side = wide > 1e-6 ? side / wide : float3(1, 0, 0);
    world = centre + side * ((vertex & 1) ? half_size : -half_size);
    return true;
}

Drawn particle_vs(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {
    Drawn drawn = (Drawn)0;
    // Sorted (`given.z`), one draw is for all the emitters. Else there is one for each,
    // whose slots start at `given.x` and which is the emitter `given.y`.
    uint slot = given.x + instance, index = given.y;
    if (given.z != 0) {
        Entry entry = order[instance];
        if (entry.key < 0) return drawn;
        slot = entry.id & ((1u << SLOT_BITS) - 1);
        index = entry.id >> SLOT_BITS;
    }
    Particle particle = particles[slot];
    // A dead one is a quad of no size.
    if (!(particle.age < particle.life)) return drawn;
    // A strip of two triangles.
    float2 uv = float2(vertex >> 1, vertex & 1) * 2 - 1;
    float age = saturate(particle.age / particle.life);
    float half_size = 0.5 * particle.size * grown(index, age);
    bool strip = emitters[index].flipbook.z > 0;
    float3 ribboned = 0;
    if (strip) {
        Particle end;
        if (!ribbon(vertex, slot, index, end, ribboned, half_size)) return drawn;
        particle = end;
        age = saturate(particle.age / particle.life);
        // The picture goes along each strip, and a round sprite fades to its sides.
        uv = float2(uv.y, emitters[index].picture.x != 0 ? uv.x : 0);
    }
    float4 color = coloured(index, age);

    float3 centre = bent(particle.position);
    float3 toCamera = camera.xyz - centre;
    float3 forward = toCamera / max(length(toCamera), 1e-4);
    float3 side = cross(float3(0, 1, 0), forward);
    side = dot(side, side) > 1e-6 ? normalize(side) : float3(1, 0, 0);
    float3 top = cross(forward, side);
    bool flat = emitters[index].flipbook.y > 0;
    if (flat) {
        side = float3(1, 0, 0);
        top = float3(0, 0, 1);
    }
    float sine, cosine;
    sincos(particle.angle, sine, cosine);
    float3 right = side * cosine + top * sine;
    float3 above = top * cosine - side * sine;
    float tall = half_size;
    float4 motion = emitters[index].motion;
    [branch] if (motion.z > 0 && !flat && !strip) {
        // Drawn along the way it goes, as far as the camera sees that way.
        float3 across = particle.velocity - forward * dot(particle.velocity, forward);
        float speed = length(across);
        if (speed > 1e-3) {
            above = across / speed;
            right = cross(above, forward);
            tall += 0.5 * speed * motion.z;
        }
    }
    float3 world = strip ? ribboned : centre + right * (uv.x * half_size) + above * (uv.y * tall);
    drawn.position = mul(viewProjection, float4(world, 1));
    drawn.depth = drawn.position.w;
    // A flat one lies close over the ground, which must not fade it away.
    drawn.soft = flat ? 0.02 : max(half_size, 0.02);
    drawn.uv = uv;
    color.rgb *= motion.w;
    if (emitters[index].look.x > 0) color.rgb *= lightAt(particle.position, forward);
    drawn.color = color;

    float3 along = particle.position - camera.xyz;
    float3 direction = along / max(length(along), 1e-4);
    float3 horizon = horizonRadiance(direction);
    drawn.veil = aerialColor(camera.xyz, particle.position, 0, horizon);
    drawn.through = aerialColor(camera.xyz, particle.position, 1, horizon) - drawn.veil;

    drawn.seed = (particle.seed & 1023) / 8.0;
    uint4 picture = emitters[index].picture;
    uint frames = picture.y * picture.z;
    // A life ends on the last picture rather than back on the first one.
    uint frame = (uint)(min(age, 0.9999) * emitters[index].flipbook.x * frames) % frames;
    drawn.mode = uint4(emitters[index].kind.w, emitters[index].look.y > 0, picture.x, frame);
    drawn.grid = picture.yz;
    return drawn;
}

struct Laid {
    float4 color : SV_Target0;
    // What the upscaling takes from the new frame, as it has no motion of a particle.
    float reactive : SV_Target1;
};

// --- Debris: each particle a small rock. ---

// The 12 corners of an icosahedron, and its 20 faces.
static const float PHI = 1.618034;
static const float3 CORNERS[12] = {
    float3(-1, PHI, 0), float3(1, PHI, 0), float3(-1, -PHI, 0), float3(1, -PHI, 0),
    float3(0, -1, PHI), float3(0, 1, PHI), float3(0, -1, -PHI), float3(0, 1, -PHI),
    float3(PHI, 0, -1), float3(PHI, 0, 1), float3(-PHI, 0, -1), float3(-PHI, 0, 1),
};
static const uint FACES[60] = {
    0, 11, 5, 0, 5, 1, 0, 1, 7, 0, 7, 10, 0, 10, 11,
    1, 5, 9, 5, 11, 4, 11, 10, 2, 10, 7, 6, 7, 1, 8,
    3, 9, 4, 3, 4, 2, 3, 2, 6, 3, 6, 8, 3, 8, 9,
    4, 9, 5, 2, 4, 11, 6, 2, 10, 8, 6, 7, 9, 8, 1,
};

// A corner of the rock of `seed`, from its middle, for a size of 1: pushed in or out,
// and the whole squashed, so that no two are alike.
float3 rockCorner(uint seed, uint at) {
    uint state = scramble(seed ^ (at * 2654435761u));
    float reach = 0.6 + 0.65 * next(state);
    uint whole = scramble(seed);
    float3 squash = float3(1, 0.55 + 0.45 * next(whole), 0.7 + 0.5 * next(whole));
    return CORNERS[at] * (0.526 * 0.5 * reach) * squash;
}

Drawn debris_vs(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {
    Drawn drawn = (Drawn)0;
    uint index = given.y;
    Particle particle = particles[given.x + instance];
    if (!(particle.age < particle.life)) return drawn;
    float age = saturate(particle.age / particle.life);
    float size = particle.size * grown(index, age);

    // It turns about an axis of its own.
    uint random = scramble(particle.seed + 7);
    float up = next(random) * 2 - 1, around = next(random) * TURN;
    float level = sqrt(saturate(1 - up * up));
    float3 axis = float3(level * cos(around), up, level * sin(around));
    float sine, cosine;
    sincos(particle.angle, sine, cosine);
    uint face = vertex / 3;
    float3 corners[3];
    for (uint i = 0; i < 3; ++i) {
        corners[i] = rotated(rockCorner(particle.seed, FACES[face * 3 + i]), axis, sine, cosine) * size;
    }
    float3 centre = bent(particle.position);
    float3 middle = (corners[0] + corners[1] + corners[2]) / 3;
    float3 normal = normalize(cross(corners[1] - corners[0], corners[2] - corners[0]));
    if (dot(normal, middle) < 0) normal = -normal;

    drawn.position = mul(viewProjection, float4(centre + corners[vertex % 3], 1));
    float4 color = coloured(index, age);
    color.rgb *= emitters[index].motion.w;
    // A face is lit as a whole, at its middle.
    float3 world = particle.position + middle;
    float3 toCamera = normalize(camera.xyz - world);
    if (emitters[index].look.x > 0) {
        float irradiance = sun.w * 0.65 * smoothstep(0.0, 0.11, sun.y);
        float3 light = 0;
        [branch] if (irradiance > 0) {
            light = irradiance * float3(1.0, 0.926, 0.82) * 0.35 * saturate(dot(normal, sun.xyz))
                  * visibility(world, sun.xyz) * cloudVisibility(world);
        }
        const float3 skyLight = float3(0.26, 0.30, 0.34), groundLight = float3(0.10, 0.09, 0.07);
        light += daylightFill() * lerp(groundLight, skyLight, 0.5 + 0.5 * normal.y);
        float3 lit = color.rgb * light;
        [branch] if (lightCount > 0) {
            lit += entityLights(world, normal, toCamera, color.rgb, 0, 0.9, 0.2, false, 0);
        }
        color.rgb = lit;
    }
    drawn.color = color;
    float3 direction = -toCamera;
    float3 horizon = horizonRadiance(direction);
    drawn.veil = aerialColor(camera.xyz, world, 0, horizon);
    drawn.through = aerialColor(camera.xyz, world, 1, horizon) - drawn.veil;
    return drawn;
}

Laid debris_ps(Drawn drawn) {
    Laid laid;
    laid.color = float4(drawn.through * drawn.color.rgb + drawn.veil, 1);
    laid.reactive = 0.9;
    return laid;
}

// --- Shadows: each particle seen from the Sun, into the map of their shadows. ---

struct Shading {
    float4 position : SV_Position;
    float2 uv : UV;
    nointerpolation float opacity : OPACITY;
    nointerpolation uint sprite : SPRITE;
};

// A quad that faces the Sun, for the particle `given.x + instance` of the emitter
// `given.y`, which is a rock if `given.z` is set.
Shading particle_shadow_vs(uint vertex : SV_VertexID, uint instance : SV_InstanceID) {
    Shading shading = (Shading)0;
    uint index = given.y;
    Particle particle = particles[given.x + instance];
    if (!(particle.age < particle.life)) return shading;
    float2 uv = float2(vertex >> 1, vertex & 1) * 2 - 1;
    float age = saturate(particle.age / particle.life);
    bool rock = given.z != 0;
    // A rock is about half as wide as its size.
    float half_size = (rock ? 0.25 : 0.5) * particle.size * grown(index, age);
    // The rows of an orthographic camera lie along its axes.
    float3 right = normalize(particleShadowProjection[0].xyz);
    float3 above = normalize(particleShadowProjection[1].xyz);
    float3 world = particle.position + (right * uv.x + above * uv.y) * half_size;
    shading.position = mul(particleShadowProjection, float4(world, 1));
    shading.uv = uv;
    shading.opacity = rock ? 1 : coloured(index, age).a;
    shading.sprite = rock ? SPRITE_DISC : emitters[index].kind.w;
    return shading;
}

// The blend multiplies the first channel by what the particle lets through, and keeps
// in the last the depth that is the nearest to the Sun.
float4 particle_shadow_ps(Shading shading) : SV_Target0 {
    float edge = saturate(1 - dot(shading.uv, shading.uv));
    float cover = edge * edge;
    if (shading.sprite == SPRITE_PUFF) cover = saturate(1.9 * cover);
    if (shading.sprite == SPRITE_DISC) cover = smoothstep(0.0, 0.35, edge);
    cover = saturate(cover * shading.opacity);
    // What covers nothing must not count as the nearest of those that cast.
    if (cover < 0.004) discard;
    return float4(1 - cover, 0, 0, shading.position.z);
}

float speckle(float2 place) {
    int2 cell = (int2)floor(place);
    float2 part = frac(place);
    part = part * part * (3 - 2 * part);
    float a = corner(int3(cell, 0)).x, b = corner(int3(cell + int2(1, 0), 0)).x;
    float c = corner(int3(cell + int2(0, 1), 0)).x, d = corner(int3(cell + int2(1, 1), 0)).x;
    return lerp(lerp(a, b, part.x), lerp(c, d, part.x), part.y);
}

Laid particle_ps(Drawn drawn) {
    float3 color = drawn.color.rgb;
    float alpha;
    if (drawn.mode.z != 0) {
        float2 cell = float2(drawn.mode.w % drawn.grid.x, drawn.mode.w / drawn.grid.x);
        float2 uv = (cell + drawn.uv * float2(0.5, -0.5) + 0.5) / drawn.grid;
        float4 texel = pictures[NonUniformResourceIndex(drawn.mode.z - 1)].Sample(pictureSampler, uv);
        color *= texel.rgb;
        alpha = texel.a;
    } else {
        float edge = saturate(1 - dot(drawn.uv, drawn.uv));
        if (drawn.mode.x == SPRITE_SOFT) {
            alpha = edge * edge;
        } else if (drawn.mode.x == SPRITE_PUFF) {
            float2 place = drawn.uv * 2.2 + drawn.seed;
            float broken = 0.65 * speckle(place) + 0.35 * speckle(place * 2.3);
            alpha = saturate(edge * edge * (1.25 + 1.4 * broken));
        } else {
            alpha = smoothstep(0.0, 0.35, edge);
        }
    }
    alpha *= drawn.color.a;
    // Where a particle meets what is behind it, or the camera, it fades instead of being
    // cut. The sky has no depth.
    float behind = sceneDepth.Load(int3(drawn.position.xy, 0));
    if (behind > 0) {
        float room = depthProjection.y / (behind + depthProjection.x) - drawn.depth;
        alpha *= saturate(room / drawn.soft);
    }
    alpha *= saturate((drawn.depth - 0.15) / 0.5);

    bool additive = drawn.mode.y != 0;
    Laid laid;
    // Premultiplied: what adds its light covers nothing of what is behind. The air's own
    // light is already in what is behind, so only what covers brings it again.
    float3 seen = drawn.through * color + (additive ? 0 : drawn.veil);
    laid.color = float4(seen * alpha, additive ? 0 : alpha);
    laid.reactive = min(alpha, 0.9);
    return laid;
}
