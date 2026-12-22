//! Choosing the mode a camera captures in, and getting its frames into the shape the renderer takes.

use elg_render::display::PixelFormat;

/// A format that a camera is asked for, best first: those that the renderer converts as they are,
/// then MJPEG.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraFormat {
    Nv12,
    Yuyv,
    Yuv420,
    Mjpeg,
}

impl CameraFormat {
    /// How much a format is preferred: higher is better.
    pub fn rank(self) -> i32 {
        match self {
            Self::Nv12 => 4,
            Self::Yuyv => 3,
            Self::Yuv420 => 2,
            Self::Mjpeg => 1,
        }
    }

    /// The pixel format of the frames, or none for MJPEG, which is decoded first.
    pub fn pixel_format(self) -> Option<PixelFormat> {
        match self {
            Self::Nv12 => Some(PixelFormat::Nv12),
            Self::Yuyv => Some(PixelFormat::Yuy2),
            Self::Yuv420 => Some(PixelFormat::I420),
            Self::Mjpeg => None,
        }
    }
}

/// The frame sizes a camera has in one format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameSizes {
    Discrete(Vec<(u32, u32)>),
    /// Any size between the two, as width and height.
    Range {
        min: (u32, u32),
        max: (u32, u32),
    },
}

/// A format with a size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraMode {
    pub format: CameraFormat,
    pub width: u32,
    pub height: u32,
}

/// What a request for no size at all, or for half of one, is taken to ask for.
const DEFAULT_SIZE: (u32, u32) = (1280, 720);

/// The mode closest to `width` by `height` that the camera has, among `formats`: by area, then by
/// aspect ratio, and for the same size the better format. A size with a zero side is not asked for,
/// and the default of 1280 by 720 stands in. None when the camera has no size at all.
pub fn choose_mode(
    formats: &[(CameraFormat, FrameSizes)],
    width: u32,
    height: u32,
) -> Option<CameraMode> {
    let (width, height) = if width == 0 || height == 0 {
        DEFAULT_SIZE
    } else {
        (width, height)
    };
    let wanted_area = f64::from(width) * f64::from(height);
    let wanted_aspect = f64::from(width) / f64::from(height);
    let mut best: Option<(f64, CameraMode)> = None;

    let mut consider = |format: CameraFormat, w: u32, h: u32| {
        if w == 0 || h == 0 {
            return;
        }

        let area = f64::from(w) * f64::from(h);
        let aspect = f64::from(w) / f64::from(h);
        // Ties in size go to the better format.
        let score = (area / wanted_area).ln().abs() + 2.0 * (aspect / wanted_aspect).ln().abs()
            - 0.01 * f64::from(format.rank());

        if best.is_none_or(|(score_so_far, _)| score < score_so_far) {
            best = Some((
                score,
                CameraMode {
                    format,
                    width: w,
                    height: h,
                },
            ));
        }
    };

    for (format, sizes) in formats {
        match sizes {
            FrameSizes::Discrete(list) => {
                for &(w, h) in list {
                    consider(*format, w, h);
                }
            }
            FrameSizes::Range { min, max } => {
                // The size asked for, brought into the range.
                let w = width.clamp(min.0.min(max.0), max.0.max(min.0));
                let h = height.clamp(min.1.min(max.1), max.1.max(min.1));

                consider(*format, w, h);
            }
        }
    }

    best.map(|(_, mode)| mode)
}

