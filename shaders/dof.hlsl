// Depth of field: what the lens does not focus on spreads into the shape of its
// aperture. The circle of confusion of each pixel comes from its depth, the picture
// is halved with it, gathered over a disk, smoothed and laid back over the scene.
cbuffer Dof : register(b0) {
    float2 sceneSize;   // Of the picture, in pixels.
    float2 depthSize;   // Of the depth and of the water.
    float nearPlane;    // Metres; the depth is this over the distance along the view.
    float focus;        // One over the distance of focus, negative to take `focusKept`.
    float sharpZone;    // The share of the distance of focus that stays sharp.
    float maxRadius;    // Of the blur, in pixels of the picture.
    float blades;       // Straight edges of the aperture, zero for a disk.
    float rotation;     // Of the blades, in radians.
    uint rings;         // Of samples around the middle one.
    uint water;         // One when the water surface of this frame was drawn.
    float adapt;        // The share of the way to the new focus that this frame goes.
    float2 jitter;      // The shift of the depth and of the water, in their pixels.
};

Texture2D<float4> sceneColor : register(t0);
Texture2D<float> sceneDepth : register(t1);
Texture2D<float4> waterSurface : register(t2); // The distance of the water in z, or zero.
Texture2D<float> focusKept : register(t3);     // One over the distance of the autofocus.
Texture2D<float4> halfSize : register(t4);     // Colour, then a circle of confusion or a cover.
SamplerState linearSampler : register(s0);

static const float TWO_PI = 6.28318530718;
// The width in pixels of the picture over which a sample comes into a disk.
static const float EDGE = 4.0;

// One over the distance along the view of what a pixel of the picture shows, zero
// for the sky. The water hides its bed without writing the depth.
float closeness(float2 pixel) {
    // An upscaled scene is shifted a little at each frame: its depth is read where it
    // was drawn, so that the circles of confusion do not shake.
    int3 at = int3(clamp(pixel * depthSize / sceneSize + jitter, 0, depthSize - 1), 0);
    float inverse = sceneDepth.Load(at) / nearPlane;
    [branch] if (water != 0) {
        float surface = waterSurface.Load(at).z;
        if (surface > 0) inverse = max(inverse, 1 / surface);
    }
    return inverse;
}

float focusCloseness() { return focus >= 0 ? focus : focusKept.Load(int3(0, 0, 0)); }

// The radius of the blur in pixels of the picture, negative in front of the focus.
// It follows a thin lens: nothing at the focus, the whole radius far behind.
float confusion(float inverse, float focused) {
    float behind = 1 - inverse / max(focused, 1e-6);
    float amount = saturate((abs(behind) - sharpZone) / max(1 - sharpZone, 0.01));
    return sign(behind) * amount * maxRadius;
}

// The focus that the autofocus goes to: the median of nine places around the middle
// of the picture, so that one blade of grass does not take it. The sky keeps the last.
float4 dof_focus_ps() : SV_Target {
    float found[9];
    [unroll] for (int i = 0; i < 9; ++i) {
        float2 aside = float2(i % 3 - 1, i / 3 - 1) * 0.012 * sceneSize.y;
        found[i] = closeness(0.5 * sceneSize + aside);
    }
    float median = 0;
    [unroll] for (int one = 0; one < 9; ++one) {
        int less = 0, same = 0;
        [unroll] for (int j = 0; j < 9; ++j) {
            less += found[j] < found[one];
            same += found[j] == found[one];
        }
        if (less <= 4 && less + same > 4) median = found[one];
    }
    return float4(median, 0, 0, median > 0 ? adapt : 0);
}

// The picture at half its size, with the circle of confusion of the four pixels
// that lies farthest from zero. The colour leans on the pixels that are blurred.
float4 dof_prefilter_ps(float4 position : SV_Position) : SV_Target {
    float focused = focusCloseness();
    float2 first = floor(position.xy) * 2;
    float3 sum = 0;
    float weights = 0, least = maxRadius, most = -maxRadius;
    [unroll] for (int i = 0; i < 4; ++i) {
        float2 pixel = min(first + float2(i & 1, i >> 1), sceneSize - 1);
        float radius = confusion(closeness(pixel + 0.5), focused);
        float weight = abs(radius) + 0.01;
        // Bright points are kept bright: they are what draws the shape of the aperture.
        sum += min(sceneColor.Load(int3(pixel, 0)).rgb, 500.0) * weight;
        weights += weight;
        least = min(least, radius);
        most = max(most, radius);
    }
    return float4(sum / weights, most >= -least ? most : least);
}

