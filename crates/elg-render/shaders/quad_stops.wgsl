// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Shared stops table binding and 4x5 colour matrix application (requires `common_srgb.wgsl`).

@group(1) @binding(0) var stops_table: texture_2d<f32>;
const STOPS_WIDTH: i32 = 1024;

fn stops_at(index: i32) -> vec4f {
    return textureLoad(stops_table, vec2i(index % STOPS_WIDTH, index / STOPS_WIDTH), 0);
}

fn apply_matrix(c: vec4f, index: i32) -> vec4f {
    let v = to_straight_srgb(c);
    let out = vec4f(
        dot(stops_at(index), v),
        dot(stops_at(index + 1), v),
        dot(stops_at(index + 2), v),
        dot(stops_at(index + 3), v),
    ) + stops_at(index + 4);
    return from_straight_srgb(out);
}
