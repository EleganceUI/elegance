//! What the last frame of the inspected window cost.

use elg_render::display::Command;

/// The cost of a frame, as a developer wants to know it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct FrameStats {
    /// Time to build the frame on the UI thread: layout and painting, in milliseconds.
    pub build_ms: f64,
    /// Elements in the tree.
    pub elements: usize,
    /// Commands of the display list, those inside clips, scrolls and layers included.
    pub commands: usize,
    pub glyphs: usize,
    pub paths: usize,
    /// Passes of the renderer that draw into an image of their own.
    pub layers: usize,
}

impl FrameStats {
    /// Counts what `commands` draw, into this.
    pub fn count(&mut self, commands: &[Command]) {
        for command in commands {
            self.commands += 1;

            match command {
                Command::Glyphs(run) => self.glyphs += run.glyphs.len(),
                Command::Path(_) => self.paths += 1,
                Command::Clip(clip) => self.count(&clip.children),
                Command::Scroll(scroll) => self.count(&scroll.children),
                Command::Layer(layer) => {
                    self.layers += 1;
                    self.count(&layer.children);

                    if let Some(mask) = &layer.mask {
                        self.count(mask);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::{CornerRadii, Point, Rect};
    use elg_paint::{Color, ShapeStyle};
    use elg_render::display::{Clip, Layer, RectCommand, Scroll};

    fn rect() -> Command {
        Command::Rect(RectCommand {
            rect: Rect::new(0.0, 0.0, 1.0, 1.0),
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(Color::BLACK),
            border: Color::CLEAR,
            border_width: 0.0,
        })
    }

    #[test]
    fn commands_are_counted_through_clips_scrolls_and_layers_with_their_masks() {
        let layer = Layer {
            bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
            opacity: 0.5,
            shadow: None,
            inner_shadow: None,
            blur: 0.0,
            blur_opaque: false,
            color_matrix: None,
            blend: elg_paint::BlendMode::default(),
            transform: None,
            children: vec![rect(), rect()],
            mask: Some(vec![rect()]),
        };
        let commands = vec![
            rect(),
            Command::Clip(Clip {
                rect: Rect::new(0.0, 0.0, 5.0, 5.0),
                radii: CornerRadii::default(),
                children: vec![
                    rect(),
                    Command::Scroll(Scroll {
                        id: 1,
                        viewport: Rect::new(0.0, 0.0, 5.0, 5.0),
                        offset: Point::default(),
                        children: vec![rect(), Command::Layer(Box::new(layer))],
                    }),
                ],
            }),
        ];
        let mut stats = FrameStats::default();

        stats.count(&commands);

        // rect, clip, rect, scroll, rect, layer, its two rects and its mask's one.
        assert_eq!(stats.commands, 9);
        assert_eq!(stats.layers, 1);
        assert_eq!((stats.glyphs, stats.paths), (0, 0));
    }

    #[test]
    fn an_empty_frame_costs_nothing() {
        let mut stats = FrameStats::default();

        stats.count(&[]);

        assert_eq!(stats, FrameStats::default());
    }
}
