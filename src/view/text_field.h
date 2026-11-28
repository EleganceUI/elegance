// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_VIEW_TEXT_FIELD_H
#define ELG_VIEW_TEXT_FIELD_H

// TextField and TextArea (design.md §11): a TextEditor holds the editing state; a
// TextEditorElement draws it where the style puts the field; the TextFieldElement around the
// style's body is the focusable control that takes the input.

#include "text/styled_layout.h"
#include "text/text_layout.h"
#include "text/text_system.h"
#include "view/element.h"
#include "view/focus.h"
#include "view/styled_draw.h"
#include "view/window_services.h"

#include <elg/environment.h>
#include <elg/events.h>
#include <elg/reactive.h>
#include <elg/text.h>

#include <cstddef>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace elg::detail {

class TextEditorElement;

// The editable text: the text (synced with the binding), caret and selection (byte offsets on
// cluster boundaries), the IME composition, undo history (none in a secure field), and its styled, wrapped layout.
//
// What's shown can differ from the text: spans with a label (TextFieldOptions::styler) show the
// label and are edited as one unit, and secure fields show a bullet per character. Segments map
// between the two; the caret and selection live in the text, drawing works in what's shown.
class TextEditor {
public:
    // `area`: a TextArea (Enter starts a new line, and it takes the height it's offered).
    TextEditor(TextSystem& text, Binding<std::string> binding, std::function<void()> on_submit,
               WindowServices* services, FocusManager* focus, EnvironmentValues environment, bool area = false);
    // A secure field overwrites its text and the earlier texts when it goes (ELGSPEC-0043.R4).
    ~TextEditor();
    TextEditor(const TextEditor&) = delete;
    TextEditor& operator=(const TextEditor&) = delete;
    TextEditor(TextEditor&&) = default;
    TextEditor& operator=(TextEditor&&) = delete; // it would drop the secret of the editor it assigns to

    // TextFieldOptions (and TextAreaOptions) as they change.
    void set_placeholder(std::string placeholder);
    void set_secure(bool secure);
    void set_line_limit(int lines);
    void set_styler(std::function<std::vector<TextSpan>(std::string_view)> styler);
    void set_font(const Font& font);
    // Where the text is shown (fonts and colors come from there).
    void set_environment(EnvironmentValues environment) { environment_ = std::move(environment); }
    // The binding changed from outside (not by editing).
    void set_text(std::string value);
    // Assistive technology: the text (empty for secure fields), the placeholder, and replacing it.
    [[nodiscard]] std::string accessible_text() const { return secure_ ? std::string() : text_; }
    [[nodiscard]] const std::string& placeholder() const noexcept { return placeholder_; }
    [[nodiscard]] bool secure() const noexcept { return secure_; }
    [[nodiscard]] bool area() const noexcept { return area_; }
    void replace_all(std::string value);

    // Input, from the TextFieldElement.
    EventResult key(const KeyEvent& event);
    EventResult text_input(const TextInputEvent& event);
    EventResult pointer(const PointerEvent& event);
    void focus_changed(bool focused);
    // Wheel and trackpad scrolling through more lines than show; unconsumed at the ends.
    EventResult scroll(const ScrollEvent& event);

    // Layout and drawing, from the TextEditorElement.
    void attach(TextEditorElement* element) noexcept { element_ = element; }
    [[nodiscard]] TextEditorElement* attached() const noexcept { return element_; }
    [[nodiscard]] Size measure(ProposedSize proposal) const;
    // Lays it out in `frame`; true when what it draws changed (its lines, how far it's scrolled).
    bool arranged(Rect frame);
    void paint(DisplayList& list, Rect frame) const;
    // What it draws changed (an event it handled, its focus): its element paints again.
    void drawing_changed() const;

private:
    struct Snapshot {
        std::string text;
        std::size_t caret;
        std::size_t anchor;
    };
    // A stretch of the text and how it's shown; atomic ones (labels, bullets) can't be entered.
    struct Segment {
        std::size_t text_begin;
        std::size_t text_end;
        std::size_t shown_begin;
        std::size_t shown_end;
        bool atomic;
    };

