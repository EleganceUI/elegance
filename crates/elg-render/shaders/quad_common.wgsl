// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Shared bindings, instance layout, SDF, sampling, and clipping helpers for the focused quad
// shaders (`quad_basic`, `quad_paint`, `quad_blend`, `quad_shadow`).

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;

struct Frame {
    viewport: vec4f, // xy: the target's size in pixels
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

fn apply_layer_transform(position: vec2f, matrix: vec4f, pivot: vec2f) -> vec2f {
    var m = matrix;
    if (all(m == vec4f(0.0))) {
        m = vec4f(1.0, 0.0, 0.0, 1.0);
    }
    return pivot + mat2x2f(m.xy, m.zw) * (position - pivot);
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

fn clip_coverage_at(p: vec2f, clip_rect: vec4f, clip_radii: vec4f, clip_scissor: vec4f) -> f32 {
    let half_size = clip_rect.zw * 0.5;
    let center = clip_rect.xy + half_size;
    let shape = clamp(0.5 - rounded_box_distance(p - center, half_size, clip_radii), 0.0, 1.0);
    let scissor_half = clip_scissor.zw * 0.5;
    let scissor_center = clip_scissor.xy + scissor_half;
    let scissor = clamp(0.5 - rounded_box_distance(p - scissor_center, scissor_half, vec4f(0.0)), 0.0, 1.0);
    return shape * scissor;
}
