// What the roads cover, as `src/roads/cover.rs` sorts it by square of the map plane.

struct RoadPiece {
    float2 from;
    float2 to;
    float2 corner; // The third corner of a triangle, or `from` again for a road.
    float2 halves;
    float2 heights;
    float shoulder;
};

StructuredBuffer<uint> roadTiles : register(t5);
StructuredBuffer<RoadPiece> roadPieces : register(t6);

// Whether a road, with its shoulders, is less than `reach` metres from `xz`.
bool roadIsNear(float2 xz, float reach) {
    float2 origin = float2(asfloat(roadTiles[0]), asfloat(roadTiles[1]));
    float tile = asfloat(roadTiles[2]);
    int2 tiles = int2(roadTiles[3], roadTiles[4]);
    if (tiles.x == 0) return false;
    int2 low = max(int2(floor((xz - reach - origin) / tile)), 0);
    int2 high = min(int2(floor((xz + reach - origin) / tile)), tiles - 1);
    for (int z = low.y; z <= high.y; ++z) {
        for (int x = low.x; x <= high.x; ++x) {
            uint start = 5 + z * tiles.x + x;
            uint end = roadTiles[start + 1];
            for (uint i = roadTiles[start]; i < end; ++i) {
                RoadPiece piece = roadPieces[i];
                float2 along = piece.to - piece.from;
                float span = max(length(along), 1e-4);
                along /= span;
                float2 offset = xz - piece.from;
                float s = dot(offset, along);
                float aside = abs(offset.x * along.y - offset.y * along.x)
                    - lerp(piece.halves.x, piece.halves.y, saturate(s / span));
                float beyond = max(-s, s - span) - 1.0;
                if (max(aside, beyond) - piece.shoulder < reach) return true;
                if (any(piece.corner != piece.from)) {
                    float2 a = piece.from, b = piece.to, c = piece.corner;
                    float3 sides = float3((b.x - a.x) * (xz.y - a.y) - (b.y - a.y) * (xz.x - a.x),
                                          (c.x - b.x) * (xz.y - b.y) - (c.y - b.y) * (xz.x - b.x),
                                          (a.x - c.x) * (xz.y - c.y) - (a.y - c.y) * (xz.x - c.x));
                    if (all(sides >= 0) || all(sides <= 0)) return true;
                }
            }
        }
    }
    return false;
}
