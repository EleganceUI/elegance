//! The tooltip that shows the whole of a text that was cut with an ellipsis.

use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::ext::LayoutExt;
use crate::floating::tooltip::{TooltipAroundKey, tooltip_near};
use crate::layout::frame::Length;
use crate::text::Text;
use crate::text::typography::TruncationTooltipKey;
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use crate::view::{IntoView, LowerContext};
use elg_reactive::{ScopeRef, State, current_scope_ref, untrack};
use std::rc::Rc;

/// How wide it gets, in points. What is longer wraps.
const MAX_WIDTH: f32 = 400.0;

/// What a text shows the whole of itself with.
///
/// The tooltip is made when it is first wanted, and ends with the text: a text that is not cut, or that the pointer
/// never rests on, has none.
pub(super) struct WholeText {
    tree: WeakTreeRef,
    environment: EnvironmentValues,
    /// The scope of the text.
    owner: Option<ScopeRef>,
    tooltip: Option<WholeTooltip>,
}

#[derive(Clone, Copy)]
struct WholeTooltip {
    shown: State<bool>,
    text: State<String>,
}

impl WholeText {
    /// For the text that is being made in `context`.
    pub(super) fn new(context: &LowerContext) -> Self {
        Self {
            tree: context.tree().downgrade(),
            environment: context.environment().clone(),
            owner: current_scope_ref(),
            tooltip: None,
        }
    }

    /// The text is in `environment` now.
    pub(super) fn move_to(&mut self, environment: &EnvironmentValues) {
        self.environment = environment.clone();
    }

    /// Shows `text` near the element `id`, unless it is not to, or a tooltip around it shows already.
    pub(super) fn show(&mut self, id: ElementId, text: String) {
        let wanted = untrack(|| {
            self.environment.get::<TruncationTooltipKey>()
                && !self.environment.get::<TooltipAroundKey>()
        });

        if !wanted {
            return;
        }

        if self.tooltip.is_none() {
            self.tooltip = self.make(id);
        }

        if let Some(tooltip) = self.tooltip {
            tooltip.text.set(text);
            tooltip.shown.set(true);
        }
    }

    pub(super) fn hide(&self) {
        if let Some(tooltip) = self.tooltip {
            tooltip.shown.set(false);
        }
    }

    /// The text says something else now, which a tooltip that is open says too.
    pub(super) fn changed(&self, text: &str) {
        if let Some(tooltip) = self.tooltip
            && tooltip.shown.peek()
        {
            tooltip.text.set(text.to_owned());
        }
    }

    fn make(&self, id: ElementId) -> Option<WholeTooltip> {
        let tree: TreeRef = self.tree.upgrade()?;
        let context = LowerContext::new(tree, self.environment.clone());

        self.owner.as_ref()?.run(|| {
            let tooltip = WholeTooltip {
                shown: State::new(false),
                text: State::new(String::new()),
            };
            let content = move || {
                // The limit that cut the text may be that of the environment, which is also the tooltip's.
                Text::new(Prop::from_fn(move || tooltip.text.get()))
                    .line_limit(0)
                    .frame_with(|frame| frame.width(Length::Hug).max_width(MAX_WIDTH))
                    .into_view()
            };

            tooltip_near(&context, id, tooltip.shown, Rc::new(content));

            tooltip
        })
    }
}
