// Frosted glass: the desktop's picture behind it, blurred, with a tint over that.

@group(0) @binding(0) var smoothly: sampler;
@group(0) @binding(1) var behind: texture_2d<f32>;

struct Corner {
    @builtin(position) position: vec4f,
    @location(0) place: vec2f,
}

// One triangle that is large enough to cover everything.
fn everywhere(index: u32) -> Corner {
    let place = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return Corner(vec4f(place.x * 2.0 - 1.0, 1.0 - place.y * 2.0, 0.0, 1.0), place);
}

struct Blur {
    // From one pixel to the next, either across or down.
    step: vec2f,
    // How far it goes, in pixels. Zero only makes the picture smaller.
    deviation: f32,
}

@group(0) @binding(2) var<uniform> blur: Blur;

@vertex
fn blur_corner(@builtin(vertex_index) index: u32) -> Corner {
    return everywhere(index);
}

@fragment
fn blur_color(at: Corner) -> @location(0) vec4f {
    if blur.deviation == 0.0 {
        return textureSampleLevel(behind, smoothly, at.place, 0.0);
    }
    var sum = vec3f(0.0);
    var weights = 0.0;
    let most = i32(ceil(blur.deviation * 3.0));
    for (var far = -most; far <= most; far++) {
        let share = f32(far) / blur.deviation;
        let weight = exp(-0.5 * share * share);
        let place = at.place + f32(far) * blur.step;
        sum += weight * textureSampleLevel(behind, smoothly, place, 0.0).rgb;
        weights += weight;
    }
    return vec4f(sum / weights, 1.0);
}

struct Pane {
    // The left upper corner and the size, in pixels of the window.
    area: vec4f,
    tint: vec4f,
    window: vec2f,
    radius: f32,
    // How far the shadow around it goes, and how dark it is.
    shadow: f32,
    darkness: f32,
}

@group(0) @binding(2) var<uniform> pane: Pane;

@vertex
fn pane_corner(@builtin(vertex_index) index: u32) -> Corner {
    return everywhere(index);
}

@fragment
fn pane_color(at: Corner) -> @location(0) vec4f {
    let half = pane.area.zw / 2.0;
    let from_middle = abs(at.position.xy - pane.area.xy - half) - half + pane.radius;
    let outside = length(max(from_middle, vec2f(0.0))) - pane.radius;
    let away = outside + min(max(from_middle.x, from_middle.y), 0.0);
    let is_there = clamp(0.5 - away, 0.0, 1.0);

    let color = textureSampleLevel(behind, smoothly, at.place, 0.0).rgb;
    let gray = vec3f(dot(color, vec3f(0.213, 0.715, 0.072)));
    let strong = clamp(mix(gray, color, 1.7), vec3f(0.0), vec3f(1.0));
    let glass = mix(strong, pane.tint.rgb, pane.tint.a);

    let far = clamp(away / pane.shadow, 0.0, 1.0);
    let shadow = pane.darkness * (1.0 - far) * (1.0 - far) * (1.0 - is_there);
    return vec4f(glass * is_there, is_there + shadow);
}
