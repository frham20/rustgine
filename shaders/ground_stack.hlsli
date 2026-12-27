// Where each layer of the ground lies: the rules of the stack, the same for every
// layer, then the paint over them.
#pragma once
#include "ground_paint.hlsli"

// What the rules know of a place of the ground.
struct GroundPlace {
    float altitude;  // Above the water, in metres,
    float slope;     // in degrees.
};

GroundPlace groundPlace(float3 world, float3 n, float4 land) {
    GroundPlace place;
    float slope = length(n.xz);
    // The banks of the rivers and of the lakes count as at the water.
    float altitude = world.y - lakeLevel;
    place.altitude = min(altitude, altitude * (1 - smoothstep(0.04, 0.5, land.a)));
    place.slope = degrees(asin(min(slope, 1)));
    return place;
}

// `band` is where the layer comes, then where it goes.
float bandWeight(float value, float4 band) {
    return smoothstep(band.x, band.y, value) * (1 - smoothstep(band.z, band.w, value));
}

// The share of what is above the layers under it that the rules give to a layer.
float ruleWeight(uint slot, GroundPlace place) {
    float weight = layerData(slot, 4).x;
    [branch] if (weight <= 0) return 0;
    return weight * bandWeight(place.altitude, layerData(slot, 2))
                  * bandWeight(place.slope, layerData(slot, 3));
}

// The share of each layer, by slot, at a place. They add up to 1.
void groundShares(GroundPlace place, GroundPaint paint, out float shares[GROUND_LAYERS]) {
    [unroll] for (uint slot = 0; slot < GROUND_LAYERS; ++slot) shares[slot] = 0;
    float left = 1 - paint.coverage;
    // From the top of the stack down: the layer at the bottom takes all that is left.
    [loop] for (uint above = groundCount; above > 0; --above) {
        uint at = above - 1;
        uint slot = groundOrder[at / 4][at % 4];
        float weight = at == 0 ? 1 : ruleWeight(slot, place);
        shares[slot] = left * weight;
        left *= 1 - weight;
    }
    [unroll] for (uint k = 0; k < 4; ++k) shares[paint.slots[k]] += paint.weights[k];
}

// How much of the ground has grass, thinned across mixed ground.
float grassShare(float shares[GROUND_LAYERS]) {
    float share = 0;
    [unroll] for (uint slot = 0; slot < GROUND_LAYERS; ++slot) {
        if (layerGrass(slot)) share += shares[slot];
    }
    return smoothstep(0.22, 0.82, share);
}
