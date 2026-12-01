// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "display_dump.h"

#include <cmath>
#include <cstdlib>
#include <format>
#include <locale>
#include <sstream>
#include <string>
#include <vector>

namespace elg::golden {

namespace {

std::string num(float value) {
    if (std::abs(value) < 0.0005f) {
        value = 0; // no "-0.000"
    }
    return std::format("{:.3f}", value);
}

std::string numbers(std::initializer_list<float> values) {
    std::string out;
    for (const float value : values) {
        if (!out.empty()) {
            out += ',';
        }
        out += num(value);
    }
    return out;
}

std::string color_text(const Color& color) {
    // Four decimals: a component is a multiple of 1/255 at most, and the comparison allows 0.002.
    const auto c = [](float v) {
        return std::format("{:.4f}", std::abs(v) < 0.00005f ? 0.f : v);
    };
    return c(color.r) + "," + c(color.g) + "," + c(color.b) + "," + c(color.a);
}

std::string rect_text(const Rect& r) {
    return numbers({r.x, r.y, r.width, r.height});
}

std::string radii_text(const CornerRadii& r) {
    return numbers({r.top_left, r.top_right, r.bottom_right, r.bottom_left});
}

std::string point_text(const Point& p) {
    return numbers({p.x, p.y});
}

std::string stops_text(const std::vector<GradientStop>& stops) {
    std::string out;
    for (const GradientStop& stop : stops) {
        if (!out.empty()) {
            out += ';';
        }
        out += color_text(stop.color) + "@" + num(stop.location);
    }
    return out;
}

std::string unit_text(const UnitPoint& p) {
    return numbers({p.x, p.y});
}

// A fill as one token without spaces.
std::string style_text(const ShapeStyle& style) {
    struct Visitor {
        std::string operator()(const Color& c) const { return color_text(c); }
        std::string operator()(const LinearGradient& g) const {
            return "linear(" + unit_text(g.start) + ">" + unit_text(g.end) + "|" + stops_text(g.stops) + ")";
        }
        std::string operator()(const RadialGradient& g) const {
            return "radial(" + unit_text(g.center) + "|" + numbers({g.start_radius, g.end_radius}) + "|" +
                   stops_text(g.stops) + ")";
        }
        std::string operator()(const EllipticalGradient& g) const {
            return "elliptical(" + unit_text(g.center) + "|" + numbers({g.start_radius_fraction, g.end_radius_fraction}) +
                   "|" + stops_text(g.stops) + ")";
        }
        std::string operator()(const AngularGradient& g) const {
            return "angular(" + unit_text(g.center) + "|" + numbers({g.start_angle, g.end_angle}) + "|" +
                   stops_text(g.stops) + ")";
        }
        std::string operator()(const BackdropFill& b) const {
            return "backdrop(" + numbers({b.blur, b.saturation, b.brightness, b.noise}) + ")";
        }
    };
    return std::visit(Visitor{}, style.value());
}

std::string shadow_text(const std::optional<Shadow>& shadow) {
    if (!shadow) {
        return "none";
    }
    return color_text(shadow->color) + "|" + numbers({shadow->radius, shadow->x, shadow->y, shadow->spread});
}

struct CommandText {
    std::string operator()(const detail::RectCommand& c) const {
        return std::format("rect rect={} radii={} fill={} border={} border_width={}", rect_text(c.rect),
                           radii_text(c.radii), style_text(c.fill), color_text(c.border), num(c.border_width));
    }
    std::string operator()(const detail::GlyphCommand& c) const {
        return std::format("glyph quad={} color={} em={}", rect_text(c.quad), color_text(c.color), num(c.em_size));
    }
    std::string operator()(const detail::BoxShadowCommand& c) const {
        return std::format("box_shadow rect={} radii={} color={} blur={}", rect_text(c.rect), radii_text(c.radii),
                           color_text(c.color), num(c.blur_radius));
    }
    std::string operator()(const detail::InnerShadowCommand& c) const {
        return std::format("inner_shadow rect={} radii={} color={} blur={} offset={} spread={}", rect_text(c.rect),
                           radii_text(c.radii), color_text(c.color), num(c.blur_radius), point_text(c.offset),
                           num(c.spread));
    }
    std::string operator()(const detail::PathCommand& c) const {
        std::size_t points = 0;
        if (c.polygons) {
            for (const auto& polygon : *c.polygons) {
                points += polygon.size();
            }
        }
        return std::format("path bounds={} scale={} offset={} frame={} fill={} rule={} polygons={} points={}",
                           rect_text(c.bounds), num(c.scale), point_text(c.offset), rect_text(c.paint_frame),
                           style_text(c.fill), static_cast<int>(c.rule), c.polygons ? c.polygons->size() : 0, points);
    }
    std::string operator()(const detail::ImageCommand& c) const {
        return std::format("image rect={} uv={} opacity={}", rect_text(c.rect), rect_text(c.uv), num(c.opacity));
    }
    std::string operator()(const detail::VideoCommand& c) const {
        return std::format("video rect={} uv={} opacity={}", rect_text(c.rect), rect_text(c.uv), num(c.opacity));
    }
    std::string operator()(const detail::PushClipCommand& c) const {
        return std::format("push_clip rect={} radii={}", rect_text(c.rect), radii_text(c.radii));
    }
    std::string operator()(const detail::PopClipCommand&) const { return "pop_clip"; }
    std::string operator()(const detail::PushLayerCommand& c) const {
        return std::format("push_layer bounds={} opacity={} shadow={} blur={} blend={} inner_shadow={}",
                           rect_text(c.bounds), num(c.opacity), shadow_text(c.shadow), num(c.blur),
                           static_cast<int>(c.blend), shadow_text(c.inner_shadow));
    }
    std::string operator()(const detail::LayerMaskCommand&) const { return "layer_mask"; }
    std::string operator()(const detail::PopLayerCommand&) const { return "pop_layer"; }
    std::string operator()(const detail::PushScrollCommand& c) const {
        return std::format("push_scroll viewport={} origin={} painted={}", rect_text(c.viewport), point_text(c.origin),
                           rect_text(c.painted));
    }
    std::string operator()(const detail::PopScrollCommand&) const { return "pop_scroll"; }
};

std::vector<std::string_view> split(std::string_view text, char separator) {
    std::vector<std::string_view> parts;
    std::size_t start = 0;
    while (true) {
        const std::size_t end = text.find(separator, start);
        if (end == std::string_view::npos) {
            parts.push_back(text.substr(start));
            return parts;
        }
        parts.push_back(text.substr(start, end - start));
        start = end + 1;
    }
}

// Colors: what is compared in components. The key of a token says which.
bool is_color_key(std::string_view key) {
    return key == "fill" || key == "border" || key == "color" || key == "shadow" || key == "inner_shadow";
}

bool parse_number(std::string_view text, double& out) {
    if (text.empty()) {
        return false;
    }
    std::istringstream in{std::string(text)};
    in.imbue(std::locale::classic());
    in >> out;
    return !in.fail() && in.peek() == std::istringstream::traits_type::eof() && std::isfinite(out);
}

// Splits a token's value into the numbers and the text around them: "linear(0.500,0.000>...)" has its numbers
// between the separators. Returns false when the texts differ.
bool values_match(std::string_view expected, std::string_view actual, double allowed_difference) {
    if (expected == actual) {
        return true;
    }
    const auto is_separator = [](char c) { return c == ',' || c == ';' || c == '@' || c == '|' || c == '>' || c == '(' || c == ')'; };
    std::size_t i = 0;
    std::size_t j = 0;
    while (i < expected.size() && j < actual.size()) {
        if (is_separator(expected[i]) || is_separator(actual[j])) {
            if (expected[i] != actual[j]) {
                return false;
            }
            ++i;
            ++j;
            continue;
        }
        std::size_t ie = i;
        while (ie < expected.size() && !is_separator(expected[ie])) {
            ++ie;
        }
        std::size_t je = j;
        while (je < actual.size() && !is_separator(actual[je])) {
            ++je;
        }
        double a = 0;
        double b = 0;
        const std::string_view left = expected.substr(i, ie - i);
        const std::string_view right = actual.substr(j, je - j);
        if (parse_number(left, a) && parse_number(right, b)) {
            if (!(std::abs(a - b) <= allowed_difference)) {
                return false;
            }
        } else if (left != right) {
            return false;
        }
        i = ie;
        j = je;
    }
    return i == expected.size() && j == actual.size();
}

std::string without_returns(std::string_view text) {
    std::string out;
    out.reserve(text.size());
    for (const char c : text) {
        if (c != '\r') {
            out += c;
        }
    }
    return out;
}

double env_number(const char* name, double fallback) {
    const std::optional<std::string> text = environment_variable(name);
    double value = 0;
    if (text && parse_number(*text, value) && value >= 0) {
        return value;
    }
    return fallback;
}

} // namespace

std::string dump(const detail::DisplayList& list) {
    std::string out = std::format("list clear={} scale={}\n", color_text(list.clear_color), num(list.scale));
    for (const detail::DrawCommand& command : list.commands) {
        out += std::visit(CommandText{}, command);
        out += '\n';
    }
    return out;
}

std::optional<std::string> environment_variable(const char* name) {
#ifdef _WIN32
    char* buffer = nullptr;
    std::size_t size = 0;
    if (_dupenv_s(&buffer, &size, name) != 0 || buffer == nullptr) {
        return std::nullopt;
    }
    std::string value(buffer);
    std::free(buffer); // NOLINT(cppcoreguidelines-no-malloc,cppcoreguidelines-owning-memory): _dupenv_s allocates it
    return value;
#else
    // NOLINTNEXTLINE(concurrency-mt-unsafe): the tests read it before any thread of theirs starts
    const char* value = std::getenv(name);
    if (value == nullptr) {
        return std::nullopt;
    }
    return std::string(value);
#endif
}

Tolerance tolerance() {
    Tolerance t;
    t.geometry = env_number("ELG_GOLDEN_GEOMETRY_TOLERANCE", t.geometry);
    t.color = env_number("ELG_GOLDEN_COLOR_TOLERANCE", t.color);
    return t;
}

std::string compare(std::string_view expected, std::string_view actual, const Tolerance& allowed) {
    // A file checked out with CR LF line endings is the same file.
    const std::string want_text = without_returns(expected);
    const std::string got_text = without_returns(actual);
    const std::vector<std::string_view> want = split(want_text, '\n');
    const std::vector<std::string_view> got = split(got_text, '\n');
    if (want.size() != got.size()) {
        return std::format("the dump has {} lines, expected {}", got.size(), want.size());
    }
    for (std::size_t line = 0; line < want.size(); ++line) {
        const std::vector<std::string_view> want_tokens = split(want[line], ' ');
        const std::vector<std::string_view> got_tokens = split(got[line], ' ');
        const auto where = [&] { return std::format("line {}:\n  expected {}\n  actual   {}", line + 1, want[line], got[line]); };
        if (want_tokens.size() != got_tokens.size() || want_tokens.front() != got_tokens.front()) {
            return where();
        }
        for (std::size_t t = 1; t < want_tokens.size(); ++t) {
            const std::size_t want_eq = want_tokens[t].find('=');
            const std::size_t got_eq = got_tokens[t].find('=');
            if (want_eq == std::string_view::npos || got_eq == std::string_view::npos ||
                want_tokens[t].substr(0, want_eq) != got_tokens[t].substr(0, got_eq)) {
                return where();
            }
            const std::string_view key = want_tokens[t].substr(0, want_eq);
            const double difference = is_color_key(key) ? allowed.color : allowed.geometry;
            if (!values_match(want_tokens[t].substr(want_eq + 1), got_tokens[t].substr(got_eq + 1), difference)) {
                return where();
            }
        }
    }
    return {};
}

} // namespace elg::golden
