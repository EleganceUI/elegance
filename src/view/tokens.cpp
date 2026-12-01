// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "view/tokens.h"

#include <elg/error.h>
#include <elg/modifiers/environment.h>
#include <elg/reactive.h>

#include <algorithm>
#include <cmath>
#include <initializer_list>
#include <format>
#include <utility>

namespace elg::detail {

namespace {

constexpr std::string_view kAppPart = "app";

Color rgb(int red, int green, int blue) {
    return Color::rgb(static_cast<std::uint8_t>(red), static_cast<std::uint8_t>(green),
                      static_cast<std::uint8_t>(blue));
}

using Layers = std::vector<FillLayer>;

// Builds a token set from calls: the default one, with nothing checked, as the generated lines are.
struct DefaultBuilder {
    TokenSetData data;

    void put(std::string_view name, TokenKind kind, TokenValue light, TokenValue dark) {
        data.entries.push_back({std::string(name), kind, std::move(light), std::move(dark)});
    }
    void colour(std::string_view name, Color both) { put(name, TokenKind::colour, both, both); }
    void colour(std::string_view name, Color light, Color dark) { put(name, TokenKind::colour, light, dark); }
    void fill(std::string_view name, Layers both) { put(name, TokenKind::fill, both, both); }
    void fill(std::string_view name, Layers light, Layers dark) {
        put(name, TokenKind::fill, std::move(light), std::move(dark));
    }
    void opacity(std::string_view name, float both) { put(name, TokenKind::opacity, both, both); }
    void opacity(std::string_view name, float light, float dark) { put(name, TokenKind::opacity, light, dark); }
    void length(std::string_view name, float both) { put(name, TokenKind::length, both, both); }
    void length(std::string_view name, float light, float dark) { put(name, TokenKind::length, light, dark); }
    void font_size(std::string_view name, float both) { put(name, TokenKind::font_size, both, both); }
    void font_size(std::string_view name, float light, float dark) { put(name, TokenKind::font_size, light, dark); }
    void font_weight(std::string_view name, int both) { put(name, TokenKind::font_weight, both, both); }
    void font_weight(std::string_view name, int light, int dark) { put(name, TokenKind::font_weight, light, dark); }
    void shadow(std::string_view name, TokenShadow both) { put(name, TokenKind::shadow, both, both); }
    void shadow(std::string_view name, TokenShadow light, TokenShadow dark) {
        put(name, TokenKind::shadow, light, dark);
    }
};

[[noreturn]] void fail(std::string_view caller, std::string_view message) {
    throw UsageError(std::format("{}: {}", caller, message));
}

bool in_unit(float value) noexcept {
    return std::isfinite(value) && value >= 0 && value <= 1;
}

bool is_unit_color(const Color& color) noexcept {
    return in_unit(color.r) && in_unit(color.g) && in_unit(color.b) && in_unit(color.a);
}

} // namespace

std::string_view kind_name(TokenKind kind) noexcept {
    switch (kind) {
    case TokenKind::colour: return "colour";
    case TokenKind::fill: return "fill";
    case TokenKind::opacity: return "opacity";
    case TokenKind::length: return "length";
    case TokenKind::font_size: return "font_size";
    case TokenKind::font_weight: return "font_weight";
    case TokenKind::shadow: return "shadow";
    }
    return "";
}

bool valid_token_name(std::string_view name) noexcept {
    if (name.empty() || name.front() == '.' || name.back() == '.') {
        return false;
    }
    char previous = 0;
    for (const char c : name) {
        const bool ok = (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '_' || c == '.';
        if (!ok || (c == '.' && previous == '.')) {
            return false;
        }
        previous = c;
    }
    return true;
}

const TokenEntry* find_token(const TokenSetData& data, std::string_view name) noexcept {
    const auto it = std::ranges::lower_bound(data.entries, name, {}, &TokenEntry::name);
    return it != data.entries.end() && it->name == name ? &*it : nullptr;
}

const TokenSetData& default_tokens() {
    static const TokenSetData defaults = [] {
        DefaultBuilder b;
#include "view/default_tokens.inc"
        std::ranges::sort(b.data.entries, {}, &TokenEntry::name);
        return std::move(b.data);
    }();
    return defaults;
}

// What a TokenSet adds with: the checks that every token goes through, and the insertion.
struct TokenSetAccess {
    // A set that was moved from has no data: it is an empty set.
    static std::shared_ptr<const TokenSetData> data(const TokenSet& set) {
        return set.data_ ? set.data_ : std::make_shared<const TokenSetData>();
    }

    static void add(TokenSet& set, std::string_view caller, std::string_view name, TokenKind kind, TokenValue light,
                    TokenValue dark) {
        if (!valid_token_name(name)) {
            fail(caller, std::format("'{}' is not a token name: lowercase letters, digits, _ and ., in parts that "
                                     "aren't empty",
                                     name));
        }
        if (const TokenEntry* known = find_token(default_tokens(), name)) {
            if (known->kind != kind) {
                fail(caller, std::format("'{}' is a token of kind {}, not {}", name, kind_name(known->kind),
                                         kind_name(kind)));
            }
        } else if (name.substr(0, name.find('.')) != kAppPart) {
            fail(caller, std::format("'{}' is not a default token, and a token that an app adds has a name that "
                                     "starts with {}",
                                     name, kAppPart));
        }
        check(caller, name, kind, light);
        check(caller, name, kind, dark);
        if (!set.data_ || set.data_.use_count() > 1) {
            set.data_ = set.data_ ? std::make_shared<TokenSetData>(*set.data_) : std::make_shared<TokenSetData>();
        }
        auto& entries = set.data_->entries;
        const auto at = std::ranges::lower_bound(entries, name, {}, &TokenEntry::name);
        if (at != entries.end() && at->name == name) {
            fail(caller, std::format("'{}' is in this set already", name));
        }
        entries.insert(at, TokenEntry{std::string(name), kind, std::move(light), std::move(dark)});
    }

    static void check(std::string_view caller, std::string_view name, TokenKind kind, const TokenValue& value) {
        const auto bad = [&](std::string_view what) {
            fail(caller, std::format("the value of '{}' {}", name, what));
        };
        switch (kind) {
        case TokenKind::colour:
            if (!is_unit_color(std::get<Color>(value))) {
                bad("has a color component outside 0 to 1");
            }
            break;
        case TokenKind::fill: {
            const auto& layers = std::get<Layers>(value);
            if (layers.empty()) {
                bad("has no layer");
            }
            for (const FillLayer& layer : layers) {
                if (!is_unit_color(layer.color) || !in_unit(layer.opacity)) {
                    bad("has a layer with a color component or an opacity outside 0 to 1");
                }
            }
            break;
        }
        case TokenKind::opacity:
            if (!in_unit(std::get<float>(value))) {
                bad("is not an opacity from 0 to 1");
            }
            break;
        case TokenKind::length:
        case TokenKind::font_size:
            if (!std::isfinite(std::get<float>(value))) {
                bad("is not a finite number");
            }
            break;
        case TokenKind::font_weight:
            if (std::get<int>(value) < 100 || std::get<int>(value) > 900) {
                bad("is not a font weight from 100 to 900");
            }
            break;
        case TokenKind::shadow: {
            const auto& shadow = std::get<TokenShadow>(value);
            if (!std::isfinite(shadow.x) || !std::isfinite(shadow.y) || !std::isfinite(shadow.blur) ||
                !is_unit_color(shadow.color) || !in_unit(shadow.opacity)) {
                bad("has a number that is not finite, or a color component or an opacity outside 0 to 1");
            }
            break;
        }
        }
    }
};

TokenLayers layer_tokens(const TokenLayers& above, const TokenSet& set) {
    const std::shared_ptr<const TokenSetData> data = TokenSetAccess::data(set);
    for (const TokenEntry& entry : data->entries) {
        if (find_token(default_tokens(), entry.name)) {
            continue; // kept to its kind when it was added
        }
        for (const TokenLayer* layer = above.get(); layer; layer = layer->next.get()) {
            if (const TokenEntry* earlier = find_token(*layer->data, entry.name)) {
                if (earlier->kind != entry.kind) {
                    fail("TokenSet", std::format("'{}' is a token of kind {} in the views above, not {}", entry.name,
                                                 kind_name(earlier->kind), kind_name(entry.kind)));
                }
                break; // the nearest set that has it is the one that counts
            }
        }
    }
    return std::make_shared<const TokenLayer>(TokenLayer{data, above});
}

namespace {

// A fill's value: its layers drawn one over the other from the bottom, with the source-over rule on straight alpha.
Color flatten(const std::vector<FillLayer>& layers) {
    float r = 0;
    float g = 0;
    float b = 0;
    float a = 0;
    for (const FillLayer& layer : layers) {
        const float source = layer.color.a * layer.opacity;
        const float alpha = source + a * (1 - source);
        if (alpha <= 0) {
            r = g = b = a = 0;
            continue;
        }
        r = (layer.color.r * source + r * a * (1 - source)) / alpha;
        g = (layer.color.g * source + g * a * (1 - source)) / alpha;
        b = (layer.color.b * source + b * a * (1 - source)) / alpha;
        a = alpha;
    }
    return {r, g, b, a};
}

// The token of that name that counts under `layers`: from the nearest set that has it, else the default one.
const TokenEntry& token_in(const TokenLayers& layers, std::string_view name) {
    for (const TokenLayer* layer = layers.get(); layer; layer = layer->next.get()) {
        if (const TokenEntry* entry = find_token(*layer->data, name)) {
            return *entry;
        }
    }
    if (const TokenEntry* entry = find_token(default_tokens(), name)) {
        return *entry;
    }
    throw UsageError(std::format("DesignTokens: there is no design token named '{}' here", name));
}

// The value of a token in the color scheme of `environment`, of the kinds in `kinds`.
TokenValue value_of(const EnvironmentValues& environment, std::string_view name,
                    std::initializer_list<TokenKind> kinds) {
    check_ui_thread();
    const ColorScheme scheme = environment.get<ColorSchemeKey>();
    const TokenLayers layers = environment.get<TokensKey>(); // keeps the sets alive while the entry is read
    const TokenEntry& entry = token_in(layers, name);
    if (std::ranges::find(kinds, entry.kind) == kinds.end()) {
        throw UsageError(std::format("DesignTokens: '{}' is a token of kind {}, which this function doesn't read", name,
                                     kind_name(entry.kind)));
    }
    return scheme == ColorScheme::dark ? entry.dark : entry.light;
}

} // namespace

} // namespace elg::detail

namespace elg {

TokensModifier::TokensModifier(Prop<TokenSet> set) : set_(std::move(set)) {}

void TokensModifier::apply(EnvironmentValues& values) const {
    // Checked now, against the sets above, so that a token that changes kind fails when the views are built; a set that
    // follows state is checked again each time it is read. This read doesn't track: apply runs while views are built,
    // and what builds them would otherwise be built again when the state changes. Untracking writes the runtime's
    // state of the UI thread, so it is done only where something observes reads, and not by a caller that has no views
    // to build, such as a program that applies tokens (that don't follow state) to environments of its own from
    // several threads.
    const auto check = [&] { return detail::layer_tokens(values.get<detail::TokensKey>(), set_.get(values)); };
    if (detail::is_tracking()) {
        untrack(check);
    } else {
        check();
    }
    values.set<detail::TokensKey>(Prop<detail::TokenLayers>([set = set_](const EnvironmentValues& above) {
        return detail::layer_tokens(above.get<detail::TokensKey>(), set.get(above));
    }));
}

DesignTokens::DesignTokens() {
    detail::check_ui_thread();
    const EnvironmentValues* current = detail::current_environment();
    if (!current) {
        detail::throw_no_environment();
    }
    environment_ = *current;
}

DesignTokens::DesignTokens(EnvironmentValues environment) : environment_(std::move(environment)) {
    detail::check_ui_thread();
}

Color DesignTokens::color(std::string_view name) const {
    const detail::TokenValue value =
        detail::value_of(environment_, name, {detail::TokenKind::colour, detail::TokenKind::fill});
    if (const auto* layers = std::get_if<std::vector<FillLayer>>(&value)) {
        return detail::flatten(*layers);
    }
    return std::get<Color>(value);
}

float DesignTokens::number(std::string_view name) const {
    return std::get<float>(detail::value_of(
        environment_, name, {detail::TokenKind::opacity, detail::TokenKind::length, detail::TokenKind::font_size}));
}

int DesignTokens::font_weight(std::string_view name) const {
    return std::get<int>(detail::value_of(environment_, name, {detail::TokenKind::font_weight}));
}

TokenShadow DesignTokens::shadow(std::string_view name) const {
    return std::get<TokenShadow>(detail::value_of(environment_, name, {detail::TokenKind::shadow}));
}

TokenSet::TokenSet() : data_(std::make_shared<detail::TokenSetData>()) {}

TokenSet& TokenSet::color(std::string_view name, Color value) {
    detail::TokenSetAccess::add(*this, "TokenSet::color()", name, detail::TokenKind::colour, value, value);
    return *this;
}

TokenSet& TokenSet::color(std::string_view name, Color light, Color dark) {
    detail::TokenSetAccess::add(*this, "TokenSet::color()", name, detail::TokenKind::colour, light, dark);
    return *this;
}

TokenSet& TokenSet::fill(std::string_view name, std::vector<FillLayer> layers) {
    detail::TokenSetAccess::add(*this, "TokenSet::fill()", name, detail::TokenKind::fill, layers, layers);
    return *this;
}

TokenSet& TokenSet::fill(std::string_view name, std::vector<FillLayer> light, std::vector<FillLayer> dark) {
    detail::TokenSetAccess::add(*this, "TokenSet::fill()", name, detail::TokenKind::fill, std::move(light), std::move(dark));
    return *this;
}

TokenSet& TokenSet::opacity(std::string_view name, float value) {
    detail::TokenSetAccess::add(*this, "TokenSet::opacity()", name, detail::TokenKind::opacity, value, value);
    return *this;
}

TokenSet& TokenSet::opacity(std::string_view name, float light, float dark) {
    detail::TokenSetAccess::add(*this, "TokenSet::opacity()", name, detail::TokenKind::opacity, light, dark);
    return *this;
}

TokenSet& TokenSet::length(std::string_view name, float value) {
    detail::TokenSetAccess::add(*this, "TokenSet::length()", name, detail::TokenKind::length, value, value);
    return *this;
}

TokenSet& TokenSet::length(std::string_view name, float light, float dark) {
    detail::TokenSetAccess::add(*this, "TokenSet::length()", name, detail::TokenKind::length, light, dark);
    return *this;
}

TokenSet& TokenSet::font_size(std::string_view name, float value) {
    detail::TokenSetAccess::add(*this, "TokenSet::font_size()", name, detail::TokenKind::font_size, value, value);
    return *this;
}

TokenSet& TokenSet::font_size(std::string_view name, float light, float dark) {
    detail::TokenSetAccess::add(*this, "TokenSet::font_size()", name, detail::TokenKind::font_size, light, dark);
    return *this;
}

TokenSet& TokenSet::font_weight(std::string_view name, int value) {
    detail::TokenSetAccess::add(*this, "TokenSet::font_weight()", name, detail::TokenKind::font_weight, value, value);
    return *this;
}

TokenSet& TokenSet::font_weight(std::string_view name, int light, int dark) {
    detail::TokenSetAccess::add(*this, "TokenSet::font_weight()", name, detail::TokenKind::font_weight, light, dark);
    return *this;
}

TokenSet& TokenSet::shadow(std::string_view name, TokenShadow value) {
    detail::TokenSetAccess::add(*this, "TokenSet::shadow()", name, detail::TokenKind::shadow, value, value);
    return *this;
}

TokenSet& TokenSet::shadow(std::string_view name, TokenShadow light, TokenShadow dark) {
    detail::TokenSetAccess::add(*this, "TokenSet::shadow()", name, detail::TokenKind::shadow, light, dark);
    return *this;
}

} // namespace elg
