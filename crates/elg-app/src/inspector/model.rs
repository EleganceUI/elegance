//! What the inspector window shows and reads: the live element tree, search and category filters,
//! overlay guides, real-time performance telemetry, and accessibility snapshot.

use super::stats::FrameStats;
use crate::perf_overlay::PerfSnapshot;
use crate::window::WindowHandle;
use elg_geometry::{Point, Rect, Size};
use elg_reactive::{State, without_scope};
use elg_ui::{AccessNode, ElementId, InspectRow, InspectedTree, ScrollPosition};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// How long a renderer damage rectangle stays highlighted on the inspected window.
const DAMAGE_FLASH_DURATION: f64 = 0.45;

/// Top-level tabs in the DevTools window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum InspectorTab {
    #[default]
    Inspector,
    Performance,
    Accessibility,
}

/// Right-hand detail sub-tabs inside the Inspector tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DetailTab {
    #[default]
    Layout,
    Properties,
}

/// Quick category filters for the element tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TreeFilter {
    #[default]
    All,
    Stack,
    Grid,
    Scroll,
    Layer,
    Interactive,
    Animating,
}

impl TreeFilter {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Stack,
        Self::Grid,
        Self::Scroll,
        Self::Layer,
        Self::Interactive,
        Self::Animating,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Stack => "Stack",
            Self::Grid => "Grid",
            Self::Scroll => "Scroll",
            Self::Layer => "Layer",
            Self::Interactive => "Event",
            Self::Animating => "Anim",
        }
    }

    pub fn matches(self, row: &InspectRow) -> bool {
        let b = row.info.badges;
        match self {
            Self::All => true,
            Self::Stack => b.stack,
            Self::Grid => b.grid,
            Self::Scroll => b.scroll,
            Self::Layer => b.layer || b.clip,
            Self::Interactive => b.interactive,
            Self::Animating => b.animating || b.leaving,
        }
    }
}

/// Visual guide overlays drawn on top of the inspected window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OverlayOptions {
    pub box_model: bool,
    pub stack_guides: bool,
    pub grid_guides: bool,
    pub clip_bounds: bool,
    pub damage_flash: bool,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        Self {
            box_model: true,
            stack_guides: false,
            grid_guides: false,
            clip_bounds: false,
            damage_flash: false,
        }
    }
}

/// Flattened row of the Accessibility tree for display in the Accessibility tab.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AccessRow {
    pub id: u64,
    pub depth: usize,
    pub role: String,
    pub label: String,
    pub value: String,
    pub bounds: Rect,
    pub focusable: bool,
    pub focused: bool,
    pub disabled: bool,
}

/// Summary of the most recent renderer damage calculation for the inspected window.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct DamageSummary {
    pub rects: usize,
    pub area_pct: f32,
    pub full: bool,
}

/// Active damage rectangle drawn over the inspected window while damage tracking is enabled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DamageFlash {
    pub rect: Rect,
    pub full: bool,
    /// Remaining fade intensity in `0.0..=1.0`, easing smoothly to zero as the flash expires.
    pub alpha: f32,
}

/// A recently damaged region tracked until its flash expires.
#[derive(Debug, Clone, Copy, PartialEq)]
struct DamageRect {
    rect: Rect,
    full: bool,
    expires_at: f64,
}

