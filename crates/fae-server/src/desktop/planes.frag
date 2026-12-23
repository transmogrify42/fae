#version 300 es
// Turns a picture into BT.709 color with limited range, as one byte per pixel of the
// result: first a Y for each pixel, and below that a U and a V for every four pixels.
precision highp float;
precision highp int;

uniform highp sampler2D picture;
uniform ivec2 size;
out vec4 result;

float light(vec3 color) {
    return dot(color, vec3(0.2126, 0.7152, 0.0722));
}

vec3 at(ivec2 place) {
    return texelFetch(picture, place, 0).rgb;
}

void main() {
    ivec2 place = ivec2(gl_FragCoord.xy);
    float value;
    if (place.y < size.y) {
        value = 16.0 + 219.0 * light(at(place));
    } else {
        ivec2 first = ivec2(place.x / 2 * 2, (place.y - size.y) * 2);
        vec3 color = at(first) + at(first + ivec2(1, 0)) + at(first + ivec2(0, 1))
            + at(first + ivec2(1, 1));
        color /= 4.0;
        float difference = place.x % 2 == 0
            ? (color.b - light(color)) / 1.8556
            : (color.r - light(color)) / 1.5748;
        value = 128.0 + 224.0 * difference;
    }
    result = vec4(value / 255.0);
}
