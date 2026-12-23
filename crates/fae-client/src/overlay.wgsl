// Draws what other people show over the picture: thick lines with round ends.

struct Stroke {
    // Both ends and half of the width, in pixels of the window.
    @location(0) ends: vec4f,
    @location(1) half: f32,
    @location(2) color: vec3f,
}

struct Corner {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) ends: vec4f,
    @location(1) @interpolate(flat) half: f32,
    @location(2) @interpolate(flat) color: vec3f,
}

@group(0) @binding(0) var<uniform> window: vec4f;

@vertex
fn corner(@builtin(vertex_index) index: u32, stroke: Stroke) -> Corner {
    let low = min(stroke.ends.xy, stroke.ends.zw) - stroke.half - 1.0;
    let high = max(stroke.ends.xy, stroke.ends.zw) + stroke.half + 1.0;
    let place = mix(low, high, vec2f(f32(index & 1u), f32(index >> 1u)));
    let position = vec2f(place.x / window.x * 2.0 - 1.0, 1.0 - place.y / window.y * 2.0);
    return Corner(vec4f(position, 0.0, 1.0), stroke.ends, stroke.half, stroke.color);
}

@fragment
fn color(at: Corner) -> @location(0) vec4f {
    let along = at.ends.zw - at.ends.xy;
    let from_start = at.position.xy - at.ends.xy;
    let part = clamp(dot(from_start, along) / max(dot(along, along), 0.0001), 0.0, 1.0);
    let distance = length(from_start - along * part);
    // Smooth edges.
    return vec4f(at.color, clamp(at.half + 0.5 - distance, 0.0, 1.0));
}