float2 halfUv(float2 position) {
    float width, height;
    halfSize.GetDimensions(width, height);
    return position / float2(width, height);
}

// Each pixel takes from the disk around it the samples whose own disk reaches it,
// behind the focus and in front of it apart: what is in front may spill over what
// is sharp, what is behind may not.
float4 dof_gather_ps(float4 position : SV_Position) : SV_Target {
    float width, height;
    halfSize.GetDimensions(width, height);
    float2 uv = position.xy / float2(width, height);
    float2 perPixel = 0.5 / float2(width, height); // Of the picture, in `uv`.
    float4 centre = halfSize.SampleLevel(linearSampler, uv, 0);
    float4 behind = 0, front = 0;
    uint taken = 0;
    [loop] for (uint ring = 0; ring <= rings; ++ring) {
        uint count = max(7 * ring, 1);
        [loop] for (uint i = 0; i < count; ++i) {
            float angle = TWO_PI * (i + 0.5 * (ring & 1)) / count;
            // The sample lies `radius` away on a disk. The blades pull the edge of the
            // disk in between their corners, and the sample with it, so that the same
            // radius reaches the edge of the shape.
            float radius = maxRadius * ring / rings;
            float pulled = 1;
            if (blades > 0) {
                float side = TWO_PI / blades;
                float turned = angle - rotation + 4 * TWO_PI;
                pulled = cos(0.5 * side) / cos(turned - side * floor(turned / side) - 0.5 * side);
            }
            float2 offset;
            sincos(angle, offset.y, offset.x);
            offset *= radius * pulled;
            float4 other = halfSize.SampleLevel(linearSampler, uv + offset * perPixel, 0);
            float back = max(min(centre.a, other.a), 0);
            float backWeight = saturate((back - radius + EDGE) / EDGE);
            float frontWeight = saturate((-other.a - radius + EDGE) / EDGE) * step(1, -other.a);
            behind += float4(other.rgb, 1) * backWeight;
            front += float4(other.rgb, 1) * frontWeight;
            ++taken;
        }
    }
    float3 far = behind.rgb / (behind.a + (behind.a == 0));
    float3 near = front.rgb / (front.a + (front.a == 0));
    // The share of the pixel that what is in front covers.
    float cover = saturate(front.a * 3.14159265 / taken);
    return float4(lerp(far, near, cover), cover);
}

// A small tent over the gathered picture hides the rings of the samples.
float4 dof_tent_ps(float4 position : SV_Position) : SV_Target {
    float width, height;
    halfSize.GetDimensions(width, height);
    float2 texel = 1 / float2(width, height);
    float2 uv = position.xy * texel;
    return (halfSize.SampleLevel(linearSampler, uv + texel * float2(-0.5, -0.5), 0)
          + halfSize.SampleLevel(linearSampler, uv + texel * float2(0.5, -0.5), 0)
          + halfSize.SampleLevel(linearSampler, uv + texel * float2(-0.5, 0.5), 0)
          + halfSize.SampleLevel(linearSampler, uv + texel * float2(0.5, 0.5), 0)) / 4;
}

// Laid over the scene by its alpha, at the full size: the pixels in focus keep all
// of their detail.
float4 dof_composite_ps(float4 position : SV_Position) : SV_Target {
    float far = smoothstep(1, 3, confusion(closeness(position.xy), focusCloseness()));
    float4 blurred = halfSize.SampleLevel(linearSampler, halfUv(position.xy * 0.5), 0);
    float alpha = far + blurred.a - far * blurred.a;
    if (alpha <= 0) discard;
    return float4(blurred.rgb, alpha);
}
