#version 300 es
// Copies a picture to a texture that knows the order of its colors.
precision highp float;
precision highp int;

uniform highp sampler2D picture;
out vec4 result;

void main() {
    result = vec4(texelFetch(picture, ivec2(gl_FragCoord.xy), 0).rgb, 1.0);
}
