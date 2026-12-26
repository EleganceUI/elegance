//! The NV12 pictures of the systems' decoders and cameras, whose rows are padded (and sometimes
//! stored bottom-up), as the tightly packed top-down pictures of a feed.

/// Packs separate NV12 luma and interleaved chroma planes into one tightly packed top-down buffer,
/// optionally flipping either plane's row order when stored bottom-up. Returns `None` if a plane
/// is too short, a stride is narrower than its row, or dimensions overflow.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pack_nv12_planes(
    luma: &[u8],
    luma_stride: usize,
    luma_bottom_up: bool,
    chroma: &[u8],
    chroma_stride: usize,
    chroma_bottom_up: bool,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    let chroma_rows = height.div_ceil(2);
    let chroma_width = width.div_ceil(2).checked_mul(2)?;
    let luma_bytes = width.checked_mul(height)?;
    let chroma_bytes = chroma_width.checked_mul(chroma_rows)?;
    let total = luma_bytes.checked_add(chroma_bytes)?;

    let planes = [
        (luma, luma_stride, luma_bottom_up, height, width),
        (
            chroma,
            chroma_stride,
            chroma_bottom_up,
            chroma_rows,
            chroma_width,
        ),
    ];

    for (plane, stride, _, rows, bytes) in planes {
        if stride < bytes {
            return None;
        }
        if rows > 0 {
            let need = (rows - 1).checked_mul(stride)?.checked_add(bytes)?;
            if need > plane.len() {
                return None;
            }
        }
    }

    let mut out = Vec::with_capacity(total);

    for (plane, stride, bottom_up, rows, bytes) in planes {
        for row in 0..rows {
            let src_row = if bottom_up { rows - 1 - row } else { row };
            let start = src_row.checked_mul(stride)?;

            out.extend_from_slice(plane.get(start..start.checked_add(bytes)?)?);
        }
    }

    Some(out)
}

/// Packs two top-down NV12 planes with unsigned strides.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn pack_nv12(
    luma: &[u8],
    luma_stride: usize,
    chroma: &[u8],
    chroma_stride: usize,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    pack_nv12_planes(
        luma,
        luma_stride,
        false,
        chroma,
        chroma_stride,
        false,
        width,
        height,
    )
}

/// Packs separate NV12 planes with signed row strides (negative means bottom-up, as GStreamer
/// reports), safely rejecting zero strides or zero dimensions without wrapping `i32` into `usize`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn pack_nv12_signed(
    luma: &[u8],
    luma_stride: i32,
    chroma: &[u8],
    chroma_stride: i32,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    if luma_stride == 0 || chroma_stride == 0 || width == 0 || height == 0 {
        return None;
    }

    pack_nv12_planes(
        luma,
        luma_stride.unsigned_abs() as usize,
        luma_stride < 0,
        chroma,
        chroma_stride.unsigned_abs() as usize,
        chroma_stride < 0,
        width,
        height,
    )
}

/// Packs a single contiguous NV12 buffer (luma plane followed immediately by chroma plane at
/// `height * stride`), reversing rows in each plane when `bottom_up` is true.
#[cfg(any(windows, test))]
pub(crate) fn pack_nv12_contiguous(
    data: &[u8],
    width: usize,
    height: usize,
    stride: usize,
    bottom_up: bool,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }

    let y_plane_bytes = height.checked_mul(stride)?;
    let (luma, chroma) = data.split_at_checked(y_plane_bytes)?;

    pack_nv12_planes(
        luma, stride, bottom_up, chroma, stride, bottom_up, width, height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_with_padding_are_packed_in_both_planes() {
        // 3 by 2: luma rows of 3 in a stride of 4, and one row of chroma of 4 bytes (two pairs).
        let luma = [1, 2, 3, 0, 4, 5, 6, 0];
        let chroma = [7, 8, 9, 10, 0, 0];

        assert_eq!(
            pack_nv12(&luma, 4, &chroma, 6, 3, 2).unwrap(),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
        );
    }

    #[test]
    fn signed_and_contiguous_bottom_up_packing_flip_both_planes() {
        let luma = [4, 5, 6, 0, 1, 2, 3, 0];
        let chroma = [11, 12, 13, 14, 7, 8, 9, 10];

        assert_eq!(
            pack_nv12_signed(&luma, -4, &chroma, -4, 3, 2).unwrap(),
            [1, 2, 3, 4, 5, 6, 11, 12, 13, 14]
        );
        assert!(pack_nv12_signed(&luma, 0, &chroma, 4, 3, 2).is_none());

        // 2 by 4 contiguous buffer with stride 4, bottom-up.
        let mut buf = Vec::new();
        buf.extend_from_slice(&[30, 31, 0, 0, 20, 21, 0, 0, 10, 11, 0, 0, 0, 1, 0, 0]);
        buf.extend_from_slice(&[90, 91, 0, 0, 80, 81, 0, 0]);

        assert_eq!(
            pack_nv12_contiguous(&buf, 2, 4, 4, true).unwrap(),
            [0, 1, 10, 11, 20, 21, 30, 31, 80, 81, 90, 91]
        );
    }

    #[test]
    fn a_plane_that_is_too_short_or_a_stride_below_the_row_is_refused() {
        assert!(pack_nv12(&[0; 5], 3, &[0; 4], 4, 3, 2).is_none());
        assert!(pack_nv12(&[0; 8], 2, &[0; 4], 4, 3, 2).is_none());
        assert!(pack_nv12(&[0; 6], 3, &[0; 3], 4, 3, 2).is_none());
        assert!(pack_nv12(&[], usize::MAX, &[], 4, 3, 2).is_none());
    }
}
