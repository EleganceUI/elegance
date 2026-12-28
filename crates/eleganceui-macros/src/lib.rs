//! `elg!`, a SwiftUI-style DSL for Elegance views, and `#[component]`. See the `eleganceui`
//! crate's docs for the syntax.

mod component;
mod derive;
mod dot;
mod dsl;
mod ext;
mod methods;
mod param;
mod rewrite;
mod route;

use proc_macro::TokenStream;

/// The same helpers as `#[component]` on an impl or a trait, for the workspace's own crates, which cannot name
/// `::eleganceui`: it names `::elg_core` and `::elg_ui`. For an inherent impl or an extension trait
/// whose methods take `self` by value, which is what the modifiers and builders of `elg-ui` are.
#[proc_macro_attribute]
pub fn dot_helpers(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return syn::Error::new(
            proc_macro2::Span::call_site(),
            "#[dot_helpers] takes no arguments",
        )
        .to_compile_error()
        .into();
    }

    methods::expand_workspace(item.into()).into()
}

/// Makes an enum's unit variants leading-dot names, in snake_case: with
/// `enum Density { Compact, Comfortable }`, `.compact` works wherever a `Density` (or
/// `impl Into<Density>`, `impl IntoProp<Density>`) is expected in `elg!`.
#[proc_macro_derive(DotValues)]
pub fn derive_dot_values(input: TokenStream) -> TokenStream {
    derive::expand(input.into()).into()
}

/// Defines a family of modifiers of `elg-ui`. Not for use.
#[doc(hidden)]
#[proc_macro_attribute]
pub fn modifier_family(hook: TokenStream, input: TokenStream) -> TokenStream {
    ext::modifier_family(hook.into(), input.into()).into()
}

/// Gives a component every modifier that the views of the framework have. For some of them, derive a family, such as
/// [`macro@LayoutExt`].
///
/// The modifiers go around the component, which is still of its own type after them. On a function, write the derive
/// under `#[component]`:
///
/// ```ignore
/// #[component]
/// #[derive(ViewExt)]
/// fn Badge(text: String) -> impl IntoView {
///     elg! { Text(text) }
/// }
///
/// elg! { Badge(text: "New").padding(8).background(.accent) }
/// ```
///
/// # Choosing modifiers
///
/// `#[ext(except(EventExt))]` under the derive leaves families out. `#[ext(only(padding, on_click))]` gives the
/// modifiers that it names and no others; `shadow` brings `shadow_with`, which `elg!` calls for named options. A family
/// can be named among them.
///
/// Single modifiers are methods of the component itself, so they come before those of `Placement`, which give another
/// type: `Avatar().padding(8).grid_cell_columns(2)`. Families are in either order.
///
/// # Placing them
///
/// A component that says itself where its modifiers go has a prop or a field of type `ViewModifiers`, and puts it on a
/// view with `.modifiers(..)`. `#[ext(..)]` on one names the families it takes, and one without takes the others:
///
/// ```ignore
/// #[component]
/// #[derive(ViewExt)]
/// fn Field(
///     label: String,
///     modifiers: ViewModifiers,
///     #[ext(EventExt)] input: ViewModifiers,
/// ) -> impl IntoView {
///     elg! {
///         VStack {
///             Text(label)
///             Rectangle().modifiers(input)
///         }
///         .modifiers(modifiers)
///     }
/// }
/// ```
///
/// A family that no field takes is an error, and so is a field for a family that the component does not have. The single
/// modifiers of `only(..)` go to the `ViewModifiers` without an `#[ext(..)]`, which a struct needs to have; a function
/// that has none is given one, whose modifiers go around it.
#[proc_macro_derive(ViewExt, attributes(ext))]
pub fn derive_view_ext(input: TokenStream) -> TokenStream {
    ext::derive_every_family(input.into()).into()
}

/// Gives a component one family of modifiers: padding, frames and ratios, and what observes the size. See [`macro@ViewExt`].
#[proc_macro_derive(LayoutExt, attributes(ext))]
pub fn derive_layout_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("LayoutExt", input.into()).into()
}

/// Gives a component one family of modifiers: backgrounds, borders, overlays, clipping, shadows, filters and transforms. See [`macro@ViewExt`].
#[proc_macro_derive(StyleExt, attributes(ext))]
pub fn derive_style_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("StyleExt", input.into()).into()
}

/// Gives a component one family of modifiers: the font, the color and the lines of text. See [`macro@ViewExt`].
#[proc_macro_derive(TextExt, attributes(ext))]
pub fn derive_text_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("TextExt", input.into()).into()
}

/// Gives a component one family of modifiers: clicks, the pointer, keys, gestures, focus, drag and drop, and selection. See [`macro@ViewExt`].
#[proc_macro_derive(EventExt, attributes(ext))]
pub fn derive_event_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("EventExt", input.into()).into()
}

/// Gives a component one family of modifiers: popovers, sheets, alerts, tooltips and menus. See [`macro@ViewExt`].
#[proc_macro_derive(OverlayExt, attributes(ext))]
pub fn derive_overlay_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("OverlayExt", input.into()).into()
}

/// Gives a component one family of modifiers: animations, keyframes and matched geometry. See [`macro@ViewExt`].
#[proc_macro_derive(AnimationExt, attributes(ext))]
pub fn derive_animation_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("AnimationExt", input.into()).into()
}