/// The state of an inspector. Its states belong to no scope, as the window that reads them is not
/// made in one, and end with it.
pub(crate) struct Model {
    tree: InspectedTree,
    /// The title of the window that is inspected.
    pub title: String,
    /// Every element, as it was when it was last read.
    pub rows: State<Vec<InspectRow>>,
    /// The element that is selected, if it is still there.
    pub selected: State<Option<ElementId>>,
    /// The elements whose insides are folded.
    pub collapsed: State<HashSet<ElementId>>,
    /// Where the list of rows is scrolled to.
    pub scroll: ScrollPosition,
    /// Where the bottom breadcrumb bar is scrolled to.
    pub breadcrumb_scroll: ScrollPosition,
    /// Where the accessibility list is scrolled to.
    pub access_scroll: ScrollPosition,
    /// What the last frame of the window cost.
    pub stats: State<FrameStats>,
    /// The element that the pointer is over, while picking or hovering a tree row.
    pub hovered: State<Option<ElementId>>,
    /// Whether the next press in the inspected window picks the element that it is on.
    pub picking: State<bool>,
    /// Active top-level tab.
    pub tab: State<InspectorTab>,
    /// Active detail sub-tab in the Inspector view.
    pub detail_tab: State<DetailTab>,
    /// Live search query for filtering the element tree.
    pub search: State<String>,
    /// Active category filter pill for the element tree.
    pub filter: State<TreeFilter>,
    /// Live overlay guides drawn over the inspected window.
    pub overlay_opts: State<OverlayOptions>,
    /// Real-time F7 performance telemetry snapshot of the inspected window.
    pub perf: State<PerfSnapshot>,
    /// Whether live Performance tab updates are paused for inspection.
    pub perf_paused: State<bool>,
    /// Flattened accessibility snapshot rows of the inspected window.
    pub access_rows: State<Vec<AccessRow>>,
    /// Currently selected accessibility node id.
    pub selected_access: State<Option<u64>>,
    /// Latest renderer damage statistics (rect count, percentage of window area, full-redraw flag).
    pub damage_summary: State<DamageSummary>,
    /// Flag set by the Clear button in the Performance tab; consumed by `Run`.
    clear_perf_requested: Cell<bool>,
    /// Last observed window size in points, used to build accessibility snapshots on demand.
    last_window_size: Cell<Size>,
    /// Previous frame's app scene (without inspector overlays) used by `elg_render::display::damage_in`.
    prev_scene: RefCell<Option<elg_render::display::Scene>>,
    /// Currently flashing renderer damage rectangles.
    damage_rects: RefCell<Vec<DamageRect>>,
    /// The window that is inspected, which is asked for a frame when what is marked in it changes.
    target: RefCell<Option<WindowHandle>>,
}

impl Model {
    pub fn new(title: &str, tree: InspectedTree) -> Rc<Self> {
        let rows = tree.rows();
        let (
            rows,
            selected,
            collapsed,
            stats,
            hovered,
            picking,
            tab,
            detail_tab,
            search,
            filter,
            overlay_opts,
            perf,
            perf_paused,
            access_rows,
            selected_access,
            damage_summary,
        ) = without_scope(|| {
            (
                State::new(rows),
                State::new(None),
                State::new(HashSet::new()),
                State::new(FrameStats::default()),
                State::new(None),
                State::new(false),
                State::new(InspectorTab::Inspector),
                State::new(DetailTab::Layout),
                State::new(String::new()),
                State::new(TreeFilter::All),
                State::new(OverlayOptions::default()),
                State::new(PerfSnapshot::default()),
                State::new(false),
                State::new(Vec::new()),
                State::new(None),
                State::new(DamageSummary::default()),
            )
        });

        Rc::new(Self {
            tree,
            title: title.to_owned(),
            rows,
            selected,
            collapsed,
            scroll: ScrollPosition::new(),
            breadcrumb_scroll: ScrollPosition::new(),
            access_scroll: ScrollPosition::new(),
            stats,
            hovered,
            picking,
            tab,
            detail_tab,
            search,
            filter,
            overlay_opts,
            perf,
            perf_paused,
            access_rows,
            selected_access,
            damage_summary,
            clear_perf_requested: Cell::new(false),
            last_window_size: Cell::new(Size::new(800.0, 600.0)),
            prev_scene: RefCell::new(None),
            damage_rects: RefCell::new(Vec::new()),
            target: RefCell::new(None),
        })
    }

    /// The tree that is inspected.
    pub fn tree(&self) -> &InspectedTree {
        &self.tree
    }

