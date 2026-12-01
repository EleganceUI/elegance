// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include <elg/embedded_host.h>

#include "animation/frame_clock.h"
#include "app/run_state.h"
#include "core/app_errors.h"
#include "core/profile.h"
#include "core/scope_exit.h"
#include "core/ui_tasks.h"
#include "reactive/runtime.h"
#include "reactive/timers.h"
#include "gpu/device.h"
#include "gpu/shared_image_import.h"
#include "render/embedded_renderer.h"
#include "render/frame_mailbox.h"
#include "render/render_session.h"
#include "text/text_system.h"
#include "view/event_dispatcher.h"
#include "view/floating.h"
#include "view/path_cache.h"
#include "view/view_node.h"
#include "view/window_services.h"

#include <elg/animation.h>
#include <elg/environment.h>
#include <elg/error.h>
#include <elg/prop.h>
#include <elg/reactive.h>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <format>
#include <mutex>
#include <thread>

namespace elg::detail {

namespace {

double seconds_now() {
    return std::chrono::duration<double>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

// What an embedded UI's elements need from the host (ELGSPEC-0038.R12): the clipboard goes through the host's functions;
// popups, tooltips and text input need a window system, and do nothing.
class EmbeddedServices final : public WindowServices {
public:
    explicit EmbeddedServices(const EmbeddedHostDesc& host) noexcept : host_(&host) {}

    void start_text_input(bool) override {}
    void stop_text_input() override {}
    void set_text_input_area(Rect, float) override {}
    std::string clipboard_text() override { return host_->clipboard_get ? host_->clipboard_get() : std::string(); }
    void set_clipboard_text(const std::string& text) override {
        if (host_->clipboard_set) {
            host_->clipboard_set(text);
        }
    }
    void wake_at(double seconds) override {
        if (!wake_ || seconds < *wake_) {
            wake_ = seconds;
        }
    }
    void open_popup(PopupRequest request) override {
        if (request.on_close) {
            request.on_close(); // never opened: closed as far as its view is concerned
        }
    }
    void close_menus(int) override {}
    void close_menus_then(std::function<void()> action) override {
        if (action) {
            action();
        }
    }
    void close_tooltip() override {}
    void close_popup(std::uint64_t) override {}
    void move_popup(std::uint64_t, Rect) override {}
    [[nodiscard]] int menu_level() const override { return -1; }

    [[nodiscard]] std::optional<double> wake() const noexcept { return wake_; }
    bool take_due(double now) noexcept {
        if (wake_ && *wake_ <= now) {
            wake_.reset();
            return true;
        }
        return false;
    }

private:
    const EmbeddedHostDesc* host_;
    std::optional<double> wake_;
};

} // namespace

// An embedded UI. Member order matters as in a window of App::run: `scope` and `dirty` exist before mounting, and the
// scope ends first, in the destructor, so effects and timers are disposed before the elements they update.
class EmbeddedUi {
public:
    EmbeddedUi(std::uint32_t id_, const EmbeddedUiDesc& desc_, const EmbeddedHostDesc& host, TextSystem& text)
        : id(id_), scale(desc_.scale), size(desc_.size), scheme(desc_.dark ? ColorScheme::dark : ColorScheme::light),
          services(host), root(mount(text, desc_.content)) {}

    EmbeddedUi(const EmbeddedUi&) = delete;
    EmbeddedUi& operator=(const EmbeddedUi&) = delete;
    EmbeddedUi(EmbeddedUi&&) = delete;
    EmbeddedUi& operator=(EmbeddedUi&&) = delete;
    ~EmbeddedUi() { scope.reset(); }

    std::unique_ptr<Element> mount(TextSystem& text, const std::function<View()>& content) {
        const Scope::Use use(*scope);
        // State that elements read while they paint, which they don't track themselves (colors of the environment): when
        // it changes, they all paint again.
        paint_reads = std::make_shared<EffectNode>([this] {
            ++paint_epoch;
            dirty = true;
        });
        start_effect(paint_reads);
        environment.set<ColorSchemeKey>(scheme);
        const EnvironmentScope environment_scope(environment);
        const View view = content();
        return std::make_unique<FloatingLayerElement>(lower(view, LowerContext{.text = &text,
                                                                              .needs_frame = &dirty,
                                                                              .tree_changed = &tree_changed,
                                                                              .environment = environment,
                                                                              .focus = &focus,
                                                                              .services = &services}));
    }

