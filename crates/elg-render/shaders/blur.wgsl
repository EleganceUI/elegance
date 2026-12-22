// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// One direction of a separable Gaussian blur (fs_main), and a box downsample (fs_downsample) that
// lets wide blurs run at a lower resolution. They serve layer shadows and inner shadows (one
// channel), and blurred layers and backdrops (color).
// The source's valid region (in texels) is at its top-left corner; the textures may be larger
// (they're pooled). Outside the region reads as transparent, or with `clamp_edges` as the nearest
// texel inside it (backdrops, opaque blurs: edges shouldn't darken).
// The blur takes neighbouring taps two at a time: one linearly filtered sample between them,
// placed by their weights, gives their weighted sum (half the reads).

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler; // linear

struct Params {
    region: vec2f,    // valid source texels
    direction: vec2f, // (1, 0) or (0, 1)
    sigma: f32,       // texels
    mode: f32,        // 0: alpha -> red, 1: red -> red, 2: color, 3: 1 - alpha -> red
    clamp_edges: f32, // 1: outside the region repeats its edge
    factor: f32,      // fs_downsample: source texels per target texel, each way
}
@group(1) @binding(0) var<uniform> pc: Params;

const kMaxRadius = 64;

// erf, within 1.5e-7 (Abramowitz and Stegun 7.1.26).
fn erf(x: f32) -> f32 {
    let a = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    return sign(x) * (1.0 - poly * exp(-a * a));
}

// A single triangle covering the viewport.
@vertex
fn vs_main(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((vertex << 1u) & 2u), f32(vertex & 2u)); // (0,0) (2,0) (0,2)
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

// What a source color contributes, per mode. Affine in the color, so applying it once to the
// normalized weighted sum is mathematically identical to applying it per tap and avoids duplicating
// the mode switch inside the blur loop (which significantly reduces FXC compile time).
fn channel(s: vec4f) -> vec4f {
    if (pc.mode == 0.0) {
        return vec4f(s.a);
    }
    if (pc.mode == 1.0) {
        return vec4f(s.r);
    }
    if (pc.mode == 3.0) {
        return vec4f(1.0 - s.a);
    }
    return s;
}

fn inside(texel: vec2f) -> bool {
    return all(texel >= vec2f(0.0)) && all(texel < pc.region);
}

fn read(texel: vec2f) -> vec4f {
    var t = texel;
    if (!inside(t)) {
        if (pc.clamp_edges == 0.0) {
            return vec4f(0.0);
        }
        t = clamp(t, vec2f(0.0), pc.region - 1.0);
    }
    return textureLoad(source, vec2i(t), 0);
}

// The taps `offset` and `offset + step` texels along the direction, weighted `wa` and `wb`: one
// filtered sample between them when both are inside the region (beyond it the pooled texture
// holds stale texels), else each read on its own. When `wb == 0.0` (odd radius tail), samples `a`.
fn read_pair(texel: vec2f, offset: f32, step: f32, wa: f32, wb: f32, inv_size: vec2f) -> vec4f {
    let sum_w = wa + wb;
    if (sum_w <= 0.0) {
        return vec4f(0.0);
    }
    let a = texel + pc.direction * offset;
    let b = a + pc.direction * step;
    if (inside(a) && (wb == 0.0 || inside(b))) {
        // At the texel centers across, so only these two texels mix.
        let at = a + 0.5 + pc.direction * (step * wb / sum_w);
        return sum_w * textureSampleLevel(source, source_sampler, at * inv_size, 0.0);
    }
    var acc = wa * read(a);
    if (wb > 0.0) {
        acc += wb * read(b);
    }
    return acc;
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let texel = floor(position.xy); // the target texel; the source is the same size
    let inv_size = 1.0 / vec2f(textureDimensions(source));
    let sigma = max(pc.sigma, 1e-4);
    let k = 0.7071067811865476 / sigma;
    // 4 sigma: beyond lies less than 1/30000 of the Gaussian. Wide blurs run downsampled, so that
    // sigma stays within 12 texels and the radius within kMaxRadius.
    let radius = min(i32(ceil(4.0 * sigma)), kMaxRadius);
    var prev_erf = erf(0.5 * k);
    let center = prev_erf;
    var sum = center * read(texel);
    var weights = center;
    // Out from the center on both sides: taps (1, 2), (3, 4), ..., reusing `prev_erf` across
    // adjacent texels to halve the `erf` evaluations.
    for (var i = 1; i <= radius; i += 2) {
        let e1 = erf((f32(i) + 0.5) * k);
        let wa = 0.5 * (e1 - prev_erf);
        let e2 = erf((f32(i) + 1.5) * k);
        let wb = select(0.5 * (e2 - e1), 0.0, i == radius);
        prev_erf = e2;
        sum += read_pair(texel, f32(i), 1.0, wa, wb, inv_size) +
               read_pair(texel, -f32(i), -1.0, wa, wb, inv_size);
        weights += 2.0 * (wa + wb);
    }
    let avg = select(vec4f(0.0), sum / weights, weights > 0.0);
    return select(vec4f(0.0), channel(avg), weights > 0.0);
}

// The average of the factor x factor source texels under each target texel.
@fragment
fn fs_downsample(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let f = i32(pc.factor);
    let base = floor(position.xy) * pc.factor;
    var sum = vec4f(0.0);
    for (var y = 0; y < f; y++) {
        for (var x = 0; x < f; x++) {
            sum += read(base + vec2f(f32(x), f32(y)));
        }
    }
    return channel(sum / f32(f * f));
}
