//! What changed inside the content of each scroll view, for the tiles the view is drawn from.

use crate::display::damage::changed;
use crate::display::items::collect;
use crate::display::{Command, Scene, Scroll};
use elg_geometry::Rect;
use std::collections::{HashMap, HashSet};

/// The changes in the content of the scroll views of a frame, by scroll id.
///
/// Areas are in the content's own points: where the scroll offset puts the content, the viewport
/// and the window do not matter, so a change below the viewport is found too and a scroll that
/// only moved has none.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ScrollChanges {
    /// Every scroll id of the new scene, with the areas of its content that were added, removed or
    /// changed since the old scene. A scroll that is new has everything it holds.
    pub changed: HashMap<u64, Vec<Rect>>,
    /// Ids that more than one scroll of the new scene has. Their tiles cannot tell the scrolls
    /// apart, so they are not drawn from tiles.
    pub duplicates: HashSet<u64>,
}

/// Finds the changes in the content of each scroll view of `new` against the same scroll view of
/// `old`. Without an old scene every scroll's content counts as changed.
pub fn scroll_changes(old: Option<&Scene>, new: &Scene) -> ScrollChanges {
    scroll_changes_with(old, new, &|_| false)
}

/// Like [`scroll_changes`], and every command of the new scene's scroll views for which `extra`
/// is true counts as changed too, wherever the layers around it put it: text whose glyphs were not
/// ready when it was last drawn, for example.
pub fn scroll_changes_with(
    old: Option<&Scene>,
    new: &Scene,
    extra: &dyn Fn(&Command) -> bool,
) -> ScrollChanges {
    let now = scrolls_of(new);
    let before = old.map(scrolls_of).unwrap_or_default();

    let mut changes = ScrollChanges::default();
    let mut seen = HashSet::new();

    for scroll in &now {
        if !seen.insert(scroll.id) {
            changes.duplicates.insert(scroll.id);

            continue;
        }

        let previous = before.iter().find(|other| other.id == scroll.id);
        let areas = content_changes(
            previous.copied(),
            scroll,
            (new.scale, old.map(|o| o.scale)),
            extra,
        );

        changes.changed.insert(scroll.id, areas);
    }

    changes
}

fn content_changes(
    old: Option<&Scroll>,
    new: &Scroll,
    (scale, old_scale): (f32, Option<f32>),
    extra: &dyn Fn(&Command) -> bool,
) -> Vec<Rect> {
    let mut after = Vec::new();

    collect(&new.children, scale, &mut Vec::new(), &mut after);

    let mut before = Vec::new();

    if let (Some(old), Some(old_scale)) = (old, old_scale) {
        collect(&old.children, old_scale, &mut Vec::new(), &mut before);
    }

    let wanted = after.iter().filter(|item| extra(item.leaf));

    changed(&before, &after)
        .into_iter()
        .chain(wanted)
        .map(|item| item.drawn)
        .filter(|area| !area.is_empty())
        .collect()
}

/// The area a scroll view's content can draw in, in the content's own points: everything it draws,
/// seen or not.
pub fn content_bounds(scroll: &Scroll, scale: f32) -> Rect {
    let mut items = Vec::new();

    collect(&scroll.children, scale, &mut Vec::new(), &mut items);

    let mut bounds = items
        .iter()
        .map(|item| item.drawn)
        .filter(|area| !area.is_empty());

    let first = bounds.next().unwrap_or_default();

    bounds.fold(first, |all, area| all.union(area))
}

/// The scroll ids that more than one scroll view of `scene` has.
pub fn duplicate_scroll_ids(scene: &Scene) -> HashSet<u64> {
    let mut seen = HashSet::new();

    scrolls_of(scene)
        .into_iter()
        .filter(|scroll| !seen.insert(scroll.id))
        .map(|scroll| scroll.id)
        .collect()
}

/// Every scroll view in the scene, however deep, in painter's order.
fn scrolls_of(scene: &Scene) -> Vec<&Scroll> {
    let mut found = Vec::new();

    find(&scene.commands, &mut found);

    found
}

