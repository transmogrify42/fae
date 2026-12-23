#version 300 es
// Copies a picture. Each pixel of the result is blue, green, red and an unused byte.
precision highp float;
precision highp int;

uniform highp sampler2D picture;
out vec4 result;

void main() {
    result = vec4(texelFetch(picture, ivec2(gl_FragCoord.xy), 0).bgr, 1.0);
}
