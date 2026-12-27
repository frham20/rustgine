// Where each layer of the ground lies: the rules of the stack, the same for every
// layer, then the paint over them.
#pragma once
#include "ground_paint.hlsli"

// What the rules know of a place of the ground.
struct GroundPlace {
    float2 xz;
    float footprint; // Metres to a pixel.
    float altitude;  // Above the water, in metres,
    float slope;     // in degrees,
    float moisture;  // from 0, dry, to 1,
    float relief;    // from 0, a crest or open ground, over hollows to 1, the foot of a cliff.
};

GroundPlace groundPlace(float3 world, float3 n, float4 land, float footprint) {
    GroundPlace place;
    place.xz = world.xz;
    place.footprint = footprint;
    float slope = length(n.xz);
    float upland = smoothstep(lakeLevel + 280, lakeLevel + 650, world.y);
    // Long-term exposure, independently of the current hour.
    float aspect = dot(n.xz, normalize(float2(-0.67, 0.50)));
    float drainage = filteredMottling(world.xz * 0.012, footprint * 0.012);
    place.moisture = saturate(0.72 * (1 - upland)
        + 0.24 * (1 - saturate(2.5 * slope * lerp(0.55, 0.92, upland)))
        + 0.42 * (drainage - 0.5) - 0.20 * aspect);
    // The banks of the rivers and of the lakes count as at the water.
    float altitude = world.y - lakeLevel;
    place.altitude = min(altitude, altitude * (1 - smoothstep(0.04, 0.5, land.a)));
    place.slope = degrees(asin(min(slope, 1)));
    place.relief = max(0.7 * land.r, land.g);
    return place;
}

// `band` is where the layer comes, then where it goes.
float bandWeight(float value, float4 band) {
    return smoothstep(band.x, band.y, value) * (1 - smoothstep(band.z, band.w, value));
}

// The share of what is above the layers under it that the rules give to a layer.
float ruleWeight(uint slot, GroundPlace place) {
    float4 look = layerData(slot, 6); // Amount, patches per metre, their strength.
    float weight = look.x;
    [branch] if (weight <= 0) return 0;
    weight *= bandWeight(place.altitude, layerData(slot, 2))
            * bandWeight(place.slope, layerData(slot, 3))
            * bandWeight(place.moisture, layerData(slot, 4))
            * bandWeight(place.relief, layerData(slot, 5));
    [branch] if (weight <= 0 || look.z <= 0) return weight;
    float patches = filteredMottling(place.xz * look.y + float2(17, 83) * (slot + 1),
                                     place.footprint * look.y);
    return weight * lerp(1, smoothstep(0.35, 0.65, patches), look.z);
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