    /// Says which window is inspected, which is drawn again when what is marked in it changes.
    pub fn set_target(&self, window: WindowHandle) {
        *self.target.borrow_mut() = Some(window);
    }

    pub fn redraw_target(&self) {
        if let Some(window) = self.target.borrow().as_ref() {
            window.request_frame();
        }
    }

    pub fn set_window_size(&self, size: Size) {
        self.last_window_size.set(size);
    }

    /// Switches the active DevTools tab, refreshing the accessibility tree on demand when chosen.
    pub fn select_tab(&self, tab: InspectorTab) {
        if self.tab.peek() != tab {
            self.tab.set(tab);
            if tab == InspectorTab::Accessibility {
                self.refresh_access(self.last_window_size.get());
            }
            self.redraw_target();
        }
    }

    pub fn select_detail_tab(&self, tab: DetailTab) {
        if self.detail_tab.peek() != tab {
            self.detail_tab.set(tab);
        }
    }

    pub fn set_filter(&self, filter: TreeFilter) {
        if self.filter.peek() != filter {
            self.filter.set(filter);
        }
    }

    pub fn update_overlay(&self, edit: impl FnOnce(&mut OverlayOptions)) {
        let mut opts = self.overlay_opts.peek();
        edit(&mut opts);
        if self.overlay_opts.peek() != opts {
            if !opts.damage_flash {
                *self.prev_scene.borrow_mut() = None;
                self.damage_rects.borrow_mut().clear();
                self.damage_summary.set(DamageSummary::default());
            }
            self.overlay_opts.set(opts);
            self.redraw_target();
        }
    }

    pub fn set_perf(&self, snapshot: PerfSnapshot) {
        if self.perf_paused.peek() {
            return;
        }
        if self.perf.peek_with(|prev| *prev != snapshot) {
            self.perf.set(snapshot);
        }
    }

    pub fn toggle_perf_paused(&self) {
        self.perf_paused.set(!self.perf_paused.peek());
    }

    pub fn request_clear_perf(&self) {
        self.clear_perf_requested.set(true);
        let adapter = self.perf.peek_with(|p| p.adapter.clone());
        let refresh_hz = self.perf.peek_with(|p| p.refresh_hz);
        self.perf.set(PerfSnapshot {
            adapter,
            refresh_hz,
            ..PerfSnapshot::default()
        });
    }

    pub fn take_clear_perf(&self) -> bool {
        self.clear_perf_requested.replace(false)
    }

    pub fn select_access(&self, id: Option<u64>) {
        if self.selected_access.peek() != id {
            self.selected_access.set(id);
            self.redraw_target();
        }
    }

    /// Reads the tree again. What was selected or folded and is gone is forgotten: an element is
    /// named by its id, which says that it is not there any more.
    pub fn refresh(&self) {
        let rows = self.tree.rows();
        let live_ids: HashSet<ElementId> = rows.iter().map(|row| row.id).collect();

        if let Some(selected) = self.selected.peek()
            && !live_ids.contains(&selected)
        {
            self.selected.set(None);
        }

        let prune = self
            .collapsed
            .peek_with(|collapsed| collapsed.iter().any(|id| !live_ids.contains(id)));

        if prune {
            self.collapsed.update(|collapsed| {
                collapsed.retain(|id| live_ids.contains(id));
            });
        }

        // Skip notifying subscribers when nothing in the inspected tree changed.
        if self.rows.peek_with(|prev| *prev != rows) {
            self.rows.set(rows);
        }
    }

    /// Rebuilds the flattened accessibility tree snapshot for the Accessibility tab.
    pub fn refresh_access(&self, size: Size) {
        self.last_window_size.set(size);
        let rows = self
            .tree
            .accessibility_snapshot(&self.title, size)
            .map(|snapshot| flatten_access(&snapshot.nodes, snapshot.focus))
            .unwrap_or_default();

        if let Some(selected) = self.selected_access.peek()
            && !rows.iter().any(|row| row.id == selected)
        {
            self.selected_access.set(None);
        }

        if self.access_rows.peek_with(|prev| *prev != rows) {
            self.access_rows.set(rows);
        }
    }

