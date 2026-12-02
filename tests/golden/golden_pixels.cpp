// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "golden_pixels.h"

#include "display_dump.h"
#include "media/image_codec_backend.h"
#include "media/image_decode.h"
#include "../render_pixels.h"

#include <algorithm>
#include <chrono>
#include <exception>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <format>
#include <fstream>
#include <iterator>
#include <string>
#include <memory>
#include <optional>
#include <system_error>
#include <vector>

namespace elg::golden {

namespace {

// Each channel of a pixel may be this far from the recorded one, for all but a thousandth of the pixels (the edges of
// shapes: another rasterizer of the same driver rounds a coverage differently), and none may be farther than the second.
constexpr int kChannelTolerance = 2;
constexpr int kEdgeTolerance = 8;
constexpr double kEdgeShare = 0.001;

// How close the images came to the tolerance, written to the standard error when the run ends, passed or not: the
// numbers to judge the tolerance by.
struct Margins {
    int compared = 0;
    int largest = 0;
    std::string largest_scene;
    double largest_share = 0; // of the pixels of an image that were off by more than kChannelTolerance
    std::string largest_share_scene;

    Margins() = default;
    Margins(const Margins&) = delete;
    Margins& operator=(const Margins&) = delete;
    Margins(Margins&&) = delete;
    Margins& operator=(Margins&&) = delete;
    ~Margins() {
        if (compared > 0) {
            std::fputs(std::format("golden images: {} compared; the largest difference of a channel: {}{}; the largest share of "
                                   "pixels that are off by more than {}: {:.4f}%{}; tolerance: {} in a channel for all but {}% of "
                                   "the pixels, and no channel more than {} off\n",
                                   compared, largest, largest > 0 ? " (" + largest_scene + ")" : std::string(), kChannelTolerance,
                                   largest_share * 100, largest_share > 0 ? " (" + largest_share_scene + ")" : std::string(),
                                   kChannelTolerance, kEdgeShare * 100, kEdgeTolerance)
                           .c_str(),
                       stderr);
        }
    }
};

Margins& margins() {
    static Margins instance;
    return instance;
}

const char* scheme_name(ColorScheme scheme) {
    return scheme == ColorScheme::dark ? "dark" : "light";
}

std::string file_name(std::string_view name, ColorScheme scheme) {
    return std::string(name) + "." + scheme_name(scheme) + ".png";
}

std::vector<std::uint8_t> read_bytes(const std::filesystem::path& path) {
    std::ifstream in(path, std::ios::binary);
    return {std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>()};
}

bool write_png(const std::filesystem::path& path, const elg_tests::Pixels& pixels) {
    std::vector<std::uint8_t> bgra(pixels.rgba.size());
    for (std::size_t i = 0; i + 3 < pixels.rgba.size(); i += 4) {
        bgra[i] = pixels.rgba[i + 2];
        bgra[i + 1] = pixels.rgba[i + 1];
        bgra[i + 2] = pixels.rgba[i];
        bgra[i + 3] = 255; // the images are opaque: the window's background is drawn under everything
    }
    const auto png = detail::encode_png(bgra, static_cast<std::uint32_t>(pixels.width), static_cast<std::uint32_t>(pixels.height));
    if (!png) {
        return false;
    }
    std::error_code error;
    std::filesystem::create_directories(path.parent_path(), error);
    std::ofstream out(path, std::ios::binary);
    out.write(reinterpret_cast<const char*>(png->data()), static_cast<std::streamsize>(png->size()));
    out.close();
    return !error && static_cast<bool>(out);
}

elg_tests::PixelRenderer& renderer() {
    static elg_tests::PixelRenderer instance;
    return instance;
}

// The scene as the GPU draws it. A renderer draws over its last frame, and draws again only what changed: a frame of
// another color first makes the whole image change, so that the scene does not depend on the ones drawn before it. Then
// the scene is drawn without the glyphs it asked for, and again with them.
elg_tests::Pixels draw(const detail::DisplayList& list, Size window, detail::TextSystem& text, bool& glyphs_ready) {
    elg_tests::PixelRenderer& r = renderer();
    const int width = static_cast<int>(window.width);
    const int height = static_cast<int>(window.height);
    r.clear_glyphs();
    detail::DisplayList blank;
    blank.clear_color = Color{1.f, 0.f, 1.f, 1.f};
    r.draw(blank, width, height, 1, true);
    r.draw(list, width, height, 1, true);
    glyphs_ready = text.atlas.wait_idle(std::chrono::seconds(10));
    for (const detail::GlyphUpload& glyph : text.atlas.take_uploads()) {
        r.upload_glyph(glyph);
    }
    return r.draw(list, width, height, 1, true);
}

} // namespace

bool pixels_enabled() {
    return environment_variable("ELG_GOLDEN_PIXELS").has_value();
}

std::string check_pixels(std::string_view name, ColorScheme scheme, const detail::DisplayList& list, Size window,
                         detail::TextSystem& text) {
    // Recording writes the dumps only: an image is the drawing of the rasterizer that compares it, and is made from what
    // the images step uploads, never from a run elsewhere.
    if (environment_variable("ELG_GOLDEN_RECORD")) {
        return {};
    }
    if (!renderer().draws()) {
        return "the images need a GPU that draws, and this one draws nothing";
    }
    bool glyphs_ready = true;
    const elg_tests::Pixels actual = draw(list, window, text, glyphs_ready);
    if (!glyphs_ready) {
        return "the glyphs were not ready within 10 seconds";
    }
    const std::string file = file_name(name, scheme);
    const std::filesystem::path reference = std::filesystem::path(ELG_GOLDEN_IMAGES_DIR) / file;

    const auto write_actual = [&]() -> std::string {
        const std::optional<std::string> folder = environment_variable("ELG_GOLDEN_ACTUAL_DIR");
        if (!folder || folder->empty()) {
            return {};
        }
        return write_png(std::filesystem::path(*folder) / file, actual) ? std::string()
                                                                         : " (the image could not be written to " + *folder + ")";
    };
    if (!std::filesystem::is_regular_file(reference)) {
        return "no image for " + file + ": " + reference.string() + write_actual();
    }

    const std::vector<std::uint8_t> bytes = read_bytes(reference);
    std::shared_ptr<const detail::DecodedImage> expected;
    try {
        expected = detail::decode_image(bytes);
    } catch (const std::exception& error) {
        return "could not read " + reference.string() + ": " + error.what() + write_actual();
    }
    if (static_cast<int>(expected->width) != actual.width || static_cast<int>(expected->height) != actual.height) {
        return std::format("{} is {}x{}, the drawing {}x{}", file, expected->width, expected->height, actual.width, actual.height) +
               write_actual();
    }
    std::size_t over_tolerance = 0;
    int largest = 0;
    const std::size_t pixel_count = static_cast<std::size_t>(actual.width) * static_cast<std::size_t>(actual.height);
    for (std::size_t i = 0; i < pixel_count; ++i) {
        int pixel_largest = 0;
        for (std::size_t channel = 0; channel < 4; ++channel) {
            const int a = actual.rgba[i * 4 + channel];
            const int b = expected->rgba[i * 4 + channel];
            pixel_largest = std::max(pixel_largest, std::abs(a - b));
        }
        largest = std::max(largest, pixel_largest);
        if (pixel_largest > kChannelTolerance) {
            ++over_tolerance;
        }
    }
    Margins& seen = margins();
    ++seen.compared;
    if (largest > seen.largest) {
        seen.largest = largest;
        seen.largest_scene = file;
    }
    const double share = static_cast<double>(over_tolerance) / static_cast<double>(pixel_count);
    if (share > seen.largest_share) {
        seen.largest_share = share;
        seen.largest_share_scene = file;
    }
    if (largest > kEdgeTolerance || static_cast<double>(over_tolerance) > kEdgeShare * static_cast<double>(pixel_count)) {
        return std::format("{} differs from the drawing: {} of {} pixels are off by more than {}, the largest difference is {}",
                           file, over_tolerance, pixel_count, kChannelTolerance, largest) +
               write_actual();
    }
    return {};
}

} // namespace elg::golden
