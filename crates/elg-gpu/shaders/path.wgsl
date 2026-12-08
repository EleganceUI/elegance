// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Path coverage masks by stencil-then-cover: the stencil step counts each sample's winding with
// the path's fan triangles, and the cover step writes full coverage wherever the stencil says
// "inside". The multisampled result resolves to the mask's coverage (the average of the samples).

struct Frame {
    viewport: vec4f, // xy: the mask's size in pixels
}
@group(0) @binding(0) var<uniform> frame: Frame;

// Stencil step: a path's fan triangles, in mask pixels (y down).
@vertex
fn vs_fill(@location(0) position: vec2f) -> @builtin(position) vec4f {
    let ndc = position / frame.viewport.xy * 2.0 - 1.0;
    return vec4f(ndc.x, -ndc.y, 0.0, 1.0);
}

// Cover step: one triangle over the whole mask.
@vertex
fn vs_cover(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    return vec4f(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_coverage() -> @location(0) vec4f {
    return vec4f(1.0);
}
