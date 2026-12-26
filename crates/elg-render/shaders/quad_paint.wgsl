// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Focused shader for gradient fills (linear, radial, elliptical, angular) and backdrop materials
// on rounded rects and paths. Computing the gradient position before a single `gradient_color`
// call prevents FXC from inlining the stop-search loop 8 times across paint modes and primitives.

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;

@group(1) @binding(0) var stops_table: texture_2d<f32>;
const STOPS_WIDTH: i32 = 1024;

fn stops_at(index: i32) -> vec4f {
    return textureLoad(stops_table, vec2i(index % STOPS_WIDTH, index / STOPS_WIDTH), 0);
}

@group(2) @binding(0) var second: texture_2d<f32>;
@group(2) @binding(1) var second_sampler: sampler;

struct Frame {
    viewport: vec4f,
}
@group(1) @binding(1) var<uniform> frame: Frame;

struct Instance {
    @location(0) rect: vec4f,
    @location(1) shape: vec4f,
    @location(2) color: vec4f,
    @location(3) border_color: vec4f,
    @location(4) params: vec4f,
    @location(5) gradient: vec4f,
    @location(6) clip_rect: vec4f,
    @location(7) clip_radii: vec4f,
    @location(8) extra: vec4f,
    @location(9) clip_scissor: vec4f,
}

struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) half_size: vec2f,
    @location(3) @interpolate(flat) shape: vec4f,
    @location(4) @interpolate(flat) color: vec4f,
    @location(5) @interpolate(flat) border_color: vec4f,
    @location(6) @interpolate(flat) params: vec4f,
    @location(7) @interpolate(flat) gradient: vec4f,
    @location(8) @interpolate(flat) clip_rect: vec4f,
    @location(9) @interpolate(flat) clip_radii: vec4f,
    @location(10) @interpolate(flat) extra: vec4f,
    @location(11) @interpolate(flat) clip_scissor: vec4f,
}

const kRect = 0.0;
const kLinear = 1.0;
const kRadial = 2.0;
const kElliptical = 3.0;
const kAngular = 4.0;
const kBackdrop = 5.0;
const kTau = 6.283185307179586;

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, in: Instance) -> Varyings {
    let corner = vec2f(f32(vertex & 1u), f32(vertex >> 1u));
    let margin = select(0.0, 1.0, in.params.y == kRect);

    let half_size = in.rect.zw * 0.5;
    let center = in.rect.xy + half_size;
    let local = (corner * 2.0 - 1.0) * (half_size + margin);
    let position = center + local;
    let ndc = position / frame.viewport.xy * 2.0 - 1.0;

    var out: Varyings;
    out.position = vec4f(ndc.x, -ndc.y, 0.0, 1.0);
    out.local = local;
    out.uv = mix(in.shape.xy, in.shape.zw, corner);
    out.half_size = half_size;
    out.shape = in.shape;
    out.color = in.color;
    out.border_color = in.border_color;
    out.params = in.params;
    out.gradient = in.gradient;
    out.clip_rect = in.clip_rect;
    out.clip_radii = in.clip_radii;
    out.extra = in.extra;
    out.clip_scissor = in.clip_scissor;
    return out;
}

fn rounded_box_distance(p: vec2f, half_size: vec2f, radii: vec4f) -> f32 {
    var r: f32;
    if (p.x > 0.0) {
        r = select(radii.y, radii.z, p.y > 0.0);
    } else {
        r = select(radii.x, radii.w, p.y > 0.0);
    }
    let q = abs(p) - half_size + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2f(0.0))) - r;
}

fn srgb_to_linear(c: vec3f) -> vec3f {
    return select(
        c / 12.92,
        pow(max((c + 0.055) / 1.055, vec3f(0.0)), vec3f(2.4)),
        c >= vec3f(0.04045),
    );
}

fn linear_to_srgb(c: vec3f) -> vec3f {
    let v = max(c, vec3f(0.0));
    return mix(v * 12.92, 1.055 * pow(v, vec3f(1.0 / 2.4)) - 0.055, step(vec3f(0.0031308), v));
}

fn to_linear(premultiplied: vec4f) -> vec4f {
    let a = premultiplied.a;
    let straight = select(vec3f(0.0), premultiplied.rgb / a, a > 0.0);
    return vec4f(srgb_to_linear(straight) * a, a);
}

fn to_straight_srgb(c: vec4f) -> vec4f {
    let straight = select(vec3f(0.0), c.rgb / c.a, c.a > 0.0);
    return vec4f(linear_to_srgb(straight), c.a);
}

fn from_straight_srgb(c: vec4f) -> vec4f {
    let s = clamp(c, vec4f(0.0), vec4f(1.0));
    return vec4f(srgb_to_linear(s.rgb) * s.a, s.a);
}

fn apply_matrix(c: vec4f, index: i32) -> vec4f {
    let v = to_straight_srgb(c);
    let out = vec4f(dot(stops_at(index), v), dot(stops_at(index + 1), v), dot(stops_at(index + 2), v),
                    dot(stops_at(index + 3), v)) + stops_at(index + 4);
    return from_straight_srgb(out);
}

fn stop_color(index: i32) -> vec4f {
    let c = stops_at(2 * index);
    return vec4f(c.rgb * c.a, c.a);
}

fn ign(p: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(floor(p), vec2f(0.06711056, 0.00583715))));
}

