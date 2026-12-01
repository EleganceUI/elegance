// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The reactive graph runtime (design.md §6), in the style of the "Reactively" algorithm:
// writes push CHECK/DIRTY marks down the graph, reads pull: a node marked CHECK first brings
// its sources up to date and only re-runs if one of them actually changed.

#include <elg/reactive.h>

#include "reactive/runtime.h"

#include "core/app_errors.h"
#include "core/profile.h"
#include "core/scope_exit.h"

#include <elg/error.h>

#include <algorithm>
#include <atomic>
#include <deque>
#include <optional>
#include <ranges>
#include <thread>

namespace elg::detail {

namespace {

enum Status : int { clean = 0, check = 1, dirty = 2 };

// UI-thread state. The UI thread is fixed while an App runs; until then any thread may build
// views (e.g. tests).
ReactiveNode* g_observer = nullptr;
// Observers hidden by untrack(); restored when it ends.
std::vector<ReactiveNode*> g_hidden_observers;
Scope* g_scope = nullptr;
// Open batches and holds (DeferEffects): no flush starts until the last one ends.
int g_batch_depth = 0;
// Computed values and effects running now, nested; no flush starts inside them.
int g_running = 0;
bool g_flushing = false;
// Effects waiting to run, in the order they were scheduled: priority effects in a queue of their
// own, which a flush empties first. Disposed nodes remove themselves, so the queues never hold a
// dangling pointer, even when running one effect disposes others (e.g. If unmounting a branch).
std::deque<ReactiveNode*> g_priority_pending;
std::deque<ReactiveNode*> g_pending;
std::function<void()> g_effects_waker; // see set_effects_waker()
// The running App's UI thread; none (a default id) while no App runs. Other threads read it.
std::atomic<std::thread::id> g_ui_thread;

// Animated transactions (design.md §9.5).
std::shared_ptr<const Animation> g_transaction;      // with_animation in progress
const Animation* g_running_animation = nullptr;      // the transaction of the effect running now
std::shared_ptr<const Animation> g_flush_animation;  // latest transaction run in a flush
// Updates: every flush up to the next layout pass belongs to one (ELGSPEC-0003.R15).
std::uint64_t g_update = 1;

// Effect runs within one flush; beyond this, effects are almost certainly re-triggering each
// other in a cycle.
constexpr int kMaxEffectRuns = 100'000;

void remove_one(std::vector<ReactiveNode*>& nodes, ReactiveNode* node) {
    if (auto it = std::ranges::find(nodes, node); it != nodes.end()) {
        *it = nodes.back();
        nodes.pop_back();
    }
}

} // namespace

struct Runtime {
    static void dequeue(ReactiveNode* node) noexcept { node->queued_ = false; }
    static std::shared_ptr<const Animation> take_transaction(ReactiveNode* node) noexcept {
        return std::exchange(node->transaction_, nullptr);
    }
    static void set_priority(ReactiveNode* node) noexcept { node->priority_ = true; }

    static void mark(ReactiveNode* node, int status) {
        if (node->status_ >= status || node->disposed_) {
            return;
        }
        const bool was_clean = node->status_ == clean;
        node->status_ = status;
        if (node->kind_ == ReactiveNode::Kind::effect) {
            if (g_transaction) {
                node->transaction_ = g_transaction;
            }
            if (!node->queued_) {
                node->queued_ = true;
                const bool was_idle = g_priority_pending.empty() && g_pending.empty();
                (node->priority_ ? g_priority_pending : g_pending).push_back(node);
                if (was_idle && g_effects_waker) {
                    g_effects_waker();
                }
            }
        }
        if (was_clean) {
            for (ReactiveNode* observer : node->observers_) {
                mark(observer, check);
            }
        }
    }

    // Makes `source` a dependency of `observer`, the node running now (none: nothing to link).
    static void link(ReactiveNode* observer, ReactiveNode* source) {
        // A disposed node links to nothing: an effect disposed while it runs reads on, unsubscribed.
        if (!observer || observer == source || observer->disposed_ || source->disposed_) {
            return;
        }
        if (std::ranges::find(observer->sources_, source) == observer->sources_.end()) {
            observer->sources_.push_back(source);
            source->observers_.push_back(observer);
        }
    }

    static void unlink_sources(ReactiveNode* node) {
        for (ReactiveNode* source : node->sources_) {
            remove_one(source->observers_, node);
        }
        node->sources_.clear();
    }

