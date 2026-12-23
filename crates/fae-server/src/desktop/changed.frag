#version 300 es
// Compares a picture with the last one. Each pixel of the result stands for a block of 16 by
// 16 pixels, and is white if any of them differs.
precision highp float;
precision highp int;

uniform highp sampler2D picture;
// Made by stored.frag.
uniform highp sampler2D last;
uniform ivec2 size;
out vec4 result;

void main() {
    ivec2 first = ivec2(gl_FragCoord.xy) * 16;
    ivec2 end = min(first + 16, size);
    result = vec4(0.0);
    for (int y = first.y; y < end.y; y++) {
        for (int x = first.x; x < end.x; x++) {
            ivec2 place = ivec2(x, y);
            if (texelFetch(picture, place, 0).rgb != texelFetch(last, place, 0).bgr) {
                result = vec4(1.0);
                return;
            }
        }
    }
}
