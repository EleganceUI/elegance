//! Visual guide overlays drawn over the inspected window: Firefox-style box model (padding,
//! border, content), stack spacing bands, grid track outlines, clip/scroll viewports, damage
//! flashes, and accessibility hit-box highlights.

use super::model::{DamageFlash, InspectorTab, OverlayOptions};
use elg_geometry::{Axis, CornerRadii, EdgeInsets, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand};
use elg_ui::{ElementId, InspectRow, InspectedTree, LayoutGuideKind};

/// Content-box colour for the selected element (DevTools sky blue).
const SELECTED: Color = Color::new(0.24, 0.56, 1.0, 1.0);

/// Content-box colour for the hovered element (while picking or hovering a tree row).
const HOVERED: Color = Color::new(1.0, 0.55, 0.2, 1.0);

/// Padding band tint (DevTools purple).
const PADDING_FILL: Color = Color::new(0.58, 0.44, 0.86, 0.28);
const PADDING_BORDER: Color = Color::new(0.58, 0.44, 0.86, 0.85);

/// Target-frame ghost outline when a layout animation is gliding.
const TARGET_GHOST: Color = Color::new(0.24, 0.82, 0.72, 0.85);

/// Stack gap band tint (magenta).
const STACK_GAP_FILL: Color = Color::new(0.92, 0.28, 0.56, 0.18);
const STACK_GAP_BORDER: Color = Color::new(0.92, 0.28, 0.56, 0.65);

/// Grid outline tint (indigo/violet).
const GRID_BORDER: Color = Color::new(0.62, 0.38, 0.96, 0.72);
const GRID_CELL_FILL: Color = Color::new(0.62, 0.38, 0.96, 0.08);

/// Clip / scroll viewport outline tint (cyan/teal).
const CLIP_BORDER: Color = Color::new(0.12, 0.76, 0.82, 0.85);

/// Partial renderer damage highlight (bright red-orange).
const DAMAGE_FILL: Color = Color::new(1.0, 0.28, 0.18, 0.22);
const DAMAGE_BORDER: Color = Color::new(1.0, 0.28, 0.18, 0.92);

/// Full-window redraw highlight (distinct vivid magenta so >70% full-redraw promotion stands out).
const FULL_DAMAGE_FILL: Color = Color::new(0.95, 0.18, 0.56, 0.12);
const FULL_DAMAGE_BORDER: Color = Color::new(0.95, 0.18, 0.56, 0.92);

/// Accessibility node highlight tint (emerald).
const ACCESS_COLOR: Color = Color::new(0.18, 0.78, 0.48, 1.0);

/// Fill opacity for element content highlights.
const FILL: f32 = 0.14;

/// Inputs needed to render all enabled inspector overlays for one frame.
pub(crate) struct OverlayInput<'a> {
    pub tree: &'a InspectedTree,
    pub rows: &'a [InspectRow],
    pub selected: Option<ElementId>,
    pub hovered: Option<ElementId>,
    pub selected_access: Option<u64>,
    pub tab: InspectorTab,
    pub opts: OverlayOptions,
    pub damage: &'a [DamageFlash],
}

/// Builds display-list commands for all active inspector overlays over the inspected window.
pub(crate) fn commands(input: &OverlayInput<'_>) -> Vec<Command> {
    let mut out = Vec::new();

    if input.opts.stack_guides {
        push_stack_guides(input.tree, input.rows, &mut out);
    }

    if input.opts.grid_guides {
        push_grid_guides(input.tree, input.rows, &mut out);
    }

    if input.opts.clip_bounds {
        push_clip_bounds(input.rows, &mut out);
    }

    if input.opts.damage_flash {
        for flash in input.damage {
            let alpha = flash.alpha.clamp(0.0, 1.0);
            if alpha <= 0.005 {
                continue;
            }
            if flash.full {
                push_rect(
                    &mut out,
                    flash.rect,
                    FULL_DAMAGE_FILL.with_opacity(FULL_DAMAGE_FILL.a * alpha),
                    FULL_DAMAGE_BORDER.with_opacity(FULL_DAMAGE_BORDER.a * alpha),
                    2.5,
                );
            } else {
                push_rect(
                    &mut out,
                    flash.rect,
                    DAMAGE_FILL.with_opacity(DAMAGE_FILL.a * alpha),
                    DAMAGE_BORDER.with_opacity(DAMAGE_BORDER.a * alpha),
                    2.0,
                );
            }
        }
    }

    if input.tab == InspectorTab::Accessibility {
        if let Some(access_id) = input.selected_access
            && let Some(rect) = input.tree.window_frame_of_access_id(access_id)
        {
            push_rect(
                &mut out,
                rect,
                ACCESS_COLOR.with_opacity(0.18),
                ACCESS_COLOR,
                2.0,
            );
        }
        return out;
    }

    if input.opts.box_model {
        for (id, color) in [(input.hovered, HOVERED), (input.selected, SELECTED)] {
            let Some(id) = id else {
                continue;
            };
            push_box_model(input.tree, input.rows, id, color, &mut out);
        }
    }

    out
}

