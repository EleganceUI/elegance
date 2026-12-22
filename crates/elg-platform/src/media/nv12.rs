//! The NV12 pictures of the systems' decoders and cameras, whose rows are padded, as the packed pictures of a feed.

/// The two planes of an NV12 picture, each with the stride it has, as one packed picture with none.
/// None when a plane is too short for its rows.
pub(crate) fn pack_nv12(
    luma: &[u8],
    luma_stride: usize,
    chroma: &[u8],
    chroma_stride: usize,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    let chroma_rows = height.div_ceil(2);
    let chroma_width = width.div_ceil(2).checked_mul(2)?;
    let luma_bytes = width.checked_mul(height)?;
    let chroma_bytes = chroma_width.checked_mul(chroma_rows)?;
    let total = luma_bytes.checked_add(chroma_bytes)?;

    for (plane, stride, rows, bytes) in [
        (luma, luma_stride, height, width),
        (chroma, chroma_stride, chroma_rows, chroma_width),
    ] {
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

    for (plane, stride, rows, bytes) in [
        (luma, luma_stride, height, width),
        (chroma, chroma_stride, chroma_rows, chroma_width),
    ] {
        for row in 0..rows {
            let start = row.checked_mul(stride)?;

            out.extend_from_slice(plane.get(start..start.checked_add(bytes)?)?);
        }
    }

    Some(out)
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
    fn a_plane_that_is_too_short_or_a_stride_below_the_row_is_refused() {
        assert!(pack_nv12(&[0; 5], 3, &[0; 4], 4, 3, 2).is_none());
        assert!(pack_nv12(&[0; 8], 2, &[0; 4], 4, 3, 2).is_none());
        assert!(pack_nv12(&[0; 6], 3, &[0; 3], 4, 3, 2).is_none());
        assert!(pack_nv12(&[], usize::MAX, &[], 4, 3, 2).is_none());
    }
}
