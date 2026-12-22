// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Focused shader for composited layers that use color matrices or W3C non-normal blend modes.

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
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) color: vec4f,
    @location(2) @interpolate(flat) border_color: vec4f,
    @location(3) @interpolate(flat) params: vec4f,
    @location(4) @interpolate(flat) clip_rect: vec4f,
    @location(5) @interpolate(flat) clip_radii: vec4f,
    @location(6) @interpolate(flat) clip_scissor: vec4f,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, in: Instance) -> Varyings {
    let corner = vec2f(f32(vertex & 1u), f32(vertex >> 1u));
    let half_size = in.rect.zw * 0.5;
    let center = in.rect.xy + half_size;
    let local = (corner * 2.0 - 1.0) * half_size;
    var position = center + local;

    var m = in.gradient;
    if (all(m == vec4f(0.0))) {
        m = vec4f(1.0, 0.0, 0.0, 1.0);
    }
    let pivot = in.extra.zw;
    position = pivot + mat2x2f(m.xy, m.zw) * (position - pivot);

    let ndc = position / frame.viewport.xy * 2.0 - 1.0;

    var out: Varyings;
    out.position = vec4f(ndc.x, -ndc.y, 0.0, 1.0);
    out.uv = mix(in.shape.xy, in.shape.zw, corner);
    out.color = in.color;
    out.border_color = in.border_color;
    out.params = in.params;
    out.clip_rect = in.clip_rect;
    out.clip_radii = in.clip_radii;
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

fn sample_texels(texels: vec2f) -> vec4f {
    return textureSampleLevel(image, image_sampler, texels / vec2f(textureDimensions(image)), 0.0);
}

fn multiply(b: vec3f, s: vec3f) -> vec3f { return b * s; }
fn screen(b: vec3f, s: vec3f) -> vec3f { return b + s - b * s; }

fn hard_light(b: vec3f, s: vec3f) -> vec3f {
    return select(screen(b, 2.0 * s - 1.0), multiply(b, 2.0 * s), s <= vec3f(0.5));
}

fn color_dodge(b: vec3f, s: vec3f) -> vec3f {
    let dodged = min(vec3f(1.0), b / max(1.0 - s, vec3f(1e-6)));
    return select(select(dodged, vec3f(1.0), s >= vec3f(1.0)), vec3f(0.0), b <= vec3f(0.0));
}

fn color_burn(b: vec3f, s: vec3f) -> vec3f {
    let burned = 1.0 - min(vec3f(1.0), (1.0 - b) / max(s, vec3f(1e-6)));
    return select(select(burned, vec3f(0.0), s <= vec3f(0.0)), vec3f(1.0), b >= vec3f(1.0));
}

fn soft_light(b: vec3f, s: vec3f) -> vec3f {
    let d = select(sqrt(b), ((16.0 * b - 12.0) * b + 4.0) * b, b <= vec3f(0.25));
    return select(b + (2.0 * s - 1.0) * (d - b), b - (1.0 - 2.0 * s) * b * (1.0 - b), s <= vec3f(0.5));
}

fn lum(c: vec3f) -> f32 {
    return dot(c, vec3f(0.3, 0.59, 0.11));
}

fn clip_color(c: vec3f) -> vec3f {
    let l = lum(c);
    let n = min(min(c.r, c.g), c.b);
    let x = max(max(c.r, c.g), c.b);
    var out = c;
    if (n < 0.0) {
        out = l + (out - l) * l / max(l - n, 1e-6);
    }
    if (x > 1.0) {
        out = l + (out - l) * (1.0 - l) / max(x - l, 1e-6);
    }
    return out;
}

fn set_lum(c: vec3f, l: f32) -> vec3f {
    return clip_color(c + (l - lum(c)));
}

fn sat(c: vec3f) -> f32 {
    return max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b);
}

fn set_sat(c: vec3f, s: f32) -> vec3f {
    let n = min(min(c.r, c.g), c.b);
    let range = sat(c);
    return select(vec3f(0.0), (c - n) * s / range, range > 0.0);
}

fn blend_colors(b: vec3f, s: vec3f, mode: i32) -> vec3f {
    switch (mode) {
        case 1: { return multiply(b, s); }
        case 2: { return min(b, s); }
        case 3: { return color_burn(b, s); }
        case 4: { return max(b + s - 1.0, vec3f(0.0)); }
        case 5: { return screen(b, s); }
        case 6: { return max(b, s); }
        case 7: { return color_dodge(b, s); }
        case 8: { return min(b + s, vec3f(1.0)); }
        case 9: { return hard_light(s, b); }
        case 10: { return soft_light(b, s); }
        case 11: { return hard_light(b, s); }
        case 12: { return abs(b - s); }
        case 13: { return b + s - 2.0 * b * s; }
        case 14: { return set_lum(set_sat(s, sat(b)), lum(b)); }
        case 15: { return set_lum(set_sat(b, sat(s)), lum(b)); }
        case 16: { return set_lum(s, lum(b)); }
        case 17: { return set_lum(b, lum(s)); }
        default: { return s; }
    }
}

fn blend(source: vec4f, in: Varyings) -> vec4f {
    let a_s = source.a;
    if (a_s <= 0.0) {
        return vec4f(0.0);
    }
    let texel = vec2i(floor(in.position.xy - in.border_color.xy));
    let backdrop = to_straight_srgb(textureLoad(second, texel, 0));
    let s = to_straight_srgb(source).rgb;
    let mixed = (1.0 - backdrop.a) * s + backdrop.a * blend_colors(backdrop.rgb, s, i32(in.params.z));
    return vec4f(srgb_to_linear(clamp(mixed, vec3f(0.0), vec3f(1.0))) * a_s, a_s);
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
    var color: vec4f;
    if (in.params.w > 0.5) {
        color = textureLoad(image, vec2i(floor(in.uv)), 0);
    } else {
        color = sample_texels(in.uv);
    }
    if (in.params.x > 0.0) {
        color = apply_matrix(color, i32(in.params.x) - 1);
    }
    color *= in.color.a;
    if (in.params.z > 0.0) {
        color = blend(color, in);
    }
    return color * clip_coverage(in);
}
