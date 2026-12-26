// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Shared sRGB <-> linear colour conversions.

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