/// A frame as a camera hands it over, with each row `stride` bytes long, brought to the packed
/// layout of [`PixelFormat`]. `stride` is that of the luma, or of the pairs of YUYV; the chroma
/// rows of NV12 are as long and those of I420 half as long. None when `data` is too short or the
/// stride is shorter than a row.
pub fn pack_frame(
    format: PixelFormat,
    data: &[u8],
    width: u32,
    height: u32,
    stride: u32,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }

    let (width, height, stride) = (width as usize, height as usize, stride as usize);
    let chroma_w = width.div_ceil(2);
    let chroma_h = height.div_ceil(2);

    // Rows, bytes of each that count, and the distance from one to the next, of each plane.
    let planes: Vec<(usize, usize, usize)> = match format {
        PixelFormat::Yuy2 => vec![(height, width.checked_mul(2)?, stride)],
        PixelFormat::Nv12 => vec![
            (height, width, stride),
            (chroma_h, chroma_w.checked_mul(2)?, stride),
        ],
        PixelFormat::I420 => vec![
            (height, width, stride),
            (chroma_h, chroma_w, stride / 2),
            (chroma_h, chroma_w, stride / 2),
        ],
        PixelFormat::Bgra => vec![(height, width.checked_mul(4)?, stride)],
    };

    // Validate all plane strides, source bounds, and total packed size before allocating.
    let mut total = 0_usize;
    let mut start = 0_usize;

    for (index, &(rows, row_bytes, plane_stride)) in planes.iter().enumerate() {
        if rows == 0 || plane_stride < row_bytes {
            return None;
        }

        // The last row may end without its padding.
        let end = start.checked_add((rows - 1).checked_mul(plane_stride)?)?;
        let end = end.checked_add(row_bytes)?;

        if end > data.len() {
            return None;
        }

        total = total.checked_add(rows.checked_mul(row_bytes)?)?;

        if index + 1 < planes.len() {
            start = start.checked_add(rows.checked_mul(plane_stride)?)?;
        }
    }

    let mut out = Vec::with_capacity(total);
    let mut start = 0_usize;

    for (index, (rows, row_bytes, plane_stride)) in planes.iter().copied().enumerate() {
        for row in 0..rows {
            let from = start + row * plane_stride;

            out.extend_from_slice(&data[from..from + row_bytes]);
        }

        if index + 1 < planes.len() {
            start += rows * plane_stride;
        }
    }

    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use CameraFormat::*;

    fn discrete(sizes: &[(u32, u32)]) -> FrameSizes {
        FrameSizes::Discrete(sizes.to_vec())
    }

    #[test]
    fn the_size_asked_for_is_chosen_when_the_camera_has_it() {
        let formats = [(Yuyv, discrete(&[(640, 480), (1280, 720), (1920, 1080)]))];
        let mode = choose_mode(&formats, 1280, 720).unwrap();

        assert_eq!((mode.width, mode.height), (1280, 720));
    }

    #[test]
    fn otherwise_the_closest_by_area_and_then_aspect_ratio_is_chosen() {
        let formats = [(Yuyv, discrete(&[(640, 480), (1920, 1080), (1000, 1000)]))];

        // Near in area, and 16:9 as asked, against 4:3.
        let wide = choose_mode(&formats, 1280, 720).unwrap();

        assert_eq!((wide.width, wide.height), (1920, 1080));

        let small = choose_mode(&formats, 320, 240).unwrap();

        assert_eq!((small.width, small.height), (640, 480));
    }

    #[test]
    fn for_one_size_the_better_format_wins_whatever_the_order() {
        let sizes = discrete(&[(640, 480)]);
        let formats = [
            (Mjpeg, sizes.clone()),
            (Yuv420, sizes.clone()),
            (Nv12, sizes.clone()),
            (Yuyv, sizes),
        ];

        assert_eq!(choose_mode(&formats, 640, 480).unwrap().format, Nv12);

        // A closer size beats a better format.
        let formats = [
            (Nv12, discrete(&[(320, 240)])),
            (Mjpeg, discrete(&[(1280, 720)])),
        ];

        assert_eq!(choose_mode(&formats, 1280, 720).unwrap().format, Mjpeg);
    }

    #[test]
    fn a_range_gives_the_size_asked_for_brought_into_it() {
        let formats = [(
            Yuyv,
            FrameSizes::Range {
                min: (160, 120),
                max: (1024, 768),
            },
        )];

        let inside = choose_mode(&formats, 640, 480).unwrap();
        let outside = choose_mode(&formats, 1920, 1080).unwrap();

        assert_eq!((inside.width, inside.height), (640, 480));
        assert_eq!((outside.width, outside.height), (1024, 768));
    }

    #[test]
    fn a_request_without_a_size_asks_for_hd_and_a_camera_without_sizes_has_no_mode() {
        let formats = [(Yuyv, discrete(&[(640, 480), (1280, 720)]))];

        // In the C++ every mode scored as infinitely far from a size of zero.
        let any = choose_mode(&formats, 0, 0).unwrap();
        let half = choose_mode(&formats, 640, 0).unwrap();

        assert_eq!((any.width, any.height), (1280, 720));
        assert_eq!((half.width, half.height), (1280, 720));
        assert!(choose_mode(&[], 640, 480).is_none());
        assert!(choose_mode(&[(Nv12, discrete(&[(0, 480), (640, 0)]))], 640, 480).is_none());
    }

    #[test]
    fn a_format_says_which_frames_it_gives() {
        assert_eq!(Nv12.pixel_format(), Some(PixelFormat::Nv12));
        assert_eq!(Yuyv.pixel_format(), Some(PixelFormat::Yuy2));
        assert_eq!(Yuv420.pixel_format(), Some(PixelFormat::I420));
        assert_eq!(Mjpeg.pixel_format(), None);
    }

    #[test]
    fn rows_that_have_padding_are_packed() {
        // 4 by 2 NV12 with a stride of 6: two rows of luma, one of chroma (4 bytes of 2 pairs).
        let data = [
            1, 2, 3, 4, 0, 0, //
            5, 6, 7, 8, 0, 0, //
            10, 11, 12, 13, 0, 0,
        ];
        let packed = pack_frame(PixelFormat::Nv12, &data, 4, 2, 6).unwrap();

        assert_eq!(packed, [1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13]);
    }

    #[test]
    fn the_chroma_rows_of_planar_frames_have_half_the_stride() {
        // 4 by 2 I420 with a stride of 8: rows of 8 for luma, of 4 for each of the chroma planes.
        let mut data = vec![];

        data.extend([1, 1, 1, 1, 0, 0, 0, 0]);
        data.extend([2, 2, 2, 2, 0, 0, 0, 0]);
        data.extend([3, 3, 0, 0]);
        data.extend([4, 4, 0, 0]);

        let packed = pack_frame(PixelFormat::I420, &data, 4, 2, 8).unwrap();

        assert_eq!(packed, [1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 4, 4]);
    }

    #[test]
    fn a_packed_frame_is_copied_as_it_is_and_the_last_row_may_lack_its_padding() {
        let data = [1, 2, 3, 4, 5, 6, 7, 8];
        let yuyv = pack_frame(PixelFormat::Yuy2, &data, 2, 2, 4).unwrap();

        assert_eq!(yuyv, data);

        // Two rows of 4 bytes with a stride of 6 are 10 bytes, with no padding after the second.
        let tight = [1, 2, 3, 4, 0, 0, 5, 6, 7, 8];

        assert_eq!(
            pack_frame(PixelFormat::Yuy2, &tight, 2, 2, 6).unwrap(),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn a_frame_that_is_too_short_or_has_a_stride_below_its_rows_is_refused() {
        assert!(pack_frame(PixelFormat::Yuy2, &[0; 7], 2, 2, 4).is_none());
        assert!(pack_frame(PixelFormat::Nv12, &[0; 100], 4, 2, 3).is_none());
        assert!(pack_frame(PixelFormat::Nv12, &[0; 100], 0, 0, 0).is_none());
        assert!(pack_frame(PixelFormat::Nv12, &[], 4, 2, u32::MAX).is_none());
        assert!(pack_frame(PixelFormat::Bgra, &[], 100_000, 100_000, 400_000).is_none());
        assert!(pack_frame(PixelFormat::Bgra, &[], u32::MAX, u32::MAX, u32::MAX).is_none());
        assert!(pack_frame(PixelFormat::Nv12, &[], 100_000, 100_000, 100_000).is_none());
    }
}
