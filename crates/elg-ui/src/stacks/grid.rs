//! How the tracks of a grid take their sizes.

use crate::environment::prop::Number;
use crate::layout::DEFAULT_STACK_SPACING;
use elg_core::clamped_cast;
use elg_geometry::Alignment;

/// The most tracks an adaptive item becomes.
const MAX_ADAPTIVE_TRACKS: usize = 10_000;

/// How an item of a grid takes its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridKind {
    /// Exactly `minimum` points.
    Fixed,
    /// A share of the space, within `minimum` and `maximum`.
    Flexible,
    /// As many tracks as fit in its share, each within `minimum` and `maximum`.
    Adaptive,
}

/// How a column of a vertical grid, or a row of a horizontal one, is sized.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridItem {
    pub kind: GridKind,
    /// The smallest size in points: the size of a fixed track, and of a flexible or adaptive one
    /// when the grid has no length to share, which is its ideal size.
    pub minimum: f32,
    /// The largest size in points, for flexible and adaptive tracks.
    pub maximum: f32,
    /// The space after this track, between its tracks too for an adaptive item. Unset: the grid's.
    pub spacing: Option<f32>,
    /// Where views sit in this track's cells. Unset: the grid's.
    pub alignment: Option<Alignment>,
}

#[crate::dot_helpers]
impl GridItem {
    /// A track of exactly `size` points.
    pub fn fixed(size: impl Number) -> Self {
        let size = size.to_f32();

        Self::of(GridKind::Fixed, size, size)
    }

    /// A track that takes an equal share of the space the fixed tracks leave, at least 10 points;
    /// limit it with [`minimum`](Self::minimum) and [`maximum`](Self::maximum).
    pub fn flexible() -> Self {
        Self::of(GridKind::Flexible, 10.0, f32::INFINITY)
    }

    /// A flexible track within `minimum` and `maximum`.
    pub fn flexible_between(minimum: impl Number, maximum: impl Number) -> Self {
        Self::of(GridKind::Flexible, minimum.to_f32(), maximum.to_f32())
    }

    /// As many tracks as fit in an equal share of the space, each at least `minimum` points (one
    /// squeezed track if not even one fits), but at most 10,000: past that they are wider. With no
    /// length to share, one track of `minimum`.
    pub fn adaptive(minimum: impl Number) -> Self {
        Self::of(GridKind::Adaptive, minimum.to_f32(), f32::INFINITY)
    }

    /// The same, with the tracks at most `maximum` points.
    pub fn adaptive_between(minimum: impl Number, maximum: impl Number) -> Self {
        Self::of(GridKind::Adaptive, minimum.to_f32(), maximum.to_f32())
    }

    const fn of(kind: GridKind, minimum: f32, maximum: f32) -> Self {
        Self {
            kind,
            minimum,
            maximum,
            spacing: None,
            alignment: None,
        }
    }

    /// The same item with its smallest size changed.
    pub fn minimum(mut self, minimum: impl Number) -> Self {
        self.minimum = minimum.to_f32();

        self
    }

    /// The same item with its largest size changed.
    pub fn maximum(mut self, maximum: impl Number) -> Self {
        self.maximum = maximum.to_f32();

        self
    }

    /// The same item with `spacing` after its track.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.spacing = Some(spacing.to_f32());

        self
    }

    /// The same item with the views of its cells at `alignment`.
    pub fn alignment(mut self, alignment: impl Into<Alignment>) -> Self {
        self.alignment = Some(alignment.into());

        self
    }
}

impl Default for GridItem {
    /// A flexible track of at least 10 points.
    fn default() -> Self {
        Self::flexible()
    }
}

/// One resolved track: its size, the space after it, and the alignment of its cells if it has one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridTrack {
    /// The size across the track, in points.
    pub size: f32,
    /// The space after the track, in points; unused after the last.
    pub spacing: f32,
    /// Where views sit in its cells. Unset: the grid's.
    pub alignment: Option<Alignment>,
}

/// A length that can be shared: not a missing one and not an infinite one.
fn finite(length: Option<f32>) -> Option<f32> {
    length.filter(|length| length.is_finite())
}

/// The tracks `items` make in `length` points. Fixed tracks take their size; the others share what
/// is left equally, within their limits; an adaptive item becomes as many tracks as fit in its
/// share. At least one track results. No items count as one flexible item.
///
/// `length` of `None` or infinity asks for the tracks' ideal sizes. `spacing` is the space after
/// items that have none of their own.
pub fn resolve_grid_tracks(
    items: &[GridItem],
    length: Option<f32>,
    spacing: Option<f32>,
) -> Vec<GridTrack> {
    let items: Vec<GridItem> = if items.is_empty() {
        vec![GridItem::default()]
    } else {
        items.to_vec()
    };

    let default_gap = spacing.unwrap_or(DEFAULT_STACK_SPACING);
    let gap = |item: &GridItem| item.spacing.unwrap_or(default_gap);
    let available = finite(length);

    let shares = shares(&items, available, &gap);

    let mut tracks = Vec::new();

    for (item, share) in items.iter().zip(shares) {
        if item.kind != GridKind::Adaptive {
            tracks.push(GridTrack {
                size: share,
                spacing: gap(item),
                alignment: item.alignment,
            });

            continue;
        }

        let (count, size) = adaptive_tracks(item, share, gap(item), available.is_some());

        for _ in 0..count {
            tracks.push(GridTrack {
                size,
                spacing: gap(item),
                alignment: item.alignment,
            });
        }
    }

    tracks
}

