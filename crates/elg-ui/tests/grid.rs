//! How grid tracks take their sizes, ported from the C++ tests of the same cases.

use elg_geometry::Alignment;
use elg_ui::{DEFAULT_STACK_SPACING, GridItem, GridTrack, grid_tracks_length, resolve_grid_tracks};

const INFINITY: f32 = f32::INFINITY;

fn tracks(items: &[GridItem], length: Option<f32>) -> Vec<GridTrack> {
    resolve_grid_tracks(items, length, None)
}

fn flexible() -> GridItem {
    GridItem::flexible_between(10.0, INFINITY)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-4 * b.abs().max(1.0)
}

#[track_caller]
fn assert_near(a: f32, b: f32) {
    assert!(near(a, b), "{a} is not {b}");
}

#[test]
fn fixed_tracks_take_their_size() {
    let t = tracks(&[GridItem::fixed(40.0), GridItem::fixed(60.0)], Some(500.0));

    assert_eq!(t.len(), 2);
    assert_near(t[0].size, 40.0);
    assert_near(t[1].size, 60.0);
    assert_near(grid_tracks_length(&t), 40.0 + DEFAULT_STACK_SPACING + 60.0);
}

#[test]
fn an_adaptive_item_becomes_at_most_ten_thousand_tracks() {
    // Far more than a count can hold, and a gap that cancels the minimum: too many to make.
    let huge = tracks(&[GridItem::adaptive_between(1.0, INFINITY)], Some(1e20));

    assert_eq!(huge.len(), 10_000);
    assert!(huge[0].size > 1.0);

    let gapless = GridItem::adaptive_between(1.0, INFINITY).spacing(-1.0);

    // Negative spacing is clamped to 0 rather than dividing by zero and spawning MAX_ADAPTIVE_TRACKS.
    assert_eq!(tracks(&[gapless], Some(500.0)).len(), 500);

    // As many as fit.
    assert!(tracks(&[GridItem::adaptive_between(1.0, INFINITY)], Some(100.0)).len() < 100);
}

#[test]
fn flexible_tracks_water_fill_without_over_or_underflowing() {
    let underflow = resolve_grid_tracks(
        &[
            GridItem::flexible_between(80.0, 200.0).spacing(0.0),
            GridItem::flexible_between(0.0, 10.0),
        ],
        Some(100.0),
        Some(0.0),
    );

    assert_near(underflow[0].size, 90.0);
    assert_near(underflow[1].size, 10.0);

    let overflow = resolve_grid_tracks(
        &[
            GridItem::flexible_between(0.0, 40.0).spacing(0.0),
            GridItem::flexible_between(70.0, 200.0),
        ],
        Some(100.0),
        Some(0.0),
    );

    assert_near(overflow[0].size, 30.0);
    assert_near(overflow[1].size, 70.0);
}

#[test]
fn flexible_tracks_share_what_fixed_ones_leave() {
    let t = tracks(
        &[
            GridItem::fixed(100.0).spacing(10.0),
            flexible().spacing(10.0),
            flexible(),
        ],
        Some(420.0),
    );

    assert_eq!(t.len(), 3);
    // (420 - 100 - 20) / 2
    assert_near(t[1].size, 150.0);
    assert_near(t[2].size, 150.0);
    assert_near(grid_tracks_length(&t), 420.0);
}

#[test]
fn flexible_tracks_respect_their_limits() {
    let t = tracks(
        &[
            GridItem::flexible_between(10.0, 50.0).spacing(0.0),
            flexible().spacing(0.0),
        ],
        Some(300.0),
    );

    // Capped, and the other takes the rest.
    assert_near(t[0].size, 50.0);
    assert_near(t[1].size, 250.0);

    let narrow = tracks(
        &[
            GridItem::flexible_between(120.0, INFINITY).spacing(0.0),
            flexible().spacing(0.0),
        ],
        Some(200.0),
    );

    // Its minimum.
    assert_near(narrow[0].size, 120.0);
    assert_near(narrow[1].size, 80.0);
}

#[test]
fn an_adaptive_item_makes_as_many_tracks_as_fit() {
    let t = tracks(
        &[GridItem::adaptive_between(150.0, INFINITY).spacing(10.0)],
        Some(500.0),
    );

    // 3 * 150 + 2 * 10 = 470 fits, and 4 do not.
    assert_eq!(t.len(), 3);
    assert_near(t[0].size, (500.0 - 20.0) / 3.0);
    assert_near(grid_tracks_length(&t), 500.0);

    let too_narrow = tracks(&[GridItem::adaptive_between(150.0, INFINITY)], Some(100.0));

    // Always at least one.
    assert_eq!(too_narrow.len(), 1);
    assert_near(too_narrow[0].size, 100.0);

    let capped = tracks(
        &[GridItem::adaptive_between(100.0, 120.0).spacing(0.0)],
        Some(500.0),
    );

    assert_eq!(capped.len(), 5);
    assert_near(capped[0].size, 100.0);
}

#[test]
fn without_a_length_tracks_take_their_ideal_sizes() {
    let t = tracks(
        &[
            GridItem::fixed(30.0),
            GridItem::flexible_between(40.0, INFINITY),
            GridItem::adaptive_between(80.0, INFINITY),
        ],
        None,
    );

    assert_eq!(t.len(), 3);
    assert_near(t[0].size, 30.0);
    assert_near(t[1].size, 40.0);
    assert_near(t[2].size, 80.0);

    // An infinite length is no length.
    let same = tracks(
        &[
            GridItem::fixed(30.0),
            GridItem::flexible_between(40.0, INFINITY),
        ],
        Some(INFINITY),
    );

    assert_near(same[1].size, 40.0);
}

#[test]
fn the_grids_spacing_is_the_default_between_tracks() {
    let items = [
        GridItem::adaptive_between(100.0, INFINITY),
        GridItem::fixed(50.0).spacing(4.0),
        GridItem::fixed(50.0),
    ];
    let t = resolve_grid_tracks(&items, Some(400.0), Some(20.0));

    // Adaptive tracks take the grid's, the others their own.
    assert_near(t[0].spacing, 20.0);
    assert_near(t[t.len() - 2].spacing, 4.0);
}

#[test]
fn no_items_is_one_flexible_track() {
    let t = resolve_grid_tracks(&[], Some(300.0), None);

    assert_eq!(t.len(), 1);
    assert_near(t[0].size, 300.0);
}

#[test]
fn track_alignment_carries_through() {
    let t = tracks(
        &[
            GridItem::fixed(50.0).alignment(Alignment::LEADING),
            GridItem::adaptive_between(40.0, INFINITY),
        ],
        Some(200.0),
    );

    assert_eq!(t[0].alignment, Some(Alignment::LEADING));
    assert_eq!(t.last().expect("a track").alignment, None);
}
