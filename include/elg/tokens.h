// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_TOKENS_H
#define ELG_TOKENS_H

// Design tokens: named values of colors, fills, opacities, lengths, font sizes, font weights and shadows.

#include <elg/color.h>
#include <elg/environment.h>
#include <elg/export.h>

#include <memory>
#include <string_view>
#include <vector>

namespace elg {

namespace detail {
struct TokenSetData;
struct TokenSetAccess;
} // namespace detail

/// One layer of a fill token: a color drawn over the layers below it, at an opacity.
struct FillLayer {
    Color color;       ///< The layer's color, which may have an alpha of its own.
    float opacity = 1; ///< From 0 to 1; multiplies the color's alpha.
};

/// The value of a shadow token.
struct TokenShadow {
    float x = 0;                ///< The shadow's offset in x, in points.
    float y = 0;                ///< The shadow's offset in y, in points.
    float blur = 0;             ///< The shadow's blur radius, in points.
    Color color = Color::black; ///< The shadow's color.
    float opacity = 1;          ///< From 0 to 1; multiplies the color's alpha.
};

/// A set of tokens: names and values that an app gives to replace the default tokens or to add tokens of its own. A
/// name has lowercase letters, digits, `_` and `.`, with parts that are not empty and separated by `.`. The name of a
/// token that the default token set has gets a value of the same kind; any other name has `app` for its first part.
/// Each function adds one token, with one value for both color schemes or with a value for each of them (light, then
/// dark), and leaves the set as it was if it throws. Copies share what they hold until one of them changes.
class ELG_API TokenSet {
public:
    /// An empty set.
    TokenSet();

    /// Adds a color token.
    ///
    /// @param name The token's name.
    /// @param value Its color in both color schemes, with each component from 0 to 1.
    /// @return This set.
    /// @throws UsageError If the name is malformed, is of a token of another kind or is neither a default token's nor
    ///   starts with `app`, is already in this set, or the value is out of range.
    TokenSet& color(std::string_view name, Color value);
    /// Adds a color token with a color for each color scheme.
    ///
    /// @param name The token's name.
    /// @param light Its color in the light scheme.
    /// @param dark Its color in the dark scheme.
    /// @return This set.
    /// @throws UsageError As the one-value overload does.
    TokenSet& color(std::string_view name, Color light, Color dark);

    /// Adds a fill token: layers from the bottom to the top, which are read as the one color that they make.
    ///
    /// @param name The token's name.
    /// @param layers The layers, in both color schemes; at least one.
    /// @return This set.
    /// @throws UsageError As color() does, and if there is no layer or an opacity is outside 0 to 1.
    TokenSet& fill(std::string_view name, std::vector<FillLayer> layers);
    /// Adds a fill token with layers for each color scheme.
    ///
    /// @param name The token's name.
    /// @param light The layers in the light scheme; at least one.
    /// @param dark The layers in the dark scheme; at least one.
    /// @return This set.
    /// @throws UsageError As the one-value overload does.
    TokenSet& fill(std::string_view name, std::vector<FillLayer> light, std::vector<FillLayer> dark);

    /// Adds an opacity token.
    ///
    /// @param name The token's name.
    /// @param value The opacity in both color schemes, from 0 to 1.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& opacity(std::string_view name, float value);
    /// Adds an opacity token with an opacity for each color scheme.
    ///
    /// @param name The token's name.
    /// @param light The opacity in the light scheme.
    /// @param dark The opacity in the dark scheme.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& opacity(std::string_view name, float light, float dark);

    /// Adds a length token.
    ///
    /// @param name The token's name.
    /// @param value The length in points, in both color schemes; a finite number.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& length(std::string_view name, float value);
    /// Adds a length token with a length for each color scheme.
    ///
    /// @param name The token's name.
    /// @param light The length in points in the light scheme.
    /// @param dark The length in points in the dark scheme.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& length(std::string_view name, float light, float dark);

