# Core Model

## The `elg!` DSL

`elg!` is a compile-time macro that expands directly into standard Rust builder calls and trait methods. Anything written in `elg!` can also be written in plain Rust.

| Syntax | Expansion |
| --- | --- |
| `VStack(spacing: 12) { ... }` | `ChildrenExt::children(VStack::elg_new(()).spacing(12), [...])` |
| `Button("Save", save)` | `Button::elg_new(("Save", save))` |
| `Text("{count} items")` | `Text::elg_new((move \|\| format!("{count} items"),))` |
| `.leading`, `.accent`, `.bold` | Typed dot shorthand resolved from the parameter's `DotValues` |
| `if cond { A() } else { B() }` | Reactive `If` view |
| `match mode { Mode::A => A(), Mode::B => B() }` | Reactive match view switching arms |
| `ForEach(items, id: \|x\| x.id) { item in ... }` | Keyed dynamic list reconciled in place |
| `{ rust_expr }` | Embeds any `IntoView` expression |

### Custom Dot Shorthands (`#[derive(DotValues)]`)

Unit enums deriving `DotValues` automatically gain `.snake_case` dot shorthands wherever that type (or `impl Into<T>` / `impl IntoProp<T>`) is expected in `elg!`:

```rust
use eleganceui::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, DotValues)]
enum Tone {
    Neutral,
    Accent,
    Warning,
}
```

## Components (`#[component]`)

`#[component]` turns a function into a `Component` struct that runs its body once per mount and compares props on parent updates so unchanged subtrees skip rebuilding:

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

A prop that is a closure is an `impl Fn(..)`, and callers pass any closure:

```rust
use eleganceui::prelude::*;

#[component]
fn MemberRow(
    name: String,
    on_rename: impl Fn(String),
    #[prop(default)] on_remove: impl Fn(),
) -> impl IntoView {
    elg! {
        HStack {
            Text(name.clone())
            Button("Capitalize", move || on_rename(name.to_uppercase()))
            Button("Remove", on_remove)
        }
    }
}

fn row(name: State<String>) -> impl IntoView {
    elg! { MemberRow(name: name.get(), on_rename: move |new| name.set(new)) }
}
```

The component keeps the closure, so the body gets one that it can clone, call as often as it likes and hand on to other components. One with `#[prop(default)]` does nothing where it is not given; an `Option<impl Fn()>` is `None` there, and is set with the closure itself.

Modifiers used *on* a component are the ones it derives: `#[derive(ViewExt)]` under `#[component]` for all, `#[derive(LayoutExt, EventExt)]` for some. See [Modifiers of Your Components](modifiers.md#modifiers-of-your-components).

### Components as Structs (`#[component(constructor)]`)

A component that has methods of its own is a struct that implements `Component`. `#[component(constructor)]` on the `impl` with its methods lets `elg!` make it by its name, with `pub fn new() -> Self`, and takes the methods as named arguments:

```rust
use eleganceui::prelude::*;

#[derive(Default, LayoutExt, ChildrenExt)]
struct Card {
    title: String,
    children: Children,
}

#[component(constructor)]
impl Card {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }
}

impl Component for Card {
    fn body(&self) -> impl IntoView {
        elg! {
            VStack(spacing: 8) {
                Text(self.title.clone())
                { self.children.clone() }
            }
        }
    }
}

fn members() -> impl IntoView {
    elg! {
        Card(title: "Members") {
            Text("Ada")
            Text("Grace")
        }
        .padding(16)
    }
}
```

Without `constructor` the attribute only makes dot shorthands work in the methods' arguments. That is for what `elg!` does not make by name: the options of a modifier of your own (`.outlined(color: .accent)`), and the trait that adds it.

### Updating in Place

When a component updates in place (`ViewNode::update`), `State::new` returns the existing state handle keyed by source location so local state survives prop changes.

## Fine-Grained Reactivity

Elegance tracks reads at the property level rather than re-running component trees on every state change.

- **`State<T>`:** `Copy` handle owning mutable reactive state scoped to the current `Scope`. Read with `.get()` (tracked clone), `.read()` (tracked borrow), `.peek()` (untracked clone), or `.with(|v| ...)`. Write with `.set(v)`, `.write()`, or `.update(|v| ...)`. Numeric `State` supports `+=`, `-=`, and `State<bool>` supports `.toggle()`.
- **`Binding<T>`:** `Copy` two-way reactive reference passed to controls (`Toggle`, `TextField`, `Slider`, etc.). Derive from `State::binding()` or build a custom getter/setter with `Binding::new(get, set)`.
- **`Computed<T>`:** `Copy` memoized derived value (`Computed::new(|| ...)` or `state.map(|v| ...)`). Recomputes lazily only when its tracked dependencies change.
- **`effect(|| ...)`:** Runs a side effect now and whenever any tracked reactive handle read inside it changes. Disposed automatically when its owning `Scope` ends.
- **`untrack(|| ...)`:** Reads reactive state without subscribing the enclosing effect or `Prop`.
- **`Scope`:** Owns states, computed values, effects, and timers created while it is current. Views automatically create and dispose scopes as branches mount and unmount.

> Do not call `.clone()` on `State`, `Binding`, `Computed`, or `Signal`: they are `Copy` handles into the reactive arena.

## `Prop<T>` and `Environment`

- **`Prop<T>`:** Any view property accepting `impl IntoProp<T>` takes either a static value, a `State<T>`, a `Computed<T>`, a `Signal<T>`, a `Binding<T>`, a closure `move || -> T`, or `Prop::from_environment(move |env| -> T)`.
- **`EnvironmentKey` & `.environment::<K>(value)`:** Inherited values passed down a view subtree (theme, color scheme, tokens, tint, font, disabled state, router navigator, custom app keys). Read during view construction with `Environment::<K>::new().get()` or inside `Prop::from_environment`.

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

## View Lifecycle, Tasks, and Identity (`LifecycleExt`, `Placement`)

The views of the framework, and components that derive `LifecycleExt`, have the lifecycle modifiers. `.id(...)` is in `Placement`, which every view has (both are imported via `eleganceui::prelude::*`):

- **`.on_appear(action)`:** Runs once after the update that mounts the view, in the view's own scope (timers and effects started inside it end when the view unmounts).
- **`.on_disappear(action)`:** Runs when a mounted view unmounts (branch closes, list item removed, window closes).
- **`.on_change(value, action)` / `.on_change_with(value, action, options)`:** Observes a reactive value and runs `action(old, new)` whenever it changes (optionally firing on initial mount via `OnChangeOptions::initial(true)`).
- **`.task(future_fn)` / `.task_id(id, future_fn)`:** Spawns an async background task scoped to the view's lifetime; cancelled automatically on unmount (and restarted when `id` changes in `.task_id`).
- **`.id(key)`:** Ties a view's mounted identity to `key`; changing `key` disposes the old subtree (including its local `State`, focus, and scroll position) and mounts a fresh instance.

```rust
use eleganceui::prelude::*;

#[component]
fn UserProfile(user_id: i64) -> impl IntoView {
    let status = State::new("Loading...".to_string());

    elg! {
        Text(status)
            .task_id(user_id, move |ctx| {
                ctx.spawn(
                    // On a worker thread
                    move |_token| format!("Loaded user #{user_id}"),
                    // Back on the UI thread
                    move |text| status.set(text),
                );
            })
            .on_appear(|| { /* mounted */ })
            .on_disappear(|| { /* cleaned up */ })
    }
}
```