fn push_box_model(
    tree: &InspectedTree,
    rows: &[InspectRow],
    id: ElementId,
    color: Color,
    out: &mut Vec<Command>,
) {
    let Some(rect) = tree.window_frame(id) else {
        return;
    };
    let row = rows.iter().find(|r| r.id == id);

    // If a layout animation is actively gliding, outline the target destination frame too.
    if let Some(target) = row.and_then(|r| r.target_frame)
        && ((target.x - rect.x).abs() > 0.5
            || (target.y - rect.y).abs() > 0.5
            || (target.width - rect.width).abs() > 0.5
            || (target.height - rect.height).abs() > 0.5)
    {
        push_rect(out, target, Color::CLEAR, TARGET_GHOST, 1.0);
    }

    if let Some(insets) = row.and_then(|r| r.info.metrics.padding) {
        push_padding_bands(out, rect, insets);
        let content = inset_rect(rect, insets);
        push_rect(out, content, color.with_opacity(FILL), color, 1.5);
        push_rect(out, rect, Color::CLEAR, PADDING_BORDER, 1.0);
    } else {
        push_rect(out, rect, color.with_opacity(FILL), color, 1.5);
    }
}

fn push_padding_bands(out: &mut Vec<Command>, outer: Rect, insets: EdgeInsets) {
    let top = insets.top.max(0.0).min(outer.height);
    let bottom = insets.bottom.max(0.0).min((outer.height - top).max(0.0));
    let leading = insets.leading.max(0.0).min(outer.width);
    let trailing = insets
        .trailing
        .max(0.0)
        .min((outer.width - leading).max(0.0));
    let mid_h = (outer.height - top - bottom).max(0.0);

    if top > 0.0 && outer.width > 0.0 {
        push_rect(
            out,
            Rect::new(outer.x, outer.y, outer.width, top),
            PADDING_FILL,
            Color::CLEAR,
            0.0,
        );
    }
    if bottom > 0.0 && outer.width > 0.0 {
        push_rect(
            out,
            Rect::new(
                outer.x,
                outer.y + outer.height - bottom,
                outer.width,
                bottom,
            ),
            PADDING_FILL,
            Color::CLEAR,
            0.0,
        );
    }
    if leading > 0.0 && mid_h > 0.0 {
        push_rect(
            out,
            Rect::new(outer.x, outer.y + top, leading, mid_h),
            PADDING_FILL,
            Color::CLEAR,
            0.0,
        );
    }
    if trailing > 0.0 && mid_h > 0.0 {
        push_rect(
            out,
            Rect::new(
                outer.x + outer.width - trailing,
                outer.y + top,
                trailing,
                mid_h,
            ),
            PADDING_FILL,
            Color::CLEAR,
            0.0,
        );
    }
}

fn inset_rect(rect: Rect, insets: EdgeInsets) -> Rect {
    let left = insets.leading.max(0.0);
    let top = insets.top.max(0.0);
    let width = (rect.width - left - insets.trailing.max(0.0)).max(0.0);
    let height = (rect.height - top - insets.bottom.max(0.0)).max(0.0);
    Rect::new(rect.x + left, rect.y + top, width, height)
}

fn push_stack_guides(tree: &InspectedTree, rows: &[InspectRow], out: &mut Vec<Command>) {
    for row in rows {
        let Some(LayoutGuideKind::Stack { axis, .. }) = row.info.metrics.guide else {
            continue;
        };
        let Some(container) = row.frame else {
            continue;
        };
        let child_frames: Vec<Rect> = tree
            .children(row.id)
            .into_iter()
            .filter_map(|child| tree.window_frame(child))
            .collect();

        for pair in child_frames.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let gap = match axis {
                Axis::Vertical => {
                    let y = a.y + a.height;
                    let h = b.y - y;
                    (h > 0.5).then_some(Rect::new(container.x, y, container.width, h))
                }
                Axis::Horizontal => {
                    let x = a.x + a.width;
                    let w = b.x - x;
                    (w > 0.5).then_some(Rect::new(x, container.y, w, container.height))
                }
            };
            if let Some(rect) = gap {
                push_rect(out, rect, STACK_GAP_FILL, STACK_GAP_BORDER, 0.75);
            }
        }
    }
}

