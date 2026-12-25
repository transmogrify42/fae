#version 300 es
// Copies the light of each pixel from planes.frag to an encoder. Its picture may be a bit
// larger, and gets the last pixels there again.
precision highp float;
precision highp int;

uniform highp sampler2D planes;
uniform ivec2 size;
out vec4 result;

void main() {
    ivec2 place = min(ivec2(gl_FragCoord.xy), size - 1);
    result = vec4(texelFetch(planes, place, 0).r);
}
