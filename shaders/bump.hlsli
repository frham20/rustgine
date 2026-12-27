// The normal of the inside of a surface with two sides: only what it has along the face
// turns round, so that leaves whose normals follow the crown keep the light from above.
float3 inside(float3 n, float3 toSurface) {
    float3 face = cross(ddx(toSurface), ddy(toSurface));
    float size = dot(face, face);
    return size > 1e-30 ? n - face * (2 * dot(n, face) / size) : -n;
}

// The normal of the picture, in the basis that the texture coordinates give on the
// screen: a model has no tangents. The coordinates run down the picture, its green up.
// Its blue is not read: a normal texture of two channels (BC5) has none.
float3 bumped(float3 n, float3 toSurface, float2 uv, float3 texel, float strength) {
    float3 px = ddx(toSurface), py = ddy(toSurface);
    float2 ux = ddx(uv), uy = ddy(uv);
    float3 acrossY = cross(py, n), acrossX = cross(n, px);
    float side = dot(px, acrossY) < 0 ? -1 : 1;
    float3 tangent = side * (acrossY * ux.x + acrossX * uy.x);
    float3 bitangent = -side * (acrossY * ux.y + acrossX * uy.y);
    float largest = max(dot(tangent, tangent), dot(bitangent, bitangent));
    // Coordinates that do not move give no basis.
    if (largest < 1e-30) return n;
    float3 bump = float3(texel.rg * 2 - 1, 0);
    bump.z = sqrt(saturate(1 - dot(bump.xy, bump.xy)));
    bump.xy *= strength;
    return normalize((bump.x * tangent + bump.y * bitangent) * rsqrt(largest) + bump.z * n);
}