fn push_grid_guides(tree: &InspectedTree, rows: &[InspectRow], out: &mut Vec<Command>) {
    for row in rows {
        let Some(LayoutGuideKind::Grid { .. }) = row.info.metrics.guide else {
            continue;
        };
        if let Some(frame) = row.frame {
            push_rect(out, frame, Color::CLEAR, GRID_BORDER, 1.25);
        }
        for child in tree.children(row.id) {
            if let Some(frame) = tree.window_frame(child) {
                push_rect(out, frame, GRID_CELL_FILL, GRID_BORDER, 0.75);
            }
        }
    }
}

fn push_clip_bounds(rows: &[InspectRow], out: &mut Vec<Command>) {
    for row in rows {
        if !(row.info.badges.clip || row.info.badges.scroll) {
            continue;
        }
        if let Some(frame) = row.frame {
            push_rect(out, frame, Color::CLEAR, CLIP_BORDER, 1.25);
        }
    }
}

fn push_rect(out: &mut Vec<Command>, rect: Rect, fill: Color, border: Color, border_width: f32) {
    if !(rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite())
        || rect.width < 0.0
        || rect.height < 0.0
    {
        return;
    }
    out.push(Command::Rect(RectCommand {
        rect,
        radii: CornerRadii::default(),
        fill: ShapeStyle::Color(fill),
        border,
        border_width,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::{Point, ProposedSize};
    use elg_ui::{EnvironmentValues, IntoView, LayoutExt, Mount, Text, TreeRef, VStack};

    #[test]
    fn a_mark_is_where_the_element_is_drawn_and_what_is_gone_has_none() {
        let tree = TreeRef::new();
        let view = VStack::new()
            .spacing(10)
            .child(Text::new("a").frame(40, 20).padding(8))
            .child(Text::new("b").frame(40, 20))
            .into_view();
        let mount = Mount::new(&tree, &view, EnvironmentValues::new());

        tree.place_settled(mount.root(), Point::default(), ProposedSize::default());

        let inspected = InspectedTree::new(&tree, mount.root());
        let rows = inspected.rows();
        let second = rows.last().expect("second text").id;
        let marks = commands(&OverlayInput {
            tree: &inspected,
            rows: &rows,
            selected: Some(second),
            hovered: None,
            selected_access: None,
            tab: InspectorTab::Inspector,
            opts: OverlayOptions::default(),
            damage: &[],
        });

        assert_eq!(marks.len(), 1);

        let Command::Rect(mark) = &marks[0] else {
            panic!("{marks:?}");
        };

        assert_eq!(Some(mark.rect), inspected.window_frame(second));
        assert_eq!(mark.border, SELECTED);
        assert_eq!(mark.border_width, 1.5);

        // Stack guides draw the gap between the two children of the VStack.
        let with_guides = commands(&OverlayInput {
            tree: &inspected,
            rows: &rows,
            selected: None,
            hovered: None,
            selected_access: None,
            tab: InspectorTab::Inspector,
            opts: OverlayOptions {
                stack_guides: true,
                ..OverlayOptions::default()
            },
            damage: &[],
        });
        assert!(!with_guides.is_empty());

        // Selecting the Padding element emits padding bands plus content & outer border.
        let padding_id = rows
            .iter()
            .find(|r| r.info.metrics.padding.is_some())
            .expect("padding row")
            .id;
        let padded = commands(&OverlayInput {
            tree: &inspected,
            rows: &rows,
            selected: Some(padding_id),
            hovered: None,
            selected_access: None,
            tab: InspectorTab::Inspector,
            opts: OverlayOptions::default(),
            damage: &[],
        });
        assert!(
            padded.len() >= 5,
            "expected padding bands + content: {padded:?}"
        );

        drop(mount);

        let after_drop = commands(&OverlayInput {
            tree: &inspected,
            rows: &[],
            selected: Some(second),
            hovered: None,
            selected_access: None,
            tab: InspectorTab::Inspector,
            opts: OverlayOptions::default(),
            damage: &[],
        });
        assert!(after_drop.is_empty());
    }
}
