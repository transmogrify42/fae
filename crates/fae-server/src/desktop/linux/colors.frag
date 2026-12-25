#version 300 es
// The same as light.frag for the colors, with U and V in one pixel.
precision highp float;
precision highp int;

uniform highp sampler2D planes;
uniform ivec2 size;
out vec4 result;

void main() {
    ivec2 place = min(ivec2(gl_FragCoord.xy), size / 2 - 1);
    ivec2 first = ivec2(place.x * 2, size.y + place.y);
    float u = texelFetch(planes, first, 0).r;
    float v = texelFetch(planes, first + ivec2(1, 0), 0).r;
    result = vec4(u, v, 0.0, 1.0);
}