// Dithers interpolated gradient values in straight sRGB before linear conversion to break up
// 8-bit quantization banding while leaving exact flat stop colors untouched.
fn dither_srgb(premultiplied: vec4f, p: vec2f, dither_rgb: bool, dither_a: bool) -> vec4f {
    let a = premultiplied.a;
    if (a <= 0.0) {
        return vec4f(0.0);
    }
    let d = (ign(p) - 0.5) * (0.99 / 255.0);
    var straight = premultiplied.rgb / a;
    if (dither_rgb) {
        straight = clamp(straight + vec3f(d), vec3f(0.0), vec3f(1.0));
    }
    let out_a = select(a, clamp(a + d, 0.0, 1.0), dither_a);
    return vec4f(srgb_to_linear(straight) * out_a, out_a);
}

fn gradient_color(in: Varyings, position: f32) -> vec4f {
    let first = i32(in.params.w);
    let count = i32(in.extra.x);
    if (count <= 0) {
        return vec4f(0.0);
    }
    let t = clamp(position, 0.0, 1.0);
    var previous = stop_color(first);
    var previous_location = stops_at(2 * first + 1).x;
    if (t <= previous_location) {
        return to_linear(previous);
    }
    for (var i = 1; i < count; i++) {
        let color = stop_color(first + i);
        let location = stops_at(2 * (first + i) + 1).x;
        if (t <= location) {
            let f = (t - previous_location) / max(location - previous_location, 1e-6);
            let mixed = mix(previous, color, f);
            let dither_rgb = any(previous.rgb != color.rgb);
            let dither_a = previous.a != color.a;
            return dither_srgb(mixed, in.position.xy, dither_rgb, dither_a);
        }
        previous = color;
        previous_location = location;
    }
    return to_linear(previous);
}

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn noise(p: vec2f) -> f32 {
    let q = vec2u(max(p, vec2f(0.0)));
    return f32(pcg(q.x + pcg(q.y))) / 4294967295.0;
}

fn backdrop_color(in: Varyings, p: vec2f) -> vec4f {
    let uv = (p - in.gradient.xy) / in.gradient.z / vec2f(textureDimensions(second));
    var color = textureSampleLevel(second, second_sampler, uv, 0.0);
    if (in.params.w > 0.0) {
        color = apply_matrix(color, i32(in.params.w) - 1);
    }
    if (in.gradient.w > 0.0) {
        var s = to_straight_srgb(color);
        s = vec4f(s.rgb + (noise(p) - 0.5) * in.gradient.w, s.a);
        color = from_straight_srgb(s);
    }
    return color;
}

fn fill_color(in: Varyings) -> vec4f {
    let p = in.position.xy;
    let paint = in.params.z;
    if (paint == kBackdrop) {
        return backdrop_color(in, p);
    }
    var pos = 0.0;
    if (paint == kLinear) {
        let start = in.gradient.xy;
        let direction = in.gradient.zw - start;
        pos = dot(p - start, direction) / max(dot(direction, direction), 1e-6);
    } else if (paint == kRadial) {
        let distance = length(p - in.gradient.xy);
        pos = (distance - in.gradient.z) / max(in.gradient.w - in.gradient.z, 1e-6);
    } else if (paint == kElliptical) {
        let distance = length((p - in.gradient.xy) / max(in.gradient.zw, vec2f(1e-6)));
        pos = (distance - in.extra.z) / max(in.extra.w - in.extra.z, 1e-6);
    } else if (paint == kAngular) {
        let v = p - in.gradient.xy;
        let raw_angle = select(0.0, atan2(v.y, v.x), any(v != vec2f(0.0)));
        var angle = raw_angle - in.gradient.z;
        angle = angle - floor(angle / kTau) * kTau;
        pos = angle / max(in.gradient.w - in.gradient.z, 1e-6);
    } else {
        return in.color;
    }
    return gradient_color(in, pos);
}

fn sample_texels(texels: vec2f) -> vec4f {
    return textureSampleLevel(image, image_sampler, texels / vec2f(textureDimensions(image)), 0.0);
}

fn clip_coverage(in: Varyings) -> f32 {
    let p = in.position.xy;
    let half_size = in.clip_rect.zw * 0.5;
    let center = in.clip_rect.xy + half_size;
    let shape = clamp(0.5 - rounded_box_distance(p - center, half_size, in.clip_radii), 0.0, 1.0);
    let scissor_half = in.clip_scissor.zw * 0.5;
    let scissor_center = in.clip_scissor.xy + scissor_half;
    let scissor = clamp(0.5 - rounded_box_distance(p - scissor_center, scissor_half, vec4f(0.0)), 0.0, 1.0);
    return shape * scissor;
}

@fragment
fn fs_main(in: Varyings) -> @location(0) vec4f {
    var color = fill_color(in);
    if (in.params.y == kRect) {
        let d = rounded_box_distance(in.local, in.half_size, in.shape);
        let coverage = clamp(0.5 - d, 0.0, 1.0);
        let border_width = in.params.x;
        if (border_width > 0.0) {
            let inside_border = clamp(0.5 - (d + border_width), 0.0, 1.0);
            color = mix(in.border_color, color, inside_border);
        }
        color *= coverage;
    } else {
        // Path masks use normalized UVs so a single linear sample averages 2x2 supersampled texels.
        color *= textureSampleLevel(image, image_sampler, in.uv, 0.0).r;
    }
    return color * clip_coverage(in);
}
