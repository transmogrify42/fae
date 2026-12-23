// Draws what other people show over the picture: thick lines with round ends, and the dark around
// a light.

struct Stroke {
    // Both ends, in pixels of the window.
    @location(0) ends: vec4f,
    @location(1) color: vec4f,
    // Where the line goes on, half of its width, and whether this is a light. Then the half is its
    // radius.
    @location(2) more: vec4f,
}

struct Corner {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) ends: vec4f,
    @location(1) @interpolate(flat) color: vec4f,
    @location(2) @interpolate(flat) more: vec4f,
}

@group(0) @binding(0) var<uniform> window: vec4f;

@vertex
fn corner(@builtin(vertex_index) index: u32, stroke: Stroke) -> Corner {
    let edge = stroke.more.z + 1.0;
    let is_light = stroke.more.w > 0.0;
    let low = select(min(stroke.ends.xy, stroke.ends.zw) - edge, vec2f(0.0), is_light);
    let high = select(max(stroke.ends.xy, stroke.ends.zw) + edge, window.xy, is_light);
    let place = mix(low, high, vec2f(f32(index & 1u), f32(index >> 1u)));
    let position = vec2f(place.x / window.x * 2.0 - 1.0, 1.0 - place.y / window.y * 2.0);
    return Corner(vec4f(position, 0.0, 1.0), stroke.ends, stroke.color, stroke.more);
}

fn distance_to(place: vec2f, start: vec2f, end: vec2f) -> f32 {
    let along = end - start;
    let from_start = place - start;
    let part = clamp(dot(from_start, along) / max(dot(along, along), 0.0001), 0.0, 1.0);
    return length(from_start - along * part);
}

@fragment
fn color(at: Corner) -> @location(0) vec4f {
    let place = at.position.xy;
    let half = at.more.z;
    let away = distance_to(place, at.ends.xy, at.ends.zw);
    if at.more.w > 0.0 {
        return vec4f(at.color.rgb, at.color.a * smoothstep(half * 0.94, half * 1.06, away));
    }
    // Smooth edges.
    var opacity = at.color.a * clamp(half + 0.5 - away, 0.0, 1.0);
    if at.color.a < 1.0 && at.more.x < 1e8 {
        // The next part covers this, and twice would be darker.
        let next = distance_to(place, at.ends.zw, at.more.xy);
        opacity *= 1.0 - clamp(half + 0.5 - next, 0.0, 1.0);
    }
    return vec4f(at.color.rgb, opacity);
}
