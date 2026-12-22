// The normal of the picture, in the basis that the texture coordinates give on the
// screen: a model has no tangents. The coordinates run down the picture, its green up.
float3 bumped(float3 n, float3 toSurface, float2 uv, float3 texel) {
    float3 px = ddx(toSurface), py = ddy(toSurface);
    float2 ux = ddx(uv), uy = ddy(uv);
    float3 acrossY = cross(py, n), acrossX = cross(n, px);
    float side = dot(px, acrossY) < 0 ? -1 : 1;
    float3 tangent = side * (acrossY * ux.x + acrossX * uy.x);
    float3 bitangent = -side * (acrossY * ux.y + acrossX * uy.y);
    float largest = max(dot(tangent, tangent), dot(bitangent, bitangent));
    // Coordinates that do not move give no basis.
    if (largest < 1e-30) return n;
    float3 bump = texel * 2 - 1;
    return normalize((bump.x * tangent + bump.y * bitangent) * rsqrt(largest) + bump.z * n);
}