/// Gives a component one family of modifiers: the environment, the theme, tokens and the styles of controls. See [`macro@ViewExt`].
#[proc_macro_derive(EnvironmentExt, attributes(ext))]
pub fn derive_environment_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("EnvironmentExt", input.into()).into()
}

/// Gives a component one family of modifiers: what runs as it appears, disappears or changes, and tasks. See [`macro@ViewExt`].
#[proc_macro_derive(LifecycleExt, attributes(ext))]
pub fn derive_lifecycle_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("LifecycleExt", input.into()).into()
}

/// Gives a component one family of modifiers: what it is to a screen reader. See [`macro@ViewExt`].
#[proc_macro_derive(AccessibilityExt, attributes(ext))]
pub fn derive_accessibility_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("AccessibilityExt", input.into()).into()
}

/// Gives a component one family of modifiers: modifiers of the app's own. See [`macro@ViewExt`].
#[proc_macro_derive(ModifierExt, attributes(ext))]
pub fn derive_modifier_ext(input: TokenStream) -> TokenStream {
    ext::derive_family("ModifierExt", input.into()).into()
}

/// Lets a struct take a block in `elg!`, in its field `children: Children`.
#[proc_macro_derive(ChildrenExt)]
pub fn derive_children_ext(input: TokenStream) -> TokenStream {
    ext::derive_children(input.into()).into()
}

/// Derives `Routable` for a URL-path route enum.
///
/// Supports `#[route("/channels/:guild/:channel", view: ChannelView)]`, `#[nest("/...")]`,
/// `#[child]` nested route enums, stacked `#[layout(...)]`, layout resets (`#[layout(none)]` and
/// `#[layout(reset_to: ...)]`), `#[query]` / `#[query(default)]` / repeated `Vec<T>` query
/// params, `#[hash]`, `#[title(...)]`, `#[redirect(...)]`, and `#[fallback]`.
#[proc_macro_derive(
    Route,
    attributes(
        route,
        nest,
        child,
        layout,
        query,
        hash,
        title,
        redirect,
        fallback,
        route_crate
    )
)]
pub fn derive_route(input: TokenStream) -> TokenStream {
    route::expand(input.into()).into()
}

/// Derives `RouteParam` for an enum whose variants have no fields, for one to be a field of a route or the value of a
/// query parameter: `#[query] tab: SettingsTab`, `nav.query_binding::<SettingsTab>("tab")`.
///
/// A variant is written in a URL as its name in kebab-case (`DateAdded` is `date-added`), or as `#[param("...")]`
/// says.
#[proc_macro_derive(RouteParam, attributes(param, route_crate))]
pub fn derive_route_param(input: TokenStream) -> TokenStream {
    param::expand(input.into()).into()
}

/// Defines dot markers, conversions, and their per-target completion namespaces.
#[proc_macro]
pub fn dots(input: TokenStream) -> TokenStream {
    dot::expand(input.into()).into()
}

/// Builds a view from a SwiftUI-style description. The example is the syntax of the bindings that
/// this was made for; not every view in it is made for the DSL yet (see the `eleganceui` crate):
///
/// ```ignore
/// elg! {
///     VStack(alignment: .leading, spacing: 12) {
///         Text("Todos").font(.large_title)
///         HStack {
///             TextField("What needs doing?", draft, on_submit: add)
///             Button("Add", add).disabled(draft.map(String::is_empty))
///         }
///         if todos.read().is_empty() {
///             Text("Nothing left to do.").foreground_style(.secondary)
///         } else {
///             ScrollView { LazyVStack { ForEach(todos, id: |t| t.id) { todo in TodoRow(todo: todo.clone(), todos: todos) } } }
///         }
///     }
///     .padding(24)
/// }
/// ```
#[proc_macro]
pub fn elg(input: TokenStream) -> TokenStream {
    dsl::expand(input.into()).into()
}

/// Makes a component from a function, or lets `elg!` call the methods of one that is a struct.
///
/// # On a function
///
/// Its parameters become props, set by name in `elg!`
/// (`TodoRow(id: 1, title: t)`). Props must be `Clone + 'static`; mark optional ones
/// `#[prop(default)]` or `#[prop(default = expr)]` (an `Option<T>` prop defaults to `None`);
/// `expr` may be a leading-dot name, `#[prop(default = .compact)]`. A prop `children: Children` takes the
/// block of the component, and is empty without one. A `#[derive(..)]` under `#[component]` is on the struct that
/// the component is: `#[derive(ViewExt)]` gives it the modifiers of views. A `Prop<T>` prop is
/// reactive: its setter takes `impl IntoProp<T>` (a value, State, closure, `"{text}"`). Leading-dot names in
/// `elg!` are looked up in each prop's type (`#[derive(DotValues)]` enums, Elegance's types).
///
/// # On the methods of a struct
///
/// `#[component(constructor)]` goes on the impl with the methods of a struct that implements `Component` itself. `elg!`
/// makes the struct with its `pub fn new() -> Self`, and the methods are its named arguments:
///
/// ```ignore
/// #[component(constructor)]
/// impl Card {
///     pub fn new() -> Self { Self::default() }
///
///     pub fn density(mut self, density: Density) -> Self { .. }
/// }
///
/// elg! { Card(density: .compact) }
/// ```
///
/// Leading-dot names are looked up in the types of the parameters of the public methods. Without `constructor` that is
/// all it does, which is what the options of a modifier need, and a trait that adds modifiers of an app: neither is made
/// by its name in `elg!`.
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    component::expand(attr.into(), item.into()).into()
}