    [[nodiscard]] bool enabled() const;
    // Secure fields are one line.
    [[nodiscard]] bool multiline() const noexcept { return !secure_ && (area_ || max_lines_ > 1); }
    [[nodiscard]] bool composing() const noexcept { return !composition_.empty(); }
    [[nodiscard]] std::size_t selection_start() const noexcept { return std::min(caret_, anchor_); }
    [[nodiscard]] std::size_t selection_end() const noexcept { return std::max(caret_, anchor_); }
    // `text` as the field takes it: one line, unless multiline. A secure field's text is cleaned where it is: a
    // copy that it moved or returned would leave its characters behind.
    void clean_in_place(std::string& text) const;
    // The text becomes `fresh`; a secure field overwrites the text it had and the characters `fresh` leaves.
    void install(std::string&& fresh);
    // Replaces [begin, end) of the text with `insert`, for a secure field in new storage (see install()).
    void splice(std::size_t begin, std::size_t end, std::string_view insert);
    void lines_changed(); // secure or the line limit changed: the text may have to become one line
    void shape_placeholder();

    // Text <-> shown bytes. Bytes inside an atomic segment go to its nearer end (or `toward_end`).
    [[nodiscard]] std::size_t shown_without_composition(std::size_t text_byte) const;
    [[nodiscard]] std::size_t to_shown(std::size_t text_byte) const;
    [[nodiscard]] std::size_t to_text(std::size_t shown_byte, std::optional<bool> toward_end = std::nullopt) const;
    // Inside an atomic segment: out of it, toward its end or start.
    [[nodiscard]] std::size_t out_of_atomic(std::size_t text_byte, bool toward_end) const;

    void reshape();                 // the text or style changed: segments, shown text, shaping
    void relayout(float width);     // line breaking for this width, caret stops
    [[nodiscard]] TextLayoutResult layout_for(std::optional<float> width) const;
    [[nodiscard]] const CaretStop& stop_at(std::size_t shown_byte) const; // where a shown byte's caret goes
    [[nodiscard]] std::size_t line_of(std::size_t text_byte) const;
    [[nodiscard]] std::size_t byte_at(Point local) const; // nearest caret stop to a point (in the text's coordinates)
    [[nodiscard]] std::size_t byte_on_line(std::size_t line, float x) const;
    [[nodiscard]] std::size_t previous_stop(std::size_t byte) const;
    [[nodiscard]] std::size_t next_stop(std::size_t byte) const;
    [[nodiscard]] std::size_t previous_word(std::size_t byte) const;
    [[nodiscard]] std::size_t next_word(std::size_t byte) const;
    void select_word(std::size_t byte);

    void move_caret(std::size_t byte, bool extend);
    void replace_selection(std::string text, bool typing);
    void erase(std::size_t begin, std::size_t end);
    void remember(bool typing);
    void discard_history(); // the earlier texts, undo and redo
    void restore(std::vector<Snapshot>& from, std::vector<Snapshot>& to);
    void changed(); // the text changed: write the binding, reshape, show the caret
    void restart_blink();
    void layout_changed();

    TextSystem* text_system_;
    bool area_;
    bool secure_ = false; // shown as bullets; no copying, no IME composition
    Binding<std::string> binding_;
    std::function<void()> on_submit_;
    WindowServices* services_;
    FocusManager* focus_;
    EnvironmentValues environment_;
    TextEditorElement* element_ = nullptr;
    int max_lines_ = 1;
    std::function<std::vector<TextSpan>(std::string_view)> styler_;

    Font font_ = Font::system(15);
    const FontFace* face_ = nullptr;
    float size_ = 15;
    float ascent_ = 12;
    float line_height_ = 20;

    std::string text_;
    std::string placeholder_;
    std::size_t caret_ = 0;
    std::size_t anchor_ = 0;
    std::string composition_;
    std::size_t composition_cursor_ = 0;

    // What's shown, shaped (width-independent) and laid out (for layout_width_).
    std::vector<Segment> segments_;
    std::string shown_;
    std::vector<TextSpan> spans_;  // the styler's, with shown byte ranges
    StyledShape shape_;
    std::vector<DrawStyle> styles_template_; // colors filled in when drawn
    std::vector<std::optional<Color>> style_colors_; // each style's own color; none: the foreground
    TextLayoutResult layout_;
    std::optional<float> layout_width_;
    std::vector<CaretStop> stops_;  // shown bytes
    std::vector<std::size_t> text_stops_; // the caret stops in the text, sorted
    float natural_width_ = 0;
    ShapedParagraph placeholder_shaped_;
    float placeholder_width_ = 0;