    /// Computes real renderer damage rectangles (`elg_render::display::damage_in`) between the
    /// previous app scene and `scene` (captured before inspector overlays are added) and refreshes
    /// the active damage flash list and summary stats.
    pub fn record_damage(
        &self,
        scene: &elg_render::display::Scene,
        pixel_size: (u32, u32),
        now: f64,
    ) {
        let mut flashes = self.damage_rects.borrow_mut();
        flashes.retain(|entry| entry.expires_at > now);

        let mut prev_slot = self.prev_scene.borrow_mut();
        let Some(prev) = prev_slot.as_ref() else {
            // Seed the first frame after enabling damage tracking as the baseline so toggling the
            // setting itself does not falsely flash the whole window.
            *prev_slot = Some(scene.clone());
            return;
        };

        let dmg = elg_render::display::damage_in(Some(prev), scene, &[], pixel_size);
        *prev_slot = Some(scene.clone());
        drop(prev_slot);

        if dmg.is_empty() {
            return;
        }

        let window_area = u64::from(pixel_size.0).saturating_mul(u64::from(pixel_size.1));
        let area_pct = if window_area > 0 {
            ((dmg.area() as f64 / window_area as f64) * 100.0).min(100.0) as f32
        } else {
            0.0
        };
        let full = dmg.rects.len() == 1
            && dmg.rects[0].x == 0
            && dmg.rects[0].y == 0
            && dmg.rects[0].width == pixel_size.0
            && dmg.rects[0].height == pixel_size.1;

        let summary = DamageSummary {
            rects: dmg.rects.len(),
            area_pct,
            full,
        };
        if self.damage_summary.peek() != summary {
            self.damage_summary.set(summary);
        }

        let scale = if scene.scale.is_finite() && scene.scale > 0.0 {
            scene.scale
        } else {
            1.0
        };
        let expires_at = now + DAMAGE_FLASH_DURATION;

        for px in &dmg.rects {
            let rect = Rect::new(
                px.x as f32 / scale,
                px.y as f32 / scale,
                px.width as f32 / scale,
                px.height as f32 / scale,
            );
            // Refresh an existing matching rect instead of stacking translucent duplicates.
            if let Some(existing) = flashes
                .iter_mut()
                .find(|entry| entry.rect == rect && entry.full == full)
            {
                existing.expires_at = expires_at;
            } else {
                flashes.push(DamageRect {
                    rect,
                    full,
                    expires_at,
                });
            }
        }

        if flashes.len() > 32 {
            let drain = flashes.len() - 32;
            flashes.drain(0..drain);
        }
    }

    pub fn active_damage(&self, now: f64) -> Vec<DamageFlash> {
        let mut flashes = self.damage_rects.borrow_mut();
        flashes.retain(|entry| entry.expires_at > now);
        flashes
            .iter()
            .map(|entry| {
                let remaining = ((entry.expires_at - now) / DAMAGE_FLASH_DURATION).clamp(0.0, 1.0);
                // Smooth quadratic fade-out from full intensity to invisible.
                let alpha = (remaining * remaining) as f32;
                DamageFlash {
                    rect: entry.rect,
                    full: entry.full,
                    alpha,
                }
            })
            .collect()
    }

    pub fn has_active_damage(&self, now: f64) -> bool {
        self.damage_rects
            .borrow()
            .iter()
            .any(|entry| entry.expires_at > now)
    }

    /// Drops expired damage flashes and returns true if any expired (so the target window redraws
    /// to clear the stale highlight).
    pub fn prune_expired_damage(&self, now: f64) -> bool {
        let mut flashes = self.damage_rects.borrow_mut();
        let before = flashes.len();
        flashes.retain(|entry| entry.expires_at > now);
        flashes.len() < before
    }