    std::uint32_t id;
    float scale;
    std::optional<Size> size;
    State<ColorScheme> scheme;
    EnvironmentValues environment;
    bool dirty = true;
    bool tree_changed = false; // If/ForEach added or removed elements
    bool animating = false;    // the last frame had animations in progress
    bool first_frame_done = false;
    Size last_size;
    std::uint32_t last_pixel_width = 0;
    std::uint32_t last_pixel_height = 0;
    EmbeddedServices services;
    FocusManager focus{&services}; // outlives the tree (elements let go of it when destroyed)
    std::unique_ptr<Scope> scope = std::make_unique<Scope>();
    std::uint64_t paint_epoch = 0;
    std::uint64_t atlas_layout = 0;
    std::shared_ptr<EffectNode> paint_reads;
    std::unique_ptr<Element> root;
    PathCache paths;
    EventDispatcher events{*root, focus};
};

class EmbeddedImage {
public:
    EmbeddedImage(std::unique_ptr<gpu::SharedImage> made, std::uint64_t generation_, const void* owner_)
        : image(std::move(made)), generation(generation_), owner(owner_) {}
    std::unique_ptr<gpu::SharedImage> image;
    std::uint64_t generation;
    const void* owner; // the host that shared it
};

class EmbeddedTimeline {
public:
    EmbeddedTimeline(std::unique_ptr<gpu::SharedTimeline> made, std::uint64_t generation_, const void* owner_)
        : timeline(std::move(made)), generation(generation_), owner(owner_) {}
    std::unique_ptr<gpu::SharedTimeline> timeline;
    std::uint64_t generation;
    const void* owner;
};

struct EmbeddedHost::Impl {
    explicit Impl(EmbeddedHostDesc desc_) : desc(std::move(desc_)) {}

    // Starts the run that the first UI begins (ELGSPEC-0038.R5): what App::run does for the UI thread.
    void begin_run();
    void end_run_now();
    // Any thread, also inside Elegance calls: what the host's function throws goes to the UI thread, as from other
    // foreign threads.
    void wake() const {
        // Not again from inside itself: a failure of the host's function is posted to the UI thread, which wakes it.
        thread_local const Impl* waking = nullptr;
        if (desc.wake && waking != this) {
            const Impl* const outer = std::exchange(waking, this);
            const ScopeExit done([outer] { waking = outer; });
            run_foreign_callback([this] { desc.wake(); });
        }
    }
    // The next time the host must be woken with nothing else happening: a timer, a hover delay, a caret blink.
    [[nodiscard]] std::optional<double> next_deadline() const;
    void publish_deadline();
    // After a call that may have changed a UI: the host is woken when it needs a frame, and the timer thread learns of
    // the delays that the call started (a hover delay, a long press).
    void touched(EmbeddedUi& ui, bool redraw);
    void timer_loop();
    void check_thread() const;
    // The render side runs on the thread that began it, which is not the UI thread (ELGSPEC-0038.R4).
    void check_render_thread() const;

    EmbeddedHostDesc desc;
    std::vector<std::unique_ptr<EmbeddedUi>> uis;
    std::uint32_t next_id = 1;
    // The thread that made the first UI; the default id when there is none. Read on the render thread too.
    std::atomic<std::thread::id> ui_thread{};
    std::unique_ptr<TextSystem> text;
    FrameMailbox mailbox;
    RenderKept kept; // what the render side keeps for a new device
    std::unique_ptr<EmbeddedRenderer> renderer;
    std::optional<std::thread::id> render_thread;
    std::optional<std::pair<std::uint32_t, std::uint32_t>> adapter; // the PCI ids of the adapter of the first device
    std::uint64_t generation = 0; // of the renderer: what was shared with an earlier one is stale
    std::shared_ptr<const Animation> transaction; // of the last update, for the next frame
    bool running = false;