    Rect frame_;
    float scroll_x_ = 0; // single line: when the text is wider than the field
    float scroll_y_ = 0; // multiline: when it has more lines than shown
    Point drawn_scroll_; // (scroll_x_, scroll_y_) as the last layout left them
    // Where the caret was and how tall the field was when the caret was last scrolled into sight:
    // multiline fields follow the caret when either changes, and the wheel otherwise.
    std::size_t revealed_caret_ = std::string::npos;
    float revealed_height_ = -1;
    bool focused_ = false;
    bool dragging_ = false;
    double blink_start_ = 0;
    std::optional<Rect> input_area_;
    float input_cursor_ = 0;

    std::vector<Snapshot> undo_;
    std::vector<Snapshot> redo_;
    bool typing_ = false; // the last change was typing (consecutive typing undoes together)
};

// Where the text goes inside the style's body.
class TextEditorElement final : public Element {
public:
    explicit TextEditorElement(std::shared_ptr<TextEditor> editor) : editor_(std::move(editor)) {
        editor_->attach(this);
    }
    bool always_arranges() const override { return true; } // keeps the caret in sight
    TextEditorElement(const TextEditorElement&) = delete;
    TextEditorElement(TextEditorElement&&) = delete;
    TextEditorElement& operator=(const TextEditorElement&) = delete;
    TextEditorElement& operator=(TextEditorElement&&) = delete;
    ~TextEditorElement() override {
        if (editor_->attached() == this) {
            editor_->attach(nullptr);
        }
    }

    void text_changed() {
        invalidate_layout();
        invalidate_paint();
    }

protected:
    Size measure(ProposedSize proposal) override { return editor_->measure(proposal); }
    void arrange(Rect bounds, ProposedSize) override {
        if (editor_->arranged(bounds)) {
            invalidate_paint();
        }
    }
    void paint_impl(DisplayList& list) const override { editor_->paint(list, frame()); }
    bool hit_impl(Point point, std::vector<Element*>&) override;

private:
    std::shared_ptr<TextEditor> editor_;
};

// The control: focusable, takes keys, text, and the pointer (anywhere in the style's body).
class TextFieldElement final : public Element, private EventHandler {
public:
    TextFieldElement(std::shared_ptr<TextEditor> editor, std::unique_ptr<Element> content, State<bool> focused,
                     State<bool> hovered, std::function<bool()> enabled)
        : editor_(std::move(editor)), content_(std::move(content)), focused_(std::move(focused)),
          hovered_(std::move(hovered)), enabled_(std::move(enabled)) {
        adopt(*content_);
    }

    EventHandler* event_handler() noexcept override { return this; }
    // Disabled: the dispatcher cancels its selection drag and moves focus off it (release_disabled).
    EventHandler* disabled_handler() noexcept override { return untrack(enabled_) ? nullptr : this; }
    HoverDelay effective_hover_delay() const override { return {0, 0}; } // the I-beam shows at once
    // TextFieldOptions::on_key: offered each key before the editor.
    void set_key_filter(std::function<bool(const KeyEvent&)> filter) { key_filter_ = std::move(filter); }
    void accessibility(AccessibilityInfo& out) const override;
    bool accessibility_action(const AccessibilityAction& action) override;
    void for_each_child(const std::function<void(Element&)>& visit) override { visit(*content_); }
    bool secure_text_input() const override { return editor_->secure(); }

protected:
    Size measure(ProposedSize proposal) override { return content_->size_that_fits(proposal); }
    void arrange(Rect bounds, ProposedSize proposal) override { content_->place({bounds.x, bounds.y}, proposal); }
    void paint_impl(DisplayList& list) const override { content_->paint(list); }
    bool hit_impl(Point point, std::vector<Element*>& path) override;

private:
    EventResult pointer(const PointerEvent& event, Rect frame) override;
    EventResult hover(bool inside) override;
    PointerStyle pointer_style(Point) const override;
    EventResult key(const KeyEvent& event) override;
    EventResult scroll(const ScrollEvent& event, Rect frame) override;
    bool focusable() const override;
    EventResult focus(bool focused) override;
    bool accepts_text_input() const override { return true; }
    EventResult text_input(const TextInputEvent& event) override;

    std::shared_ptr<TextEditor> editor_;
    std::unique_ptr<Element> content_;
    std::function<bool(const KeyEvent&)> key_filter_;
    State<bool> focused_;
    State<bool> hovered_;
    std::function<bool()> enabled_;
};

} // namespace elg::detail

#endif // ELG_VIEW_TEXT_FIELD_H
