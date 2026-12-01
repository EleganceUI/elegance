// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_RENDER_INTERMEDIATE_IMAGES_H
#define ELG_RENDER_INTERMEDIATE_IMAGES_H

#include "gpu/eviction.h"
#include "gpu/render_image.h"
#include "gpu/webgpu_types.h"

#include <algorithm>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <unordered_map>

namespace elg::detail {

// What one of a window's offscreen images is for.
enum class ImageRole : std::uint8_t {
    layer,             // a layer's content, by layer index
    shadow_horizontal, // a layer shadow's first blur pass, by shadow
    shadow,            // a layer's blurred shadow, by shadow
    inner_horizontal,  // an inner shadow's first blur pass, by inner shadow
    inner_shadow,      // a layer's blurred inner shadow, by inner shadow
    shadow_down,       // a layer shadow's downsampled alpha, by shadow and level
    inner_down,        // an inner shadow's downsampled inverse alpha, by inner shadow and level
    color_down,        // a color blur's downsampled input, by blur and level
    color_horizontal,  // a color blur's first pass, by blur
    color_blurred,     // a color blur's result, by blur
    backdrop_copy,     // a backdrop copied out of a layer
    window_copy,       // a backdrop copied out of the window's image (in its format)
    backdrop_base,     // an embedded UI's kept image over what lies behind it, which its backdrops are copied out of
    window,            // the window, drawn offscreen
    kept,              // the window's last frame drawn, which the next one draws over
    path_samples,      // a path mask's multisampled coverage
    path_stencil,      // a path mask's multisampled stencil
    path_mask,         // a path's coverage mask, by PlanPath::key
    tile,              // a scroll view's tile, by PlanTile::key
};

// One image: its role and, where a role has several, which.
struct ImageSlot {
    ImageRole role{};
    std::uint64_t index = 0;
    bool operator==(const ImageSlot&) const = default;
};

struct ImageSlotHash {
    std::size_t operator()(const ImageSlot& slot) const noexcept {
        return std::hash<std::uint64_t>{}(slot.index * 31 + static_cast<std::uint64_t>(slot.role));
    }
};

inline constexpr gpu::CachePolicy kIntermediateImagePolicy{std::chrono::seconds(5), std::size_t{64} << 20};

// A window's offscreen images (layers, blur passes, backdrop and window copies, path masks and
// their multisampled scratch), kept across frames for reuse. Each frame begins with
// begin_frame(); end_frame() then releases images that no frame used for
// kIntermediateImagePolicy.idle_limit, and the least recently used while those this frame didn't
// use take more than kIntermediateImagePolicy.spare_bytes. `Image` has width(), height() and
// format(). Render thread only.
template <class Image>
class IntermediateImages {
public:
    struct Entry {
        Image image;
        gpu::CacheUse use;
    };

    void begin_frame(gpu::CacheClock::time_point now) noexcept { frame_.begin(now); }

    // The image in `slot`, now used by this frame, or null.
    Entry* find(const ImageSlot& slot) {
        const auto it = images_.find(slot);
        if (it == images_.end()) {
            return nullptr;
        }
        frame_.mark(it->second.use);
        return &it->second;
    }

    // Puts `image`, which takes `bytes`, in `slot` in place of what was there; used by this frame.
    Entry& store(const ImageSlot& slot, Image image, std::size_t bytes) {
        Entry& entry = images_.insert_or_assign(slot, Entry{std::move(image), {}}).first->second;
        entry.use.bytes = bytes;
        frame_.mark(entry.use);
        return entry;
    }

    // The image in `slot` when it has `format` and at least `width` x `height` pixels. Otherwise
    // `make(width, height)` makes one in its place, rounded up (to `max_side` at most) so that
    // small changes (animations, resizes) reuse it, and never smaller than the one it replaces.
    template <class Make>
    Image& acquire(const ImageSlot& slot, wgpu::TextureFormat format, std::uint32_t width, std::uint32_t height,
                   std::uint32_t samples, std::uint32_t max_side, const Make& make) {
        Entry* entry = find(slot);
        if (entry && entry->image.format() == format && entry->image.width() >= width &&
            entry->image.height() >= height) {
            return entry->image;
        }
        const auto capacity = [&](std::uint32_t side) {
            return std::max(side, std::min((side + 255) / 256 * 256, max_side));
        };
        std::uint32_t capacity_width = capacity(width);
        std::uint32_t capacity_height = capacity(height);
        if (entry && entry->image.format() == format) {
            capacity_width = std::max(capacity_width, entry->image.width());
            capacity_height = std::max(capacity_height, entry->image.height());
        }
        return store(slot, make(capacity_width, capacity_height),
                     gpu::image_bytes(format, capacity_width, capacity_height, samples))
            .image;
    }

    void release(const ImageSlot& slot) { images_.erase(slot); }

    // Releases what kIntermediateImagePolicy says to, now that the frame's images are known.
    void end_frame() { gpu::evict(images_, frame_, kIntermediateImagePolicy); }

    [[nodiscard]] bool contains(const ImageSlot& slot) const { return images_.contains(slot); }
    [[nodiscard]] std::size_t size() const noexcept { return images_.size(); }
    [[nodiscard]] std::size_t bytes() const noexcept { return gpu::held_bytes(images_); }

private:
    gpu::CacheFrame frame_;
    std::unordered_map<ImageSlot, Entry, ImageSlotHash> images_;
};

} // namespace elg::detail

#endif // ELG_RENDER_INTERMEDIATE_IMAGES_H