fn find<'a>(commands: &'a [Command], found: &mut Vec<&'a Scroll>) {
    for command in commands {
        match command {
            Command::Scroll(scroll) => {
                found.push(scroll);
                find(&scroll.children, found);
            }
            Command::Clip(clip) => find(&clip.children, found),
            Command::Layer(layer) => {
                find(&layer.children, found);

                if let Some(mask) = &layer.mask {
                    find(mask, found);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::RectCommand;
    use elg_geometry::{CornerRadii, Point, Size};
    use elg_paint::{Color, ShapeStyle};

    fn row(index: usize, color: Color) -> Command {
        Command::Rect(RectCommand {
            rect: Rect::new(0.0, 20.0 * index as f32, 100.0, 16.0),
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(color),
            border: Color::CLEAR,
            border_width: 0.0,
        })
    }

    fn scroll(id: u64, offset_y: f32, rows: &[Color]) -> Command {
        Command::Scroll(Scroll {
            id,
            viewport: Rect::new(0.0, 0.0, 100.0, 50.0),
            offset: Point::new(0.0, offset_y),
            children: rows.iter().enumerate().map(|(i, c)| row(i, *c)).collect(),
        })
    }

    fn scene(commands: Vec<Command>) -> Scene {
        Scene {
            size: Size::new(200.0, 200.0),
            scale: 1.0,
            background: Color::WHITE,
            commands,
        }
    }

    fn rows(count: usize) -> Vec<Color> {
        vec![Color::BLACK; count]
    }

    #[test]
    fn a_scroll_that_only_moved_has_no_changes() {
        let before = scene(vec![scroll(1, 0.0, &rows(10))]);
        let after = scene(vec![scroll(1, 60.0, &rows(10))]);
        let changes = scroll_changes(Some(&before), &after);

        assert_eq!(changes.changed[&1], Vec::<Rect>::new());
    }

    #[test]
    fn a_change_far_below_the_viewport_is_found() {
        let mut colors = rows(10);
        let before = scene(vec![scroll(1, 0.0, &colors)]);

        colors[8] = Color::WHITE;

        let after = scene(vec![scroll(1, 0.0, &colors)]);
        let changes = scroll_changes(Some(&before), &after);
        let areas = &changes.changed[&1];

        assert!(!areas.is_empty());
        assert!(
            areas
                .iter()
                .all(|a| a.min_y() >= 159.0 && a.max_y() <= 177.0)
        );
    }

    #[test]
    fn areas_are_in_the_contents_own_points() {
        let before = scene(vec![scroll(1, 40.0, &rows(10))]);
        let mut colors = rows(10);

        colors[1] = Color::WHITE;

        let after = scene(vec![scroll(1, 40.0, &colors)]);
        let changes = scroll_changes(Some(&before), &after);

        assert!(changes.changed[&1].contains(&Rect::new(-1.0, 19.0, 102.0, 18.0)));
    }

    #[test]
    fn a_new_scroll_has_everything_changed_and_a_gone_one_is_not_listed() {
        let before = scene(vec![scroll(1, 0.0, &rows(3))]);
        let after = scene(vec![scroll(2, 0.0, &rows(3))]);
        let changes = scroll_changes(Some(&before), &after);

        assert_eq!(changes.changed.len(), 1);
        assert_eq!(changes.changed[&2].len(), 3);
        assert!(scroll_changes(None, &after).changed[&2].len() == 3);
    }

    #[test]
    fn scrolls_inside_other_containers_and_scrolls_are_found_and_duplicates_named() {
        let inner = Command::Scroll(Scroll {
            id: 5,
            viewport: Rect::new(0.0, 0.0, 50.0, 50.0),
            offset: Point::default(),
            children: vec![row(0, Color::BLACK)],
        });
        let outer = Command::Scroll(Scroll {
            id: 4,
            viewport: Rect::new(0.0, 0.0, 100.0, 100.0),
            offset: Point::default(),
            children: vec![inner],
        });
        let again = scroll(4, 0.0, &rows(1));
        let changes = scroll_changes(None, &scene(vec![outer, again]));

        assert!(changes.changed.contains_key(&4));
        assert!(changes.changed.contains_key(&5));
        assert!(changes.duplicates.contains(&4));
        assert!(!changes.duplicates.contains(&5));
    }
}
