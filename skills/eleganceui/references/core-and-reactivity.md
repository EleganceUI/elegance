# Core Model, `elg!` DSL, Reactivity & Lifecycle

## `elg!` Macro Expansions

`elg!` compiles directly to standard Rust builder calls and trait methods:

| `elg!` Syntax | Rust Expansion / Behavior |
| --- | --- |
| `VStack(spacing: 12) { ... }` | `VStack::elg_new(()).spacing(12).elg_children(vec![...])` |
| `Button("Save", save)` | `Button::elg_new(("Save", save))` |
| `Text("{count} items")` | `Text::elg_new((move \|\| format!("{count} items"),))` |
| `.leading`, `.accent`, `.bold`, `.infinity` | Typed dot shorthand resolved via `DotValues` |
| `if cond { A() } else { B() }` | Reactive `If` view |
| `match mode { Mode::A => A(), Mode::B => B() }` | Reactive `match` view |
| `ForEach(items, id: \|x\| x.id) { item in ... }` | Keyed dynamic list reconciled in place |
| `{ rust_expr }` | Embeds any `IntoView` Rust expression |

### Custom Dot Shorthands & Builders

- Derive `DotValues` on unit enums to enable `.snake_case` shorthands wherever `T`, `impl Into<T>`, or `impl IntoProp<T>` is expected:

```rust
use eleganceui::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, DotValues)]
enum Tone {
    Neutral,
    Accent,
    Warning,
}
```

- Annotate inherent builder `impl` blocks with `#[elg_builder]` (or `#[elg_builder(constructor)]` when `pub fn new() -> Self` should be callable as `MyView()` inside `elg!`).

## Components (`#[component]`)

`#[component]` generates a `Component` struct that runs its body once per mount and compares props on parent updates so unchanged subtrees skip rebuilding. During in-place updates (`ViewNode::update`), `State::new` returns the existing handle keyed by source location so local state persists across prop updates.

```rust
use eleganceui::prelude::*;

#[component]
fn Badge(text: String, #[prop(default)] compact: bool) -> impl IntoView {
    let pad = if compact { 4.0 } else { 8.0 };

    elg! {
        Text(text)
            .font(.caption)
            .padding(horizontal: pad, vertical: 2)
            .background_in(.surface_raised, Capsule())
    }
}
```

## Fine-Grained Reactivity

Reactivity tracks reads at the property level rather than re-running component bodies:

- **`State<T>`:** `Copy` handle owning mutable state in the current `Scope`.
  - Tracked reads: `.get()` (clone), `.read()` (borrow), `.with(|v| ...)`.
  - Untracked read: `.peek()` (clone) or wrap reads in `untrack(|| ...)`.
  - Writes: `.set(v)`, `.write()`, `.update(|v| ...)`, `+=` / `-=` (numeric), `.toggle()` (`bool`).
- **`Binding<T>`:** `Copy` two-way reference for controls (`Toggle`, `TextField`, `Slider`, etc.). Create from `state.binding()` (or pass `State<T>` directly where `Into<Binding<T>>` is accepted) or `Binding::new(get, set)`.
- **`Computed<T>`:** `Copy` memoized derived value via `Computed::new(|| ...)` or `state.map(|v| ...)`. Recomputes lazily only when tracked dependencies change.
- **`effect(|| ...)`:** Runs immediately and re-runs whenever tracked reads change; disposed automatically when its owning `Scope` ends.
- **`Scope`:** Automatically created and disposed as views, conditional branches, and list items mount/unmount. Use `without_scope` only for app-wide state shared across windows.

## `Prop<T>` & `Environment`

- Any parameter accepting `impl IntoProp<T>` accepts a static value, `State<T>`, `Computed<T>`, `Signal<T>`, `Binding<T>`, a closure `move || -> T`, or `Prop::from_environment(move |env| -> T)`.
- Pass inherited values down a subtree with `.environment::<K>(value)` and read with `Environment::<K>::new().get()` or inside `Prop::from_environment`:

```rust
use eleganceui::prelude::*;

struct CompactKey;

impl EnvironmentKey for CompactKey {
    type Value = bool;
    const NAME: &'static str = "myapp.compact";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}
```

## Lifecycle, Scoped Tasks & Identity (`LifecycleExt`)

Every `IntoView` supports:

- `.on_appear(action)` — runs once after mount in the view's own scope (effects/timers created inside are cleaned up on unmount).
- `.on_disappear(action)` — runs when the view unmounts.
- `.on_change(value, action)` / `.on_change_with(value, action, options)` — runs `action(old, new)` on reactive change (`OnChangeOptions::initial(true)` also fires on mount).
- `.task(future_fn)` / `.task_id(id, future_fn)` — runs a scoped async/background task cancelled on unmount (and restarted when `id` changes).
- `.id(key)` — binds mounted identity to `key`; changing `key` disposes the old subtree (state, focus, scroll) and mounts a fresh instance.

```rust
use eleganceui::prelude::*;

#[component]
fn UserProfile(user_id: i64) -> impl IntoView {
    let status = State::new("Loading...".to_string());

    elg! {
        Text(status)
            .task_id(user_id, move |ctx| {
                ctx.spawn(
                    move |_token| format!("Loaded user #{user_id}"),
                    move |text| status.set(text),
                );
            })
            .on_appear(|| {})
            .on_disappear(|| {})
    }
}
```

## Upstream Documentation

- [Getting Started](https://github.com/EleganceUI/elegance/blob/main/docs/getting-started.md)
- [Core Model](https://github.com/EleganceUI/elegance/blob/main/docs/core-model.md)
- Examples: [counter.rs](https://github.com/EleganceUI/elegance/blob/main/examples/counter.rs), [todos/main.rs](https://github.com/EleganceUI/elegance/blob/main/examples/todos/main.rs)
