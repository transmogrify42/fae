// Draws the desktop's picture over the whole viewport.

@group(0) @binding(0) var smoothly: sampler;
@group(0) @binding(1) var picture: texture_2d<f32>;
// Which part of the picture shows: its left upper corner and its size, all from 0 to 1.
@group(0) @binding(2) var<uniform> part: vec4f;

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

@fragment
fn color(at: Corner) -> @location(0) vec4f {
    return vec4f(textureSample(picture, smoothly, at.place).rgb, 1.0);
}
