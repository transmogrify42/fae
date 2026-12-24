// Draws the desktop's picture over the whole viewport.

@group(0) @binding(0) var smoothly: sampler;
@group(0) @binding(1) var luma: texture_2d<f32>;
@group(0) @binding(2) var blue: texture_2d<f32>;
@group(0) @binding(3) var red: texture_2d<f32>;
// The original pixels, or 0 where there are none.
@group(0) @binding(4) var exact: texture_2d<f32>;
// Which part of the picture shows: its left upper corner and its size, all from 0 to 1.
@group(0) @binding(5) var<uniform> part: vec4f;

struct Corner {
    @builtin(position) position: vec4f,
    @location(0) place: vec2f,
}

// One triangle that is large enough to cover everything.
@vertex
fn corner(@builtin(vertex_index) index: u32) -> Corner {
    let place = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    let there = part.xy + place * part.zw;
    return Corner(vec4f(place.x * 2.0 - 1.0, 1.0 - place.y * 2.0, 0.0, 1.0), there);
}

// From BT.709 with limited range to red, green and blue.
@fragment
fn color(at: Corner) -> @location(0) vec4f {
    let y = (textureSample(luma, smoothly, at.place).r - 16.0 / 255.0) * 255.0 / 219.0;
    let u = (textureSample(blue, smoothly, at.place).r - 128.0 / 255.0) * 255.0 / 224.0;
    let v = (textureSample(red, smoothly, at.place).r - 128.0 / 255.0) * 255.0 / 224.0;
    let video = vec3f(y + 1.5748 * v, y - 0.1873 * u - 0.4681 * v, y + 1.8556 * u);
    let original = textureSample(exact, smoothly, at.place);
    return vec4f(clamp(video, vec3f(), vec3f(1.0)) * (1.0 - original.a) + original.rgb, 1.0);
}
