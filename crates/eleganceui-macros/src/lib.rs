//! `elg!`, a SwiftUI-style DSL for Elegance views, and `#[component]`. See the `eleganceui`
//! crate's docs for the syntax.

mod component;
mod derive;
mod dot;
mod dsl;
mod ext;
mod methods;
mod rewrite;
mod route;

use proc_macro::TokenStream;

/// Adds typed leading-dot helpers to public methods, so `.name` arguments are looked up in
/// the parameter type's `DotValues` (completion, and parameters of exactly that type). Bare
/// `#[elg_builder]` does not register a constructor.
///
/// `#[elg_builder(constructor)]` also implements `ElgNew<()>` for an inherent impl with
/// a safe, synchronous, nongeneric `fn new() -> Self` taking no arguments. This enables
/// `elg!(Name())` and named properties, but does not implement `Component` or `IntoView`.
/// Do not use it if `ElgNew<()>` is already implemented.
#[proc_macro_attribute]
pub fn elg_builder(attr: TokenStream, item: TokenStream) -> TokenStream {
    methods::expand(attr.into(), item.into()).into()
}

/// The same helpers as `#[elg_builder]` for the workspace's own crates, which cannot name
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

/// Makes a component from a function: its parameters become props, set by name in `elg!`
/// (`TodoRow(id: 1, title: t)`). Props must be `Clone + 'static`; mark optional ones
/// `#[prop(default)]` or `#[prop(default = expr)]` (an `Option<T>` prop defaults to `None`);
/// `expr` may be a leading-dot name, `#[prop(default = .compact)]`. A prop `children: Children` takes the
/// block of the component, and is empty without one. A `Prop<T>` prop is
/// reactive: its setter takes `impl IntoProp<T>` (a value, State, closure, `"{text}"`). Leading-dot names in
/// `elg!` are looked up in each prop's type (`#[derive(DotValues)]` enums, Elegance's types).
#[proc_macro_attribute]
pub fn component(attr: TokenStream, item: TokenStream) -> TokenStream {
    component::expand(attr.into(), item.into()).into()
}
