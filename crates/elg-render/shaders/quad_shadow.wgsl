// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Focused shader for analytic box shadows, analytic inner shadows, and layer inner shadows.
// Keeping the 16-sample Gaussian erf shadow loop isolated from gradients and W3C blend modes
// drastically reduces FXC compilation time on Windows DX12.

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;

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
    @location(7) @interpolate(flat) clip_rect: vec4f,
    @location(8) @interpolate(flat) clip_radii: vec4f,
    @location(9) @interpolate(flat) extra: vec4f,
    @location(10) @interpolate(flat) clip_scissor: vec4f,
}

const kBoxShadow = 4.0;
const kInnerShadow = 7.0;
const kLayerInnerShadow = 8.0;

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, in: Instance) -> Varyings {
    let corner = vec2f(f32(vertex & 1u), f32(vertex >> 1u));

    var margin = 0.0;
    if (in.params.y == kInnerShadow) {
        margin = 1.0;
    } else if (in.params.y == kBoxShadow) {
        margin = 4.0 * in.extra.y + 1.0;
    }

    let half_size = in.rect.zw * 0.5;
    let center = in.rect.xy + half_size;
    let local = (corner * 2.0 - 1.0) * (half_size + margin);
    var position = center + local;

    if (in.params.y == kLayerInnerShadow) {
        var m = in.gradient;
        if (all(m == vec4f(0.0))) {
            m = vec4f(1.0, 0.0, 0.0, 1.0);
        }
        let pivot = in.extra.zw;
        position = pivot + mat2x2f(m.xy, m.zw) * (position - pivot);
    }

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

fn sample_texels(texels: vec2f) -> vec4f {
    return textureSampleLevel(image, image_sampler, texels / vec2f(textureDimensions(image)), 0.0);
}

fn erf2(v: vec2f) -> vec2f {
    let s = sign(v);
    let a = abs(v);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    return s * (1.0 - poly * exp(-a * a));
}

fn gaussian_between(c: f32, lo: f32, hi: f32, sigma: f32) -> f32 {
    let e = erf2(vec2f(hi - c, lo - c) * (sqrt(0.5) / sigma));
    return 0.5 * (e.x - e.y);
}

fn square_share(c: f32, lo: f32, hi: f32, sigma: f32) -> f32 {
    if (hi <= lo) {
        return 0.0;
    }
    let first = floor(lo);
    let last = floor(hi);
    // Compute the first texel's Gaussian share once so FXC inlines 3 erf2 evaluations instead of 4.
    let g_first = gaussian_between(c, first, first + 1.0, sigma);
    if (first == last) {
        return (hi - lo) * g_first;
    }
    return (first + 1.0 - lo) * g_first +
           gaussian_between(c, first + 1.0, last, sigma) + (hi - last) * gaussian_between(c, last, last + 1.0, sigma);
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (2.5066282746310002 * sigma);
}

fn corner_inset(r: f32, y: f32, half_height: f32) -> f32 {
    let delta = min(half_height - r - abs(y), 0.0);
    return r - sqrt(max(0.0, r * r - delta * delta));
}

fn max_radius(radii: vec4f) -> f32 {
    return max(max(radii.x, radii.y), max(radii.z, radii.w));
}

fn rounded_box_shadow(position: vec2f, center: vec2f, half_size: vec2f, sigma: f32, radii: vec4f) -> f32 {
    if (max_radius(radii) <= 0.0) {
        return square_share(position.x, center.x - half_size.x, center.x + half_size.x, sigma) *
               square_share(position.y, center.y - half_size.y, center.y + half_size.y, sigma);
    }
    let point = position - center;
    let reach = 4.0 * sigma + 0.5;
    let start = clamp(-reach, point.y - half_size.y, point.y + half_size.y);
    let end = clamp(reach, point.y - half_size.y, point.y + half_size.y);
    let step_size = (end - start) / 16.0;
    var t = start + step_size * 0.5;
    var value = 0.0;
    for (var i = 0; i < 16; i++) {
        let y = point.y - t;
        let upper = y < 0.0;
        let left = center.x - half_size.x + corner_inset(select(radii.w, radii.x, upper), y, half_size.y);
        let right = center.x + half_size.x - corner_inset(select(radii.z, radii.y, upper), y, half_size.y);
        let across = square_share(position.x, left, right, sigma);
        value += across * gaussian(t, max(sigma, 0.25)) * step_size;
        t += step_size;
    }
    return value;
}

fn shade_layer_inner_shadow(in: Varyings) -> vec4f {
    let shadow = sample_texels((in.uv - in.border_color.xy) * in.border_color.z).r;
    let content = textureSampleLevel(second, second_sampler, in.uv / vec2f(textureDimensions(second)), 0.0).a;
    return in.color * shadow * content;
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
    let kind = in.params.y;
    var color: vec4f;
    if (kind == kLayerInnerShadow) {
        color = shade_layer_inner_shadow(in);
    } else {
        // Share a single `rounded_box_shadow` call site across box and inner shadows so FXC does
        // not duplicate and unroll the 16-tap erf loop twice.
        let is_inner = kind == kInnerShadow;
        let sigma = max(in.extra.y, 1e-4);
        let position = in.position.xy;
        let base_center = position - in.local;
        let spread = select(0.0, in.params.x, is_inner);
        let half_size = select(in.half_size, max(in.half_size - spread, vec2f(0.0)), is_inner);
        let max_r = vec4f(min(half_size.x, half_size.y));
        let radii = select(
            min(in.shape, max_r),
            clamp(in.shape - vec4f(spread), vec4f(0.0), max_r),
            is_inner,
        );
        let center = select(base_center, base_center + in.border_color.xy, is_inner);
        let lit = rounded_box_shadow(position, center, half_size, sigma, radii);
        if (is_inner) {
            let inside = clamp(0.5 - rounded_box_distance(in.local, in.half_size, in.shape), 0.0, 1.0);
            color = in.color * (1.0 - clamp(lit, 0.0, 1.0)) * inside;
        } else {
            color = in.color * lit;
        }
    }
    return color * clip_coverage(in);
}
