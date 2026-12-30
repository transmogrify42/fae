// Makes the desktop's picture, in its own size, from its two videos and the original pixels.
// The page's painter.ts does the same.

@group(0) @binding(0) var luma: texture_2d<f32>;
@group(0) @binding(1) var blue: texture_2d<f32>;
@group(0) @binding(2) var red: texture_2d<f32>;
// The second video, or smaller than the picture if there is none. The schema says what it has
// where, under Picture.color.
@group(0) @binding(3) var places: texture_2d<f32>;
@group(0) @binding(4) var blue_diagonal: texture_2d<f32>;
@group(0) @binding(5) var red_diagonal: texture_2d<f32>;
// The original pixels, or 0 where there are none.
@group(0) @binding(6) var exact: texture_2d<f32>;
// 1 for each block whose second video is out of date.
@group(0) @binding(7) var coarse: texture_2d<u32>;
// Not 0 for each of the two videos that has blue and red together, as GPUs decode them. Both are the
// same texture then.
@group(0) @binding(8) var<uniform> pairs: vec2u;

@vertex
fn corner(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let place = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(place.x * 2.0 - 1.0, 1.0 - place.y * 2.0, 0.0, 1.0);
}

fn value(plane: texture_2d<f32>, at: vec2u) -> f32 {
    return round(textureLoad(plane, at, 0).r * 255.0);
}

fn red_value(plane: texture_2d<f32>, at: vec2u, is_pair: u32) -> f32 {
    let both = textureLoad(plane, at, 0).rg;
    return round(select(both.r, both.g, is_pair != 0u) * 255.0);
}

// Blue and red where four pixels share them, blended with those next to them in the same row of
// blocks. A repeated value makes steps of two pixels.
fn blended(at: vec2u) -> vec2f {
    let near = vec2i(at / 2u);
    let last = vec2i(textureDimensions(blue)) - 1;
    let first = vec2i(0, near.y / 8 * 8);
    let far = clamp(near + 2 * vec2i(at & vec2u(1u)) - 1, first, vec2i(last.x, min(first.y + 7, last.y)));
    let sum = 9.0 * pair_at(near.x, near.y) + 3.0 * pair_at(far.x, near.y)
        + 3.0 * pair_at(near.x, far.y) + pair_at(far.x, far.y);
    // Without a GPU, it is a whole number too.
    return floor((sum + 8.0) / 16.0);
}

fn pair_at(x: i32, y: i32) -> vec2f {
    let place = vec2u(vec2i(x, y));
    return vec2f(value(blue, place), red_value(red, place, pairs.x));
}

@fragment
fn color(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let at = vec2u(position.xy);
    let original = textureLoad(exact, at, 0);
    if original.a == 1.0 {
        return original;
    }
    let size = textureDimensions(luma);
    let pair = at / 2u;
    var uv: vec2f;
    if all(textureDimensions(blue) == size) {
        uv = pair_at(i32(at.x), i32(at.y));
    } else if all(textureDimensions(places) == size) && textureLoad(coarse, at / 16u, 0).r == 0u {
        uv = pair_at(i32(pair.x), i32(pair.y));
        let half = size / 2u;
        let right = pair + vec2u(half.x, 0u);
        let below = vec2u(0u, half.y);
        let across = vec2f(value(places, pair), value(places, right)) - 128.0;
        let down = vec2f(value(places, pair + below), value(places, right + below)) - 128.0;
        let diagonal = vec2f(value(blue_diagonal, pair), red_value(red_diagonal, pair, pairs.y)) - 128.0;
        let side = 1.0 - 2.0 * vec2f(at & vec2u(1u));
        uv += side.x * across + side.y * down + side.x * side.y * diagonal;
        uv = clamp(uv, vec2f(), vec2f(255.0));
    } else {
        uv = blended(at);
    }
    // From BT.709 with limited range to red, green and blue.
    let y = (value(luma, at) - 16.0) / 219.0;
    uv = (uv - 128.0) / 224.0;
    let video = vec3f(y + 1.5748 * uv.y, y - 0.1873 * uv.x - 0.4681 * uv.y, y + 1.8556 * uv.x);
    return vec4f(video, 1.0);
}