    pub fn next_damage_expiry(&self) -> Option<f64> {
        self.damage_rects
            .borrow()
            .iter()
            .map(|entry| entry.expires_at)
            .min_by(f64::total_cmp)
    }

    /// Starts picking, or stops it. What was hovered is let go.
    pub fn set_picking(&self, picking: bool) {
        self.picking.set(picking);
        self.hover(None);
    }

    /// The element that the pointer is over, if it changed.
    pub fn hover(&self, id: Option<ElementId>) {
        if self.hovered.peek() != id {
            self.hovered.set(id);
            self.redraw_target();
        }
    }

    /// Makes the element visible in the tree: what it is inside is unfolded, and the list is
    /// scrolled to it.
    pub fn reveal(&self, id: ElementId) {
        let above = self.tree.ancestors(id);
        let needs_unfold = self
            .collapsed
            .peek_with(|collapsed| above.iter().any(|ancestor| collapsed.contains(ancestor)));

        if needs_unfold {
            self.collapsed.update(|collapsed| {
                for ancestor in &above {
                    collapsed.remove(ancestor);
                }
            });
        }

        self.scroll.scroll_to(id);
    }

    pub fn select(&self, id: Option<ElementId>) {
        self.selected.set(id);
        self.breadcrumb_scroll
            .scroll_to_offset(Point::new(f32::INFINITY, 0.0), false);
        self.redraw_target();
    }

    /// Folds the element, or unfolds it.
    pub fn toggle(&self, id: ElementId) {
        self.collapsed.update(|collapsed| {
            if !collapsed.remove(&id) {
                collapsed.insert(id);
            }
        });
    }

    pub fn is_collapsed(&self, id: ElementId) -> bool {
        self.collapsed.with(|collapsed| collapsed.contains(&id))
    }

    /// The row of the element that is selected.
    pub fn selected_row(&self) -> Option<InspectRow> {
        let selected = self.selected.get()?;

        self.rows
            .with(|rows| rows.iter().find(|row| row.id == selected).cloned())
    }

    /// Ancestor chain from root to the selected element for the bottom breadcrumb bar.
    pub fn breadcrumbs(&self) -> Vec<(ElementId, String)> {
        let Some(selected) = self.selected.get() else {
            return Vec::new();
        };
        let mut chain = self.tree.ancestors(selected);
        chain.push(selected);

        self.rows.with(|rows| {
            let names: HashMap<ElementId, &str> = rows
                .iter()
                .map(|row| (row.id, row.info.name.as_str()))
                .collect();

            chain
                .into_iter()
                .filter_map(|id| names.get(&id).map(|name| (id, (*name).to_owned())))
                .collect()
        })
    }

    /// Moves tree selection up or down by `delta` within the currently visible filtered rows.
    pub fn move_selection(&self, delta: isize) {
        let visible = self.peek_visible_rows();
        if visible.is_empty() {
            return;
        }
        let target = match self
            .selected
            .peek()
            .and_then(|id| visible.iter().position(|r| r.id == id))
        {
            Some(pos) => {
                let next = (pos as isize + delta).clamp(0, visible.len() as isize - 1) as usize;
                visible[next].id
            }
            None => {
                if delta >= 0 {
                    visible[0].id
                } else {
                    visible[visible.len() - 1].id
                }
            }
        };

        self.select(Some(target));
        self.scroll.scroll_to(target);
    }

    /// Left arrow: collapses the selected element if expanded, otherwise selects its parent.
    pub fn collapse_or_parent(&self) {
        let Some(id) = self.selected.peek() else {
            return;
        };
        let has_children = self.rows.peek_with(|rows| {
            rows.iter()
                .find(|row| row.id == id)
                .is_some_and(|row| row.children > 0)
        });
        let collapsed = self.collapsed.peek_with(|set| set.contains(&id));

        if has_children && !collapsed {
            self.toggle(id);
        } else if let Some(&parent) = self.tree.ancestors(id).last() {
            self.select(Some(parent));
            self.scroll.scroll_to(parent);
        }
    }

