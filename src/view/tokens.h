// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_VIEW_TOKENS_H
#define ELG_VIEW_TOKENS_H

// What a token set holds, and the default token set the library is built with.

#include <elg/environment.h>
#include <elg/tokens.h>

#include <cstdint>
#include <memory>
#include <string>
#include <string_view>
#include <variant>
#include <vector>

namespace elg::detail {

// The kinds of token, spelled as the token file spells them.
enum class TokenKind : std::uint8_t { colour, fill, opacity, length, font_size, font_weight, shadow };

[[nodiscard]] std::string_view kind_name(TokenKind kind) noexcept;

// A token's value in one color scheme: a Color (colour), the layers (fill), a float (opacity, length, font_size), an
// int (font_weight) or a TokenShadow.
using TokenValue = std::variant<Color, std::vector<FillLayer>, float, int, TokenShadow>;

struct TokenEntry {
    std::string name;
    TokenKind kind = TokenKind::colour;
    TokenValue light;
    TokenValue dark; // the same as `light` for a token with one value
};

// The tokens of a set, sorted by name.
struct TokenSetData {
    std::vector<TokenEntry> entries;
};

// The sets that views above replaced tokens with, the nearest first: what the environment holds for TokensKey.
struct TokenLayer {
    std::shared_ptr<const TokenSetData> data;
    std::shared_ptr<const TokenLayer> next;
};
using TokenLayers = std::shared_ptr<const TokenLayer>;

// The environment key of the replacements; there are none by default.
struct TokensKey {
    using Value = TokenLayers;
    static constexpr std::string_view name = "elg.tokens";
    static TokenLayers default_value(const EnvironmentValues&) { return nullptr; }
};

// `set` laid over `above`.
// @throws UsageError If a token of `set` that is not a default token has another kind than the one of that name in
//   `above`.
[[nodiscard]] TokenLayers layer_tokens(const TokenLayers& above, const TokenSet& set);

// The default token set (built on first use).
[[nodiscard]] const TokenSetData& default_tokens();

// The entry of `name` in `data`; null when it has none.
[[nodiscard]] const TokenEntry* find_token(const TokenSetData& data, std::string_view name) noexcept;

// Whether `name` is made of lowercase letters, digits, `_` and `.`, in parts that aren't empty.
[[nodiscard]] bool valid_token_name(std::string_view name) noexcept;

} // namespace elg::detail

#endif // ELG_VIEW_TOKENS_H
