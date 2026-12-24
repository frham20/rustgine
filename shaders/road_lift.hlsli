// The ground of the distance is simplified and can stand over the deck of a road, or leave it
// in the air. What lies on a road is lifted over it a whole section at a time, so that it
// never leans.
#pragma once
#include "terrain_surface.hlsli"

// How far over the drawn ground a lifted deck is. Under the exact ground there is at least
// `CLEAR_M` of carve.rs, which is more, so nothing is lifted there.
static const float OVER_GROUND = 0.04;

// Whether the ground is drawn from all its samples up to `reach` metres around a place.
bool groundIsExact(float2 xz, float reach) {
    float away = max(distance(xz, camera.xz), terrainLod.y) + reach + 2 * terrainParams.x;
    return away < MORPH_START * levelReach(0);
}

// The least height that brings a level line over the ground: that of a deck from its middle to
// `across` on each side.
float deckLift(float3 middle, float2 across) {
    if (groundIsExact(middle.xz, length(across))) return 0;
    float ground = -1e9;
    for (int i = -2; i <= 2; ++i) ground = max(ground, groundHeight(middle.xz + 0.5 * i * across));
    return max(0, ground + OVER_GROUND - middle.y);
}