    /// Right arrow: expands the selected element if collapsed, otherwise selects its first child.
    pub fn expand_or_child(&self) {
        let Some(id) = self.selected.peek() else {
            return;
        };
        let collapsed = self.collapsed.peek_with(|set| set.contains(&id));

        if collapsed {
            self.toggle(id);
            return;
        }

        if let Some(&first_child) = self.tree.children(id).first() {
            self.select(Some(first_child));
            self.scroll.scroll_to(first_child);
        }
    }

    fn peek_visible_rows(&self) -> Vec<InspectRow> {
        let query = self.search.peek();
        let filter = self.filter.peek();
        self.rows.peek_with(|rows| {
            self.collapsed
                .peek_with(|collapsed| filtered_visible_rows(rows, collapsed, &query, filter))
        })
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        self.rows.dispose();
        self.selected.dispose();
        self.collapsed.dispose();
        self.stats.dispose();
        self.hovered.dispose();
        self.picking.dispose();
        self.tab.dispose();
        self.detail_tab.dispose();
        self.search.dispose();
        self.filter.dispose();
        self.overlay_opts.dispose();
        self.perf.dispose();
        self.perf_paused.dispose();
        self.access_rows.dispose();
        self.selected_access.dispose();
        self.damage_summary.dispose();
    }
}

/// Flattens an accessibility node list into depth-first display rows.
pub(crate) fn flatten_access(nodes: &[AccessNode], focus: u64) -> Vec<AccessRow> {
    if nodes.is_empty() {
        return Vec::new();
    }
    let by_id: HashMap<u64, &AccessNode> = nodes.iter().map(|n| (n.id, n)).collect();
    let mut out = Vec::with_capacity(nodes.len());
    let mut visited = HashSet::with_capacity(nodes.len());

    fn walk(
        id: u64,
        depth: usize,
        focus: u64,
        by_id: &HashMap<u64, &AccessNode>,
        visited: &mut HashSet<u64>,
        out: &mut Vec<AccessRow>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let Some(node) = by_id.get(&id) else {
            return;
        };
        out.push(AccessRow {
            id: node.id,
            depth,
            role: format!("{:?}", node.info.role),
            label: node.info.label.clone(),
            value: node.info.value.clone(),
            bounds: node.bounds,
            focusable: node.info.can_focus,
            focused: node.id == focus,
            disabled: node.info.disabled,
        });
        for &child in &node.children {
            walk(child, depth + 1, focus, by_id, visited, out);
        }
    }

    walk(nodes[0].id, 0, focus, &by_id, &mut visited, &mut out);
    out
}

/// The rows that are shown: all of them but what is inside an element that is folded.
pub fn visible_rows(rows: &[InspectRow], collapsed: &HashSet<ElementId>) -> Vec<InspectRow> {
    let mut shown = Vec::with_capacity(rows.len());
    // The depth of the folded element whose insides are being skipped.
    let mut skipping: Option<usize> = None;

    for row in rows {
        if let Some(depth) = skipping {
            if row.depth > depth {
                continue;
            }

            skipping = None;
        }

        shown.push(row.clone());

        if collapsed.contains(&row.id) {
            skipping = Some(row.depth);
        }
    }

    shown
}