    // The thread that wakes the host when a timer or a delay is due (timers only run when the UI thread asks).
    std::thread timer_thread;
    std::mutex timer_mutex;
    std::condition_variable timer_cv;
    std::optional<double> timer_deadline;
    bool timer_stop = false;
};

void EmbeddedHost::Impl::begin_run() {
    if (!try_begin_run(RunKind::embedded)) {
        throw UsageError(current_run() == RunKind::app ? "embedded UIs can't be made while an App runs"
                                                        : "the process has embedded UIs of another host already");
    }
    // What it started is ended again if a later step fails.
    bool started = false;
    const ScopeExit rollback([&] {
        if (!started) {
            end_run_now();
        }
    });
    ui_thread = std::this_thread::get_id();
    set_ui_thread(std::this_thread::get_id());
    begin_ui_releases();
    begin_app_errors();
    text = std::make_unique<TextSystem>();
    text->atlas.set_on_ready([this] { wake(); });
    set_ui_task_waker([this] { wake(); });
    begin_ui_tasks();
    set_effects_waker([this] { wake(); });
    timer_stop = false;
    timer_deadline.reset();
    timer_thread = std::thread([this] { timer_loop(); });
    running = true;
    started = true;
}

void EmbeddedHost::Impl::end_run_now() {
    {
        const std::lock_guard lock(timer_mutex);
        timer_stop = true;
    }
    timer_cv.notify_all();
    if (timer_thread.joinable()) {
        timer_thread.join();
    }
    set_effects_waker({});
    set_ui_task_waker({});
    end_ui_tasks();
    if (text) {
        text->atlas.set_on_ready({});
    }
    // After the UIs are gone: their views' timers and on_disappear actions end with them.
    cancel_all_timers();
    clear_lifecycle_actions();
    text.reset();
    end_app_errors();
    end_ui_releases();
    set_frame_time(0); // no frame is going on: as before the first update
    set_ui_thread(std::nullopt);
    ui_thread = std::thread::id{};
    running = false;
    end_run();
}

void EmbeddedHost::Impl::check_thread() const {
    const std::thread::id ui = ui_thread;
    if (ui != std::thread::id{} && ui != std::this_thread::get_id()) {
        throw UsageError("embedded UIs: this function must be called on the UI thread, the one that made the first UI");
    }
}

void EmbeddedHost::Impl::check_render_thread() const {
    if (!renderer || !render_thread) {
        throw UsageError("embedded UIs: render_begin() must be called first");
    }
    if (*render_thread != std::this_thread::get_id()) {
        throw UsageError("embedded UIs: the render calls must all be made on the thread that called render_begin()");
    }
}

std::optional<double> EmbeddedHost::Impl::next_deadline() const {
    std::optional<double> deadline = next_timer_due();
    for (const auto& ui : uis) {
        for (const std::optional<double> due : {ui->events.next_deadline(), ui->services.wake()}) {
            if (due && (!deadline || *due < *deadline)) {
                deadline = due;
            }
        }
    }
    return deadline;
}

void EmbeddedHost::Impl::publish_deadline() {
    const std::optional<double> deadline = next_deadline();
    {
        const std::lock_guard lock(timer_mutex);
        timer_deadline = deadline;
    }
    timer_cv.notify_all();
}

void EmbeddedHost::Impl::touched(EmbeddedUi& ui, bool redraw) {
    if (redraw) {
        ui.dirty = true;
        wake();
    }
    publish_deadline();
}

void EmbeddedHost::Impl::timer_loop() {
    std::unique_lock lock(timer_mutex);
    while (!timer_stop) {
        if (!timer_deadline) {
            timer_cv.wait(lock);
            continue;
        }
        const double now = seconds_now();
        if (*timer_deadline <= now) {
            timer_deadline.reset(); // the host calls update(), which publishes the next one
            lock.unlock();
            wake();
            lock.lock();
            continue;
        }
        const double wait = *timer_deadline - now;
        timer_cv.wait_for(lock, std::chrono::duration<double>(wait));
    }
}

EmbeddedHost::EmbeddedHost(EmbeddedHostDesc desc) : impl_(std::make_unique<Impl>(std::move(desc))) {
    if (!impl_->desc.wake) {
        throw UsageError("EmbeddedHost: the host must give a function that wakes it");
    }
}

EmbeddedHost::~EmbeddedHost() {
    impl_->renderer.reset(); // the render side ends first: it draws what the UIs posted
    if (impl_->running) { // on the UI thread: the C layer checks before it frees a host
        impl_->uis.clear();
        impl_->end_run_now();
    }
}

EmbeddedUi& EmbeddedHost::create_ui(const EmbeddedUiDesc& desc) {
    Impl& self = *impl_;
    if (!desc.content) {
        throw UsageError("EmbeddedHost::create_ui(): the UI needs content");
    }
    if (!(desc.scale > 0)) {
        throw UsageError("EmbeddedHost::create_ui(): the scale must be above 0");
    }
    const bool first = !self.running;
    if (first) {
        self.begin_run();
    } else {
        self.check_thread();
    }
    try {
        self.uis.push_back(std::make_unique<EmbeddedUi>(self.next_id, desc, self.desc, *self.text));
    } catch (...) {
        if (first) {
            self.end_run_now();
        }
        throw;
    }
    ++self.next_id;
    self.wake(); // it needs its first frame
    return *self.uis.back();
}

void EmbeddedHost::destroy_ui(EmbeddedUi& ui) {
    Impl& self = *impl_;
    self.check_thread();
    const auto found = std::ranges::find_if(self.uis, [&](const auto& entry) { return entry.get() == &ui; });
    if (found == self.uis.end()) {
        throw UsageError("EmbeddedHost::destroy_ui(): not a UI of this host");
    }
    self.mailbox.post(RemoveWindowCommand{ui.id});
    self.uis.erase(found);
    if (self.uis.empty()) {
        self.end_run_now();
    }
}

EmbeddedUpdate EmbeddedHost::update() {
    Impl& self = *impl_;
    self.check_thread();
    if (!self.running) {
        return {};
    }
    for (const auto& ui : self.uis) {
        if (self.text->atlas.has_uploads()) {
            ui->dirty = true; // glyphs finished on the workers: draw them
        }
        if (ui->events.tick()) { // hover changes whose delay has passed
            ui->dirty = true;
        }
        if (ui->services.take_due(seconds_now())) { // e.g. the caret blinking
            ui->dirty = true;
        }
    }
    flush_effects();
    run_ui_releases(); // what other threads let go of
    run_ui_tasks();
    flush_effects();
    // What escaped app code is reported and the host goes on; running out of memory in app code ends it.
    const AppErrorHandler handler = [](const std::exception_ptr&, AppCode) { return ErrorAction::resume; };
    const std::exception_ptr end = handle_app_errors(handler);
    flush_effects();
    run_due_timers(seconds_now());
    flush_effects();
    if (end) {
        std::rethrow_exception(end);
    }
    set_frame_time(seconds_now());
    flush_effects();
    // Views just added appear, and views gone disappear; what they write takes effect in the next frame too.
    while (run_lifecycle_actions()) {
        flush_effects();
    }
    for (const auto& ui : self.uis) {
        if (ui->events.release_disabled()) {
            ui->dirty = true;
        }
    }
    self.transaction = take_flush_animation();
    EmbeddedUpdate result;
    result.frame_needed = std::ranges::any_of(self.uis, [](const auto& ui) { return ui->dirty || ui->animating; });
    self.publish_deadline();
    result.next_due = self.next_deadline();
    return result;
}

std::vector<EmbeddedUiChange> EmbeddedHost::frame() {
    Impl& self = *impl_;
    self.check_thread();
    std::vector<EmbeddedUiChange> changed;
    if (!self.running) {
        return changed;
    }
    const LayoutAnimationScope layout_animation(self.transaction.get());
    for (const auto& entry : self.uis) {
        EmbeddedUi& ui = *entry;
        if (!ui.dirty && !ui.animating) {
            continue;
        }
        ELG_ZONE("Embedded frame");
        const DeferEffects drawing; // what layout and paint write waits for the next flush
        ui.dirty = false;
        if (std::exchange(ui.atlas_layout, self.text->atlas.layout()) != self.text->atlas.layout()) {
            ++ui.paint_epoch; // the glyphs the elements drew moved
        }
        // Lays out the root view in the UI, at the size given or, without one, at the size it asks for.
        WindowFrame frame;
        frame.window_id = ui.id;
        frame.scale = ui.scale;
        frame.list.clear_color = Color::clear;
        frame.background = resolve_theme_color(ui.environment, ThemeColor::background);
        frame.list.scale = ui.scale;
        const LayoutScaleScope layout_scale(ui.scale);
        Size size;
        {
            ELG_ZONE("Layout");
            const Size fitted = ui.root->size_that_fits({});
            size = ui.size.value_or(fitted);
            const ProposedSize proposal{size.width, size.height};
            ui.root->place(aligned_position({0, 0, size.width, size.height}, ui.size ? ui.root->size_that_fits(proposal) : fitted,
                                            Alignment::center),
                           proposal);
            ui.root->notify_render_size(ui.scale);
        }
        frame.pixel_width = static_cast<int>(std::ceil(size.width * ui.scale));
        frame.pixel_height = static_cast<int>(std::ceil(size.height * ui.scale));
        {
            ELG_ZONE("Paint");
            const PathCache::Use paths(ui.paths);
            const PaintScope paint(ui.paint_epoch);
            add_reads(*ui.paint_reads, [&] { ui.root->paint(frame.list); });
        }
        ui.paths.end_frame();
        if (std::exchange(ui.tree_changed, false) && ui.events.revalidate()) {
            ui.dirty = true; // layout added or removed elements (lazy stacks)
        }
        ui.animating = frame.list.animating;
        {
            const std::uint64_t layout = self.text->atlas.layout(); // what the uploads taken now are for
            if (std::vector<GlyphUpload> uploads = self.text->atlas.take_uploads(); !uploads.empty()) {
                self.mailbox.post(AtlasUploadCommand{std::move(uploads), layout});
            }
        }
        EmbeddedUiChange change{.ui = &ui,
                                .size = size,
                                .pixel_width = static_cast<std::uint32_t>(frame.pixel_width),
                                .pixel_height = static_cast<std::uint32_t>(frame.pixel_height)};
        if (!ui.first_frame_done) {
            change.flags |= EmbeddedUiChange::first;
        }
        if (ui.first_frame_done && (size.width != ui.last_size.width || size.height != ui.last_size.height ||
                                    change.pixel_width != ui.last_pixel_width ||
                                    change.pixel_height != ui.last_pixel_height)) {
            change.flags |= EmbeddedUiChange::size_changed;
        }
        ui.first_frame_done = true;
        ui.last_size = size;
        ui.last_pixel_width = change.pixel_width;
        ui.last_pixel_height = change.pixel_height;
        self.mailbox.post(std::move(frame));
        changed.push_back(change);
        // Content may have moved under the pointer (scrolling, animations).
        if (ui.events.refresh_hover()) {
            ui.dirty = true;
        }
    }
    // What this frame's flushes changed is laid out: the next flush starts a new update.
    end_update();
    app_frame_ended();
    self.publish_deadline();
    return changed;
}

bool EmbeddedHost::pointer_moved(EmbeddedUi& ui, Point location) {
    impl_->check_thread();
    const bool redraw = ui.events.pointer_moved(location);
    impl_->touched(ui, redraw);
    return ui.events.consumed();
}

bool EmbeddedHost::pointer_button(EmbeddedUi& ui, PointerEvent::Kind kind, Point location, MouseButton button,
                                  int click_count, KeyModifiers modifiers) {
    impl_->check_thread();
    const bool redraw = ui.events.pointer_button(kind, location, button, click_count, modifiers);
    impl_->touched(ui, redraw);
    return ui.events.consumed();
}

bool EmbeddedHost::pointer_left(EmbeddedUi& ui) {
    impl_->check_thread();
    const bool redraw = ui.events.pointer_left();
    impl_->touched(ui, redraw);
    return ui.events.consumed();
}

bool EmbeddedHost::scroll(EmbeddedUi& ui, const ScrollEvent& event) {
    impl_->check_thread();
    const bool redraw = ui.events.scroll(event);
    impl_->touched(ui, redraw);
    return ui.events.consumed();
}

bool EmbeddedHost::key(EmbeddedUi& ui, const KeyEvent& event) {
    impl_->check_thread();
    const bool redraw = ui.events.key(event);
    impl_->touched(ui, redraw);
    return ui.events.consumed();
}

bool EmbeddedHost::text_input(EmbeddedUi& ui, const TextInputEvent& event) {
    impl_->check_thread();
    const bool redraw = ui.events.text_input(event);
    impl_->touched(ui, redraw);
    return ui.events.consumed();
}

bool EmbeddedHost::focus(EmbeddedUi& ui, bool focused) {
    impl_->check_thread();
    if (focused) {
        return false;
    }
    const bool redraw = ui.events.focus(nullptr);
    impl_->touched(ui, redraw);
    return redraw;
}

PointerStyle EmbeddedHost::pointer_style(EmbeddedUi& ui) {
    impl_->check_thread();
    return ui.events.pointer_inside() ? ui.events.pointer_style() : PointerStyle::arrow;
}

EmbeddedRenderCaps EmbeddedHost::render_begin(std::uint32_t adapter_vendor_id, std::uint32_t adapter_device_id) {
    Impl& self = *impl_;
    if (self.ui_thread.load() == std::this_thread::get_id()) {
        throw UsageError("embedded UIs: the render calls can't be made on the UI thread");
    }
    if (self.render_thread && *self.render_thread != std::this_thread::get_id()) {
        throw UsageError("embedded UIs: the render calls must all be made on the thread that called render_begin()");
    }
    self.renderer.reset(); // a device before it, lost: ends with what was shared with it
    ++self.generation;
    // After a lost device the new one is on the adapter the host's images are on: the one the host named, or the one
    // the first device was made on.
    if (adapter_vendor_id == 0 && adapter_device_id == 0 && self.adapter) {
        adapter_vendor_id = self.adapter->first;
        adapter_device_id = self.adapter->second;
    }
    auto renderer = std::make_unique<EmbeddedRenderer>(self.mailbox, self.kept, adapter_vendor_id, adapter_device_id);
    const std::uint32_t vendor = renderer->adapter_vendor_id();
    const std::uint32_t device = renderer->adapter_device_id();
    if ((adapter_vendor_id != 0 && adapter_vendor_id != vendor) ||
        (adapter_device_id != 0 && adapter_device_id != device)) {
        throw GpuError(std::format("the GPU is {:#x}:{:#x}, not the adapter {:#x}:{:#x} that the host named", vendor,
                                   device, adapter_vendor_id, adapter_device_id));
    }
    const gpu::SharedCapabilities shared = gpu::shared_capabilities(renderer->device());
    EmbeddedRenderCaps caps;
    caps.image_kinds = shared.image_kinds;
    caps.sync_kinds = shared.sync_kinds;
    caps.max_texture_side = renderer->device().max_texture_side();
    caps.adapter_vendor_id = vendor;
    caps.adapter_device_id = device;
    if (!self.adapter) {
        self.adapter = std::pair{vendor, device}; // the first device's: a later one after a loss stays on it
    }
    self.renderer = std::move(renderer);
    self.render_thread = std::this_thread::get_id();
    return caps;
}

void EmbeddedHost::render_end() {
    Impl& self = *impl_;
    if (self.render_thread && *self.render_thread != std::this_thread::get_id()) {
        throw UsageError("embedded UIs: the render calls must all be made on the thread that called render_begin()");
    }
    self.renderer.reset();
    ++self.generation;
    self.render_thread.reset();
    self.adapter.reset(); // the host ended the render side on purpose: the next device may be on another adapter
}

EmbeddedImage* EmbeddedHost::share_image(const EmbeddedImageDesc& desc) {
    Impl& self = *impl_;
    self.check_render_thread();
    gpu::SharedImageDescriptor descriptor;
    descriptor.kind = desc.kind;
    descriptor.format = desc.format;
    descriptor.width = desc.width;
    descriptor.height = desc.height;
    descriptor.memory_handle = desc.memory_handle;
    descriptor.vk_image_create_info = desc.vk_image_create_info;
    descriptor.vk_memory_type_index = desc.vk_memory_type_index;
    descriptor.vk_dedicated_allocation = desc.vk_dedicated_allocation;
    descriptor.vk_allocation_size = desc.vk_allocation_size;
    return new EmbeddedImage(gpu::import_shared_image(self.renderer->device(), descriptor), self.generation, &self);
}

EmbeddedTimeline* EmbeddedHost::share_timeline(std::uint32_t kind, std::uint32_t handle) {
    Impl& self = *impl_;
    self.check_render_thread();
    return new EmbeddedTimeline(gpu::import_shared_timeline(self.renderer->device(), kind, handle), self.generation,
                                &self);
}

void EmbeddedHost::free_image(EmbeddedImage* image) noexcept {
    delete image;
}

void EmbeddedHost::free_timeline(EmbeddedTimeline* timeline) noexcept {
    delete timeline;
}

EmbeddedRenderResult EmbeddedHost::render(const EmbeddedRenderRequest& request) {
    Impl& self = *impl_;
    self.check_render_thread();
    EmbeddedRenderResult result;
    if (request.ui == nullptr || request.target == nullptr) {
        throw UsageError("EmbeddedHost::render(): a UI and an image to draw into are needed");
    }
    const auto foreign = [&](const auto* shared) { return shared != nullptr && shared->owner != &self; };
    if (foreign(request.target) || foreign(request.backdrop) || foreign(request.acquire.timeline) ||
        foreign(request.backdrop_acquire.timeline)) {
        throw UsageError("EmbeddedHost::render(): an image or timeline of another host");
    }
    if (request.target->generation != self.generation ||
        (request.acquire.timeline != nullptr && request.acquire.timeline->generation != self.generation)) {
        result.status = EmbeddedRenderStatus::stale_handle;
        return result;
    }
    gpu::SyncPoint acquire;
    acquire.timeline = request.acquire.timeline != nullptr ? request.acquire.timeline->timeline.get() : nullptr;
    acquire.value = request.acquire.value;
    acquire.vk_old_layout = request.acquire.vk_old_layout;
    acquire.vk_new_layout = request.acquire.vk_new_layout;
    if (request.backdrop != nullptr && request.backdrop->generation != self.generation) {
        result.status = EmbeddedRenderStatus::stale_handle;
        return result;
    }
    gpu::SyncPoint backdrop_acquire;
    if (request.backdrop_acquire.timeline != nullptr) {
        if (request.backdrop_acquire.timeline->generation != self.generation) {
            result.status = EmbeddedRenderStatus::stale_handle;
            return result;
        }
        backdrop_acquire.timeline = request.backdrop_acquire.timeline->timeline.get();
    }
    backdrop_acquire.value = request.backdrop_acquire.value;
    backdrop_acquire.vk_old_layout = request.backdrop_acquire.vk_old_layout;
    backdrop_acquire.vk_new_layout = request.backdrop_acquire.vk_new_layout;
    const EmbeddedRenderer::Result drawn =
        self.renderer->render(request.ui->id, *request.target->image, acquire,
                              request.backdrop != nullptr ? request.backdrop->image.get() : nullptr, backdrop_acquire);
    switch (drawn.status) {
    case EmbeddedRenderer::Status::ok: result.status = EmbeddedRenderStatus::ok; break;
    case EmbeddedRenderer::Status::device_lost: result.status = EmbeddedRenderStatus::device_lost; break;
    case EmbeddedRenderer::Status::size_mismatch: result.status = EmbeddedRenderStatus::size_mismatch; break;
    case EmbeddedRenderer::Status::no_frame: result.status = EmbeddedRenderStatus::no_frame; break;
    }
    result.target = {drawn.target.kind, drawn.target.handle, drawn.target.value, drawn.target.vk_old_layout,
                     drawn.target.vk_new_layout};
    result.backdrop = {drawn.backdrop.kind, drawn.backdrop.handle, drawn.backdrop.value, drawn.backdrop.vk_old_layout,
                       drawn.backdrop.vk_new_layout};
    return result;
}

std::uint32_t EmbeddedHost::id(const EmbeddedUi& ui) noexcept {
    return ui.id;
}

FrameMailbox& EmbeddedHost::frame_mailbox() noexcept {
    return impl_->mailbox;
}

RenderKept& EmbeddedHost::render_kept() noexcept {
    return impl_->kept;
}

void EmbeddedHost::set_scale(EmbeddedUi& ui, float scale) {
    impl_->check_thread();
    if (!(scale > 0)) {
        throw UsageError("EmbeddedHost::set_scale(): the scale must be above 0");
    }
    ui.scale = scale;
    ++ui.paint_epoch;
    impl_->touched(ui, true);
}

void EmbeddedHost::set_size(EmbeddedUi& ui, std::optional<Size> size) {
    impl_->check_thread();
    ui.size = size;
    impl_->touched(ui, true);
}

void EmbeddedHost::set_dark(EmbeddedUi& ui, bool dark) {
    impl_->check_thread();
    ui.scheme = dark ? ColorScheme::dark : ColorScheme::light; // its effects schedule the frame and wake the host
}

} // namespace elg::detail
