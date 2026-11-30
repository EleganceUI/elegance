// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_TESTS_DESIGN_TOKENS_JSON_H
#define ELG_TESTS_DESIGN_TOKENS_JSON_H

// The token file, read by the tests that compare the library's default tokens with it, with a small JSON reader of
// their own and their own flattening of a fill (in double), so that none of it is what the library does.

#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <fstream>
#include <map>
#include <sstream>
#include <stdexcept>
#include <string>
#include <variant>
#include <vector>

namespace elg_tests {

struct Json;
using JsonArray = std::vector<Json>;
using JsonObject = std::map<std::string, Json>;

struct Json {
    std::variant<std::nullptr_t, bool, double, std::string, JsonArray, JsonObject> value;

    [[nodiscard]] const Json& at(const std::string& key) const { return std::get<JsonObject>(value).at(key); }
    [[nodiscard]] bool has(const std::string& key) const {
        return std::holds_alternative<JsonObject>(value) && std::get<JsonObject>(value).contains(key);
    }
    [[nodiscard]] double number() const { return std::get<double>(value); }
    [[nodiscard]] const std::string& text() const { return std::get<std::string>(value); }
    [[nodiscard]] const JsonArray& array() const { return std::get<JsonArray>(value); }
};

class JsonReader {
public:
    explicit JsonReader(std::string text) : text_(std::move(text)) {}

    Json read() {
        Json result = value();
        skip();
        if (at_ != text_.size()) {
            throw std::runtime_error("JSON: text after the value");
        }
        return result;
    }

private:
    void skip() {
        while (at_ < text_.size() && std::isspace(static_cast<unsigned char>(text_[at_]))) {
            ++at_;
        }
    }
    char peek() {
        skip();
        if (at_ >= text_.size()) {
            throw std::runtime_error("JSON: the text ends");
        }
        return text_[at_];
    }
    void expect(char c) {
        if (peek() != c) {
            throw std::runtime_error(std::string("JSON: expected ") + c);
        }
        ++at_;
    }
    std::string string_value() {
        expect('"');
        std::string result;
        while (at_ < text_.size() && text_[at_] != '"') {
            if (text_[at_] == '\\') {
                ++at_;
            }
            result += text_[at_++];
        }
        ++at_;
        return result;
    }
    Json value() {
        const char c = peek();
        if (c == '{') {
            ++at_;
            JsonObject object;
            while (peek() != '}') {
                std::string key = string_value();
                expect(':');
                object.emplace(std::move(key), value());
                if (peek() == ',') {
                    ++at_;
                }
            }
            ++at_;
            return {object};
        }
        if (c == '[') {
            ++at_;
            JsonArray array;
            while (peek() != ']') {
                array.push_back(value());
                if (peek() == ',') {
                    ++at_;
                }
            }
            ++at_;
            return {array};
        }
        if (c == '"') {
            return {string_value()};
        }
        if (text_.compare(at_, 4, "true") == 0 || text_.compare(at_, 5, "false") == 0) {
            const bool yes = text_[at_] == 't';
            at_ += yes ? 4 : 5;
            return {yes};
        }
        if (text_.compare(at_, 4, "null") == 0) {
            at_ += 4;
            return {nullptr};
        }
        char* end = nullptr;
        const double number = std::strtod(text_.c_str() + at_, &end);
        if (end == text_.c_str() + at_) {
            throw std::runtime_error("JSON: not a value");
        }
        at_ = static_cast<std::size_t>(end - text_.c_str());
        return {number};
    }

    std::string text_;
    std::size_t at_ = 0;
};

inline Json read_json_file(const std::string& path) {
    const std::ifstream file(path);
    if (!file) {
        throw std::runtime_error("can't open " + path);
    }
    std::ostringstream text;
    text << file.rdbuf();
    return JsonReader(text.str()).read();
}

// A color of the file, in doubles.
struct FileColor {
    double r = 0;
    double g = 0;
    double b = 0;
    double a = 1;
};

inline FileColor file_color(const std::string& hex) {
    const auto byte = [&](std::size_t at) { return std::stoi(hex.substr(at, 2), nullptr, 16) / 255.0; };
    return {byte(1), byte(3), byte(5), 1};
}

// The value of a fill's layers (each {"base", "opacity"}), from the bottom: source-over on straight alpha.
inline FileColor file_fill(const JsonArray& layers) {
    FileColor result{0, 0, 0, 0};
    for (const Json& layer : layers) {
        const FileColor base = file_color(layer.at("base").text());
        const double source = base.a * layer.at("opacity").number();
        const double alpha = source + result.a * (1 - source);
        if (alpha <= 0) {
            result = {0, 0, 0, 0};
            continue;
        }
        result = {(base.r * source + result.r * result.a * (1 - source)) / alpha,
                  (base.g * source + result.g * result.a * (1 - source)) / alpha,
                  (base.b * source + result.b * result.a * (1 - source)) / alpha, alpha};
    }
    return result;
}

} // namespace elg_tests

#endif // ELG_TESTS_DESIGN_TOKENS_JSON_H