/// Applies the live search query and category filter to the tree. When neither is active,
/// collapses folded subtrees identically to [`visible_rows`]. When a filter or search query is
/// active, retains matching rows together with their ancestor chain so hierarchy remains visible.
pub(crate) fn filtered_visible_rows(
    rows: &[InspectRow],
    collapsed: &HashSet<ElementId>,
    query: &str,
    filter: TreeFilter,
) -> Vec<InspectRow> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() && filter == TreeFilter::All {
        return visible_rows(rows, collapsed);
    }

    let mut include = vec![false; rows.len()];
    let mut stack: Vec<(usize, usize)> = Vec::new();

    for (idx, row) in rows.iter().enumerate() {
        while stack.last().is_some_and(|&(depth, _)| depth >= row.depth) {
            stack.pop();
        }

        if filter.matches(row) && matches_query(row, &needle) {
            include[idx] = true;
            for &(_, ancestor_idx) in &stack {
                include[ancestor_idx] = true;
            }
        }

        stack.push((row.depth, idx));
    }

    rows.iter()
        .enumerate()
        .filter(|(idx, _)| include[*idx])
        .map(|(_, row)| row.clone())
        .collect()
}

fn matches_query(row: &InspectRow, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if row.info.name.to_ascii_lowercase().contains(needle)
        || row.info.detail.to_ascii_lowercase().contains(needle)
    {
        return true;
    }
    row.info.properties.iter().any(|(k, v)| {
        k.to_ascii_lowercase().contains(needle) || v.to_ascii_lowercase().contains(needle)
    })
}