    static Scope* owner(const ReactiveNode* node) noexcept { return node->owner_; }
    static void set_owner(ReactiveNode* node, Scope* scope) noexcept { node->owner_ = scope; }

    static void run(ReactiveNode* node) {
        unlink_sources(node); // dependencies are re-tracked on every run
        ReactiveNode* const previous = g_observer;
        g_observer = node;
        ++g_running;
        bool changed = false;
        try {
            changed = node->compute();
        } catch (...) {
            g_observer = previous;
            --g_running;
            node->status_ = clean;
            throw;
        }
        g_observer = previous;
        --g_running;
        if (changed && node->kind_ == ReactiveNode::Kind::computed) {
            for (ReactiveNode* observer : node->observers_) {
                observer->status_ = dirty;
            }
        }
    }
};

// --- ReactiveNode ---

ReactiveNode::ReactiveNode(Kind kind) noexcept : kind_(kind), status_(kind == Kind::signal ? clean : dirty) {}

ReactiveNode::~ReactiveNode() {
    dispose();
}

void ReactiveNode::track() {
#ifndef NDEBUG
    check_ui_thread(); // reads, too, belong to the UI thread: checked in debug builds
#endif
    // The reader depends on this node even when bringing it up to date throws (a computed value
    // that throws): it runs again once the computed value can recover.
    ReactiveNode* const observer = g_observer;
    if (kind_ != Kind::signal) {
        try {
            update();
        } catch (...) {
            Runtime::link(observer, this);
            throw;
        }
    }
    Runtime::link(observer, this);
}

void ReactiveNode::notify_changed() {
    for (auto& observer : observers_) {
        Runtime::mark(observer, dirty);
    }
}

void ReactiveNode::update() {
    if (disposed_) {
        return;
    }
    if (status_ == check) {
        // Bring sources up to date; one that changed marks this node dirty. One that throws does
        // too: this node then runs and meets the exception when it reads that source, instead of
        // staying unscheduled at `check`.
        for (std::size_t i = 0; i < sources_.size() && status_ != dirty; ++i) {
            try {
                sources_[i]->update();
            } catch (...) {
                status_ = dirty;
            }
        }
    }
    if (status_ == dirty) {
        Runtime::run(this);
    }
    status_ = clean;
}

void ReactiveNode::dispose() noexcept {
    if (disposed_) {
        return;
    }
    disposed_ = true;
    Runtime::unlink_sources(this);
    for (ReactiveNode* observer : observers_) {
        remove_one(observer->sources_, this);
    }
    observers_.clear();
    if (queued_) {
        std::erase(priority_ ? g_priority_pending : g_pending, this);
        queued_ = false;
    }
}

// --- Scope ---

Scope::~Scope() {
    for (auto& node : nodes_) {
        node->dispose();
    }
    for (auto& cleanup : std::ranges::reverse_view(cleanups_)) {
        cleanup();
    }
}

void Scope::adopt(std::shared_ptr<ReactiveNode> node) {
    nodes_.push_back(std::move(node));
}

void Scope::on_end(std::function<void()> cleanup) {
    cleanups_.push_back(std::move(cleanup));
}

Scope::Use::Use(Scope& scope) noexcept : previous_(g_scope) {
    g_scope = &scope;
}

Scope::Use::~Use() {
    g_scope = previous_;
}

Scope* current_scope() noexcept {
    return g_scope;
}

// --- Free functions ---

void start_effect(std::shared_ptr<EffectNode> effect, bool priority) {
    check_ui_thread();
    if (priority) {
        Runtime::set_priority(effect.get());
    }
    if (!g_scope) {
        throw UsageError("effect() must be called while building views (in a body or a reactive "
                         "argument), so it has an owner that ends it");
    }
    EffectNode* const node = effect.get();
    Runtime::set_owner(node, g_scope); // later runs build into it too
    g_scope->adopt(std::move(effect));
    // First run, establishing its dependencies. While an App runs, what it throws is reported,
    // and what it would have set keeps its default.
    run_app_code(AppCode::effect, [node] { node->update(); });
}

void check_ui_thread() {
    const std::thread::id ui = g_ui_thread.load(std::memory_order_relaxed);
    if (ui != std::thread::id() && ui != std::this_thread::get_id()) {
        throw UsageError("reactive state was used off the UI thread; state belongs to the UI thread "
                         "(design.md §6)");
    }
}

void track_reads(ReactiveNode& observer, const std::function<void()>& function) {
    Runtime::unlink_sources(&observer);
    add_reads(observer, function);
}

void add_reads(ReactiveNode& observer, const std::function<void()>& function) {
    ReactiveNode* const previous = std::exchange(g_observer, &observer);
    const ScopeExit restore([previous] { g_observer = previous; });
    function();
}

void begin_batch() noexcept {
    ++g_batch_depth;
}

void end_batch(bool flush) {
    if (--g_batch_depth == 0 && flush) {
        flush_effects();
    }
}

bool is_tracking() noexcept {
    return g_observer != nullptr;
}

// Untracked code runs with no current observer. Effects created inside it still track their own
// reads, since each effect makes itself the observer while it runs.
void begin_untracked() noexcept {
    g_hidden_observers.push_back(g_observer);
    g_observer = nullptr;
}

void end_untracked() noexcept {
    g_observer = g_hidden_observers.back();
    g_hidden_observers.pop_back();
}

void flush_effects() {
    // Not inside a batch or hold, an effect or computed value, or another flush: the effects stay
    // scheduled for the next flush allowed (ELGSPEC-0003.R5).
    if (g_batch_depth > 0 || g_running > 0 || g_flushing) {
        return;
    }
    if (g_priority_pending.empty() && g_pending.empty()) {
        return; // nothing to run
    }
    ELG_ZONE("Effects");
    g_flushing = true;
    struct Done {
        Done() = default;
        Done(const Done&) = delete;
        Done(Done&&) = delete;
        Done& operator=(const Done&) = delete;
        Done& operator=(Done&&) = delete;
        ~Done() { g_flushing = false; }
    };
    const Done done;
    int runs = 0;
    for (; !g_priority_pending.empty() || !g_pending.empty(); ++runs) {
        if (runs >= kMaxEffectRuns) {
            for (std::deque<ReactiveNode*>* queue : {&g_priority_pending, &g_pending}) {
                for (ReactiveNode* node : *queue) {
                    Runtime::dequeue(node);
                }
                queue->clear();
            }
            throw UsageError("effects keep re-triggering each other; an effect probably writes state "
                             "it also reads");
        }
        std::deque<ReactiveNode*>& queue = g_priority_pending.empty() ? g_pending : g_priority_pending;
        ReactiveNode* const node = queue.front();
        queue.pop_front();
        Runtime::dequeue(node);
        // Run inside the transaction that scheduled it, so animatable properties it sets animate.
        const std::shared_ptr<const Animation> transaction = Runtime::take_transaction(node);
        if (transaction) {
            g_flush_animation = transaction;
        }
        const Animation* const previous = std::exchange(g_running_animation, transaction.get());
        // In the scope that owns it, which owns what this run creates (ELGSPEC-0003.R9).
        std::optional<Scope::Use> in_owner;
        if (Scope* const owner = Runtime::owner(node)) {
            in_owner.emplace(*owner);
        }
        try {
            node->update();
        } catch (...) {
            g_running_animation = previous;
            // While an App runs: reported, and the effects still scheduled run on. The effect
            // keeps what it read before it threw.
            if (!reporting_app_errors()) {
                throw;
            }
            report_app_exception(std::current_exception(), AppCode::effect);
            continue;
        }
        g_running_animation = previous;
    }
    ELG_PLOT("Effects per flush", runs);
}

void set_effects_waker(std::function<void()> waker) {
    g_effects_waker = std::move(waker);
}

bool has_scheduled_effects() noexcept {
    return !g_priority_pending.empty() || !g_pending.empty();
}

std::shared_ptr<const Animation> begin_transaction(std::shared_ptr<const Animation> animation) {
    check_ui_thread();
    return std::exchange(g_transaction, std::move(animation));
}

void end_transaction(std::shared_ptr<const Animation> previous) noexcept {
    g_transaction = std::move(previous);
}

const Animation* current_animation() noexcept {
    return g_running_animation;
}

std::uint64_t current_update() noexcept {
    return g_update;
}

void end_update() noexcept {
    ++g_update;
}

std::shared_ptr<const Animation> take_flush_animation() noexcept {
    return std::exchange(g_flush_animation, nullptr);
}

void set_ui_thread(std::optional<std::thread::id> thread) noexcept {
    g_ui_thread.store(thread.value_or(std::thread::id()), std::memory_order_relaxed);
}

} // namespace elg::detail