/// What each item gets of the space: fixed items their size, the others equal shares.
fn shares(items: &[GridItem], available: Option<f32>, gap: &impl Fn(&GridItem) -> f32) -> Vec<f32> {
    let mut share = vec![0.0_f32; items.len()];
    let mut open: Vec<usize> = Vec::new();
    let mut remaining = available.unwrap_or(0.0);

    for (i, item) in items.iter().enumerate() {
        if i + 1 < items.len() {
            remaining -= gap(item);
        }

        if item.kind == GridKind::Fixed {
            share[i] = 0.0_f32.max(item.minimum);
            remaining -= share[i];
        } else {
            open.push(i);
        }
    }

    if available.is_none() {
        // Ideal sizes: flexible items at their minimum, adaptive ones as one track.
        for &i in &open {
            share[i] = 0.0_f32.max(items[i].minimum);
        }

        return share;
    }

    // Equal shares via monotonic water-filling: only freeze the side whose clamped sum pushes
    // away from `remaining`, so items on the opposite side stay open to absorb surplus/shortfall.
    remaining = if remaining.is_finite() {
        remaining.max(0.0)
    } else if remaining.is_sign_positive() {
        remaining
    } else {
        0.0
    };

    while !open.is_empty() {
        let each = remaining / open.len() as f32;
        let mut low_bound = Vec::new();
        let mut high_bound = Vec::new();
        let mut clamped_sum = 0.0_f32;

        for &i in &open {
            let adaptive = items[i].kind == GridKind::Adaptive;
            let low = if adaptive {
                0.0
            } else if items[i].minimum.is_finite() {
                0.0_f32.max(items[i].minimum)
            } else {
                0.0
            };
            let high = if adaptive {
                f32::INFINITY
            } else if items[i].maximum.is_nan() {
                low
            } else {
                low.max(items[i].maximum)
            };
            let clamped = each.clamp(low, high);

            clamped_sum += clamped;

            if each < low {
                low_bound.push((i, low));
            } else if each > high {
                high_bound.push((i, high));
            }
        }

        if low_bound.is_empty() && high_bound.is_empty() {
            for &i in &open {
                share[i] = each;
            }

            break;
        }

        let to_freeze = if clamped_sum > remaining {
            if !low_bound.is_empty() {
                low_bound
            } else {
                high_bound
            }
        } else if !high_bound.is_empty() {
            high_bound
        } else {
            low_bound
        };
        let mut frozen = vec![false; items.len()];

        for (i, value) in to_freeze {
            share[i] = value;
            remaining -= value;
            frozen[i] = true;
        }

        remaining = if remaining.is_nan() {
            0.0
        } else {
            remaining.max(0.0)
        };
        open.retain(|&i| !frozen[i]);
    }

    share
}

/// How many tracks an adaptive item makes of its share, and how wide each is.
fn adaptive_tracks(item: &GridItem, share: f32, gap: f32, has_length: bool) -> (usize, f32) {
    let minimum = if item.minimum.is_finite() {
        1.0_f32.max(item.minimum)
    } else {
        1.0
    };
    let maximum = if item.maximum.is_nan() {
        f32::INFINITY
    } else {
        0.0_f32.max(item.maximum)
    };
    let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };

    if !has_length {
        return (1, minimum.max(0.0));
    }

    let share = if share.is_finite() {
        share.max(0.0)
    } else if share.is_sign_positive() {
        share
    } else {
        0.0
    };

    // A huge share asks for more tracks than make sense; `minimum >= 1.0` and `gap >= 0.0` prevent zero division.
    let count = clamped_cast(
        f64::from(((share + gap) / (minimum + gap)).floor()),
        1_usize,
        MAX_ADAPTIVE_TRACKS,
    );
    let size = maximum.min((share - gap * (count - 1) as f32) / count as f32);

    (count, size.max(0.0))
}

/// The space all of `tracks` take, with the spacing between them.
pub fn grid_tracks_length(tracks: &[GridTrack]) -> f32 {
    let mut length = 0.0;

    for (i, track) in tracks.iter().enumerate() {
        length += track.size;

        if i + 1 < tracks.len() {
            length += track.spacing;
        }
    }

    length
}
