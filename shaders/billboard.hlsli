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

struct Billboard {
    float3 position;
    float2 uv;
    // Round, as that of the thing whose picture it wears would be.
    float3 normal;
};

// How far the round normal leans to the viewer: a solid thing shows the sides that face whoever
// looks at it, while through the foliage of a conifer the whole crown is seen.
static const float BILLBOARD_SOLID = 0.5;
static const float BILLBOARD_FOLIAGE = 0.25;

// The corner of a billboard that is looked at along `toViewer`, which need not be of
// length one. `lean` is one of the two above.
Billboard billboard(float3 position, float3 frame, float2 corner, float3 toViewer, float lean) {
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
    float3 toward = float3(c * side.x, s, c * side.y);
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
    o.normal = normalize(right * (across * 0.6) + float3(0, 0.6, 0) + toward * lean);
    return o;
}
