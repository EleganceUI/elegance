// Turns a frame of video into colour.
//
// The planes of the frame are textures that are read texel for texel: chroma is repeated over the
// pixels it covers, without interpolation. The colour the matrix gives is the display value; it is
// written as linear light, so the sRGB target stores exactly it.

struct Params {
    // 0: BGRA, 1: NV12, 2: YUY2, 3: I420.
    pixel_format: u32,
    width: u32,
    height: u32,
    // 0: BT.601, 1: BT.709.
    coefficients: u32,
    // 1 when luma and chroma use the whole range of a byte.
    full_range: u32,
    // Fills the block to 32 bytes, as the host's copy is.
    padding_a: u32,
    padding_b: u32,
    padding_c: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
// BGRA: the pixels. NV12 and I420: luma. YUY2: luma, chroma, luma, chroma for each two pixels.
@group(0) @binding(1) var plane0: texture_2d<f32>;
// NV12: blue and red chroma together. I420: blue chroma.
@group(0) @binding(2) var plane1: texture_2d<f32>;
// I420: red chroma.
@group(0) @binding(3) var plane2: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the target.
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn to_linear(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

// `luma`, `blue` and `red` are the bytes of the frame as fractions of 255.
fn to_rgb(luma: f32, blue: f32, red: f32) -> vec3<f32> {
    var y = luma;
    var u = (blue * 255.0 - 128.0) / 255.0;
    var v = (red * 255.0 - 128.0) / 255.0;

    if (params.full_range == 0u) {
        y = (luma * 255.0 - 16.0) / 219.0;
        u = (blue * 255.0 - 128.0) / 224.0;
        v = (red * 255.0 - 128.0) / 224.0;
    }

    if (params.coefficients == 1u) {
        return vec3<f32>(
            y + 1.5748 * v,
            y - 0.1873 * u - 0.4681 * v,
            y + 1.8556 * u,
        );
    }

    return vec3<f32>(
        y + 1.402 * v,
        y - 0.344136 * u - 0.714136 * v,
        y + 1.772 * u,
    );
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(i32(position.x), i32(position.y));
    let chroma_at = vec2<i32>(at.x / 2, at.y / 2);
    var color: vec3<f32>;

    if (params.pixel_format == 0u) {
        color = textureLoad(plane0, at, 0).rgb;
    } else if (params.pixel_format == 1u) {
        let luma = textureLoad(plane0, at, 0).r;
        let chroma = textureLoad(plane1, chroma_at, 0).rg;
        color = to_rgb(luma, chroma.x, chroma.y);
    } else if (params.pixel_format == 2u) {
        let pair = textureLoad(plane0, vec2<i32>(at.x / 2, at.y), 0);
        let luma = select(pair.r, pair.b, (at.x & 1) == 1);
        color = to_rgb(luma, pair.g, pair.a);
    } else {
        let luma = textureLoad(plane0, at, 0).r;
        let blue = textureLoad(plane1, chroma_at, 0).r;
        let red = textureLoad(plane2, chroma_at, 0).r;
        color = to_rgb(luma, blue, red);
    }

    let shown = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));

    return vec4<f32>(to_linear(shown.r), to_linear(shown.g), to_linear(shown.b), 1.0);
}