    /// Adds a font size token.
    ///
    /// @param name The token's name.
    /// @param value The font size in points, in both color schemes; a finite number.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& font_size(std::string_view name, float value);
    /// Adds a font size token with a size for each color scheme.
    ///
    /// @param name The token's name.
    /// @param light The font size in points in the light scheme.
    /// @param dark The font size in points in the dark scheme.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& font_size(std::string_view name, float light, float dark);

    /// Adds a font weight token.
    ///
    /// @param name The token's name.
    /// @param value The weight in both color schemes, an integer from 100 to 900.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& font_weight(std::string_view name, int value);
    /// Adds a font weight token with a weight for each color scheme.
    ///
    /// @param name The token's name.
    /// @param light The weight in the light scheme, from 100 to 900.
    /// @param dark The weight in the dark scheme, from 100 to 900.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& font_weight(std::string_view name, int light, int dark);

    /// Adds a shadow token.
    ///
    /// @param name The token's name.
    /// @param value The shadow in both color schemes; its numbers are finite, and its color components and its opacity
    ///   are from 0 to 1.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& shadow(std::string_view name, TokenShadow value);
    /// Adds a shadow token with a shadow for each color scheme.
    ///
    /// @param name The token's name.
    /// @param light The shadow in the light scheme.
    /// @param dark The shadow in the dark scheme.
    /// @return This set.
    /// @throws UsageError As color() does.
    TokenSet& shadow(std::string_view name, TokenShadow light, TokenShadow dark);

private:
    friend struct detail::TokenSetAccess;

    ELG_PRIVATE_MEMBERS_BEGIN
    std::shared_ptr<detail::TokenSetData> data_;
    ELG_PRIVATE_MEMBERS_END
};

/// Reads design tokens by name, in the environment it captured: the token set of the default design with what the
/// views above replaced, for the color scheme of that environment. Each read is a tracked read, as the read of an
/// environment key is, so it can be used in a reactive argument. The functions are for the UI thread.
///
/// @code
/// const DesignTokens tokens;                       // in a body: the environment where the view is placed
/// Rectangle().fill([=] { return tokens.color("color.accent"); }).frame(100, tokens.number("spacing.24"))
/// @endcode
class ELG_API DesignTokens {
public:
    /// Captures the environment of the views being built.
    ///
    /// @throws UsageError When no views are being built, or off the UI thread while an App runs.
    DesignTokens();
    /// Captures an environment, for a closure that is given one.
    ///
    /// @param environment The environment to read in.
    /// @throws UsageError Off the UI thread while an App runs.
    explicit DesignTokens(EnvironmentValues environment);

    /// Reads a color or a fill token.
    ///
    /// @param name The token's name.
    /// @return The color; for a fill, the one color that its layers make, drawn one over the other from the bottom
    ///   to the top (source-over, with straight alpha, on the sRGB values): transparent black if its alpha is 0.
    /// @throws UsageError If there is no token of that name, or if it is of another kind, or off the UI thread while
    ///   an App runs.
    [[nodiscard]] Color color(std::string_view name) const;
    /// Reads an opacity, a length or a font size token.
    ///
    /// @param name The token's name.
    /// @return The number: an opacity from 0 to 1, or points.
    /// @throws UsageError If there is no token of that name, or if it is of another kind, or off the UI thread while
    ///   an App runs.
    [[nodiscard]] float number(std::string_view name) const;
    /// Reads a font weight token.
    ///
    /// @param name The token's name.
    /// @return The weight, an integer from 100 to 900.
    /// @throws UsageError If there is no token of that name, or if it is of another kind, or off the UI thread while
    ///   an App runs.
    [[nodiscard]] int font_weight(std::string_view name) const;
    /// Reads a shadow token.
    ///
    /// @param name The token's name.
    /// @return The shadow's offset, blur radius, color and opacity.
    /// @throws UsageError If there is no token of that name, or if it is of another kind, or off the UI thread while
    ///   an App runs.
    [[nodiscard]] TokenShadow shadow(std::string_view name) const;

private:
    ELG_PRIVATE_MEMBERS_BEGIN
    EnvironmentValues environment_;
    ELG_PRIVATE_MEMBERS_END
};

} // namespace elg

#endif // ELG_TOKENS_H