/// The lines of the panel that tells of one element: what it is, where, and what it says of itself.
pub fn details_of(row: &InspectRow) -> Vec<(String, String)> {
    let mut lines = vec![("view".to_owned(), row.info.name.clone())];

    if !row.info.detail.is_empty() {
        lines.push(("detail".to_owned(), row.info.detail.clone()));
    }

    lines.push((
        "frame".to_owned(),
        row.frame.map_or_else(
            || "not placed".to_owned(),
            |frame| {
                format!(
                    "{:.1}, {:.1}  {:.1} × {:.1}",
                    frame.x, frame.y, frame.width, frame.height
                )
            },
        ),
    ));
    lines.push((
        "proposed".to_owned(),
        row.proposal.map_or_else(
            || "nothing yet".to_owned(),
            |proposal| {
                let side = |length: Option<f32>| {
                    length.map_or_else(|| "none".to_owned(), |length| format!("{length:.1}"))
                };

                format!("{} × {}", side(proposal.width), side(proposal.height))
            },
        ),
    ));
    lines.push(("children".to_owned(), row.children.to_string()));

    for (name, value) in &row.info.properties {
        lines.push(((*name).to_owned(), value.clone()));
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::{ProposedSize, Rect};
    use elg_ui::{Inspection, IntoView, Text, TreeRef, VStack};

    /// A tree of two stacks and three texts, and its rows. The mount is kept as long as they are read.
    fn rows() -> (elg_ui::Mount, Vec<InspectRow>) {
        let tree = TreeRef::new();
        let view = VStack::new()
            .child(VStack::new().child(Text::new("a")).child(Text::new("b")))
            .child(Text::new("c"))
            .into_view();
        let mount = elg_ui::Mount::new(&tree, &view, elg_ui::EnvironmentValues::new());

        tree.place_settled(
            mount.root(),
            elg_geometry::Point::default(),
            ProposedSize::default(),
        );

        let found = InspectedTree::new(&tree, mount.root()).rows();

        (mount, found)
    }

    #[test]
    fn what_is_inside_a_folded_element_is_not_shown_and_the_rest_is() {
        let (_mount, rows) = rows();
        let names: Vec<&str> = rows.iter().map(|row| row.info.detail.as_str()).collect();

        assert_eq!(names, ["", "", "a", "b", "c"]);

        // Folding the inner stack hides a and b.
        let inner = rows[1].id;
        let shown = visible_rows(&rows, &HashSet::from([inner]));
        let details: Vec<&str> = shown.iter().map(|row| row.info.detail.as_str()).collect();

        assert_eq!(details, ["", "", "c"]);

        // Folding the root hides everything under it.
        assert_eq!(visible_rows(&rows, &HashSet::from([rows[0].id])).len(), 1);
        assert_eq!(visible_rows(&rows, &HashSet::new()).len(), 5);
    }

    #[test]
    fn search_and_category_filters_keep_matching_rows_with_their_ancestors() {
        let (_mount, rows) = rows();

        // Searching "b" keeps the outer VStack -> inner VStack -> Text("b").
        let matched = filtered_visible_rows(&rows, &HashSet::new(), "b", TreeFilter::All);
        let details: Vec<&str> = matched.iter().map(|r| r.info.detail.as_str()).collect();
        assert_eq!(details, ["", "", "b"]);

        // Filtering by Stack keeps only the two VStack containers.
        let stacks = filtered_visible_rows(&rows, &HashSet::new(), "", TreeFilter::Stack);
        assert_eq!(stacks.len(), 2);
        assert!(stacks.iter().all(|r| r.info.badges.stack));
    }

    #[test]
    fn a_row_is_told_of_in_lines_of_what_it_is_where_it_is_and_what_it_says() {
        let mut info = Inspection {
            name: "Text".to_owned(),
            detail: "Hello".to_owned(),
            ..Inspection::default()
        };

        info.property("line limit", "none");

        let row = InspectRow {
            id: rows().1[0].id,
            key: 1,
            depth: 0,
            children: 0,
            info,
            frame: Some(Rect::new(1.0, 2.0, 30.0, 10.0)),
            target_frame: Some(Rect::new(1.0, 2.0, 30.0, 10.0)),
            proposal: Some(ProposedSize {
                width: Some(100.0),
                height: None,
            }),
        };
        let lines = details_of(&row);

        assert_eq!(lines[0], ("view".to_owned(), "Text".to_owned()));
        assert_eq!(lines[1], ("detail".to_owned(), "Hello".to_owned()));
        assert_eq!(lines[2].1, "1.0, 2.0  30.0 × 10.0");
        assert_eq!(lines[3].1, "100.0 × none");
        assert_eq!(lines[4], ("children".to_owned(), "0".to_owned()));
        assert_eq!(lines[5], ("line limit".to_owned(), "none".to_owned()));
    }

    #[test]
    fn what_is_selected_or_folded_and_is_gone_is_forgotten_by_a_refresh() {
        let tree = TreeRef::new();
        let view = VStack::new().child(Text::new("a")).into_view();
        let mount = elg_ui::Mount::new(&tree, &view, elg_ui::EnvironmentValues::new());
        let model = Model::new("T", InspectedTree::new(&tree, mount.root()));
        let rows = model.rows.get();

        model.select(Some(rows[1].id));
        model.toggle(rows[0].id);

        assert_eq!(model.selected_row().map(|row| row.id), Some(rows[1].id));
        assert!(model.is_collapsed(rows[0].id));

        // The mount ends, and its elements go.
        drop(mount);
        model.refresh();

        assert_eq!(model.selected.get(), None);
        assert!(model.collapsed.get().is_empty());
    }

    #[test]
    fn breadcrumbs_and_keyboard_navigation_follow_tree_hierarchy() {
        let tree = TreeRef::new();
        let view = VStack::new()
            .child(VStack::new().child(Text::new("a")).child(Text::new("b")))
            .child(Text::new("c"))
            .into_view();
        let mount = elg_ui::Mount::new(&tree, &view, elg_ui::EnvironmentValues::new());
        let model = Model::new("T", InspectedTree::new(&tree, mount.root()));
        let rows = model.rows.get();

        model.select(Some(rows[2].id));
        let crumbs: Vec<String> = model
            .breadcrumbs()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        assert_eq!(crumbs, ["VStack", "VStack", "Text"]);

        model.move_selection(1);
        assert_eq!(model.selected.get(), Some(rows[3].id));

        model.collapse_or_parent();
        assert_eq!(model.selected.get(), Some(rows[1].id));

        model.collapse_or_parent();
        assert!(model.is_collapsed(rows[1].id));

        model.expand_or_child();
        assert!(!model.is_collapsed(rows[1].id));
    }
}
