#pragma once

// The billboard of a model: one quad turned to whoever looks at it, which wears the
// view of the model that is nearest to theirs, out of an atlas of views. Everything is
// in the space of the model.
//
// As `src/models/impostor.rs`, which draws the atlas: a column is a side of the model,
// from +z toward +x, and a row a height, from level to straight above.
static const float BILLBOARD_AROUND = 16;
static const float BILLBOARD_UP = 4;
static const float2 BILLBOARD_CELL = float2(128, 256);
static const float BILLBOARD_MARGIN = 3;

// A corner of the quad of a billboard level holds: its place at a side of the axis, at
// the bottom or the top of the frame; which corner it is, (0, 0) at the top left; and in
// place of a normal the radius, the bottom and the top of the upright cylinder that the
// views frame.

// The point that the views look at, the middle of the cylinder.
float3 billboardMiddle(float3 position, float3 frame, float2 corner) {
    return float3(position.x - (corner.x * 2 - 1) * frame.x, (frame.y + frame.z) * 0.5, position.z);
}

// The quad that casts the shadow of a billboard cuts across the quad that the camera sees. A
// point of the latter, `fromMiddle` of the middle of the model, looks for its shadow this far
// toward the Sun (behind, if negative): on a plane that faces the Sun just in front of the
// middle, where its own shadow does not reach, and which is the same from wherever the camera
// looks. `toSun` is of length one. A shadow quad that stands in front of the middle adds how far.
float billboardLift(float3 fromMiddle, float3 toSun) {
    return 0.5 - dot(fromMiddle, toSun);
}

// The atlas has three pictures: the colours, how each texel takes the light, and its sides.
// This is the normal that a texel of the second holds, in the space of the model; its alpha is the
// share of the light from above that reaches there through the rest of the model.
float3 billboardNormal(float3 texel) {
    // Those of a smaller picture may add up to nothing.
    return normalize(texel * 2 - 1 + float3(0, 1e-3, 0));
}

// The share of the Sun that reaches a texel through the rest of the model: `sides` holds it for
// a Sun toward +x, +z, -x and -z of the model, and `sky` (the alpha of the light) over the whole
// sky, which a Sun high above comes to. `toSun` is in the space of the model, of length one.
float billboardSunShare(float4 sides, float sky, float3 toSun) {
    float2 level = toSun.xz / max(length(toSun.xz), 1e-6);
    float4 weights = max(float4(level, -level), 0);
    return lerp(dot(sides, weights * weights), sky, smoothstep(0.7, 0.98, toSun.y));
}

// What the Sun on a billboard is scaled by: from the share that reaches a texel, and the share
// that leaves it as it is, for what takes no shade of its own.
static const float BILLBOARD_SHADED = 0.45;
static const float BILLBOARD_LIT = 1.2;
static const float BILLBOARD_EVEN = (1 - BILLBOARD_SHADED) / (BILLBOARD_LIT - BILLBOARD_SHADED);
float billboardSunFactor(float share) { return lerp(BILLBOARD_SHADED, BILLBOARD_LIT, share); }
// What the colour of a texel that no light from above reaches is dimmed to.
static const float BILLBOARD_OCCLUDED = 0.8;

struct Billboard {
    float3 position;
    float2 uv;
};

// The corner of a billboard that is looked at along `toViewer`, which need not be of
// length one.
Billboard billboard(float3 position, float3 frame, float2 corner, float3 toViewer) {
    float radius = frame.x, bottom = frame.y, top = frame.z;
    float3 middle = billboardMiddle(position, frame, corner);
    float level = length(toViewer.xz);
    float2 side = level > 1e-6 ? toViewer.xz / level : float2(0, 1);
    // Seen from below, a model wears its level view.
    float elevation = clamp(atan2(toViewer.y, level), 0, 1.5707963);
    float s, c;
    sincos(elevation, s, c);
    float3 right = float3(side.y, 0, -side.x);
    float3 up = float3(-s * side.x, c, -s * side.y);
    // How low and how high the cylinder reaches up the picture, from the foot of its axis.
    float low = bottom * c - radius * s;
    float high = top * c + radius * s;
    float across = corner.x * 2 - 1;
    float along = lerp(high, low, corner.y);
    Billboard o;
    o.position = middle + right * (across * radius) + up * (along - middle.y * c);
    float column = round(atan2(side.x, side.y) / 6.2831853 * BILLBOARD_AROUND);
    column = fmod(column + BILLBOARD_AROUND, BILLBOARD_AROUND);
    float row = round(elevation / 1.5707963 * (BILLBOARD_UP - 1));
    float2 cell = (BILLBOARD_MARGIN + corner * (BILLBOARD_CELL - 2 * BILLBOARD_MARGIN)) / BILLBOARD_CELL;
    o.uv = (float2(column, row) + cell) / float2(BILLBOARD_AROUND, BILLBOARD_UP);
    return o;
}
