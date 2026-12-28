// `#[derive(Route)]` for strongly-typed URL-path enums implementing `Routable`.
//
// Supported attributes:
// - Enum-level:
//   - `#[layout(LayoutView)]` or `#[layout(LayoutView(prop: expr))]` (repeatable)
//   - `#[nest("/prefix")]`
//   - `#[route_crate(::elg_ui)]` (internal crate path override; defaults to `::eleganceui`)
// - Variant-level:
//   - `#[route("/path/:param/..rest")]`
//   - `#[route("/path/:param", view: MyView)]`
//   - `#[route("/path/:param", view: MyView(prop: expr), title: "Title")]`
//   - `#[nest("/prefix/:param")]` (for variants containing a `#[child]` nested route enum)
//   - `#[child]` (on a single-field tuple variant, or on a specific field inside a variant)
//   - `#[layout(MyLayout)]`, `#[layout(MyLayout(param))]`, `#[layout(MyLayout(prop: expr))]`
//   - `#[layout(none)]` (clears all ancestor layouts)
//   - `#[layout(reset_to: FreshLayout)]` (clears ancestor layouts and starts a fresh stack)
//   - `#[title("Title")]` or `#[title(format!(...))]`
//   - `#[redirect("/target")]` or `#[redirect(AppRoute::Home)]`
//   - `#[fallback]` (matches any unmatched URL, tried last)
// - Field-level:
//   - `#[query]`, `#[query(default)]`, `#[query("name")]`, `#[query(name = "name", default)]`
//   - `#[hash]`
//   - `#[child]`

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Attribute, Data, DeriveInput, Expr, Field, Fields, GenericArgument, Ident, LitStr, Path,
    PathArguments, Token, Type, Variant,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

pub fn expand(input: TokenStream) -> TokenStream {
    match expand_inner(input) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

enum Segment {
    Static(String),
    Param(Ident),
    Rest(Ident),
}

fn parse_pattern(lit: &LitStr) -> syn::Result<Vec<Segment>> {
    let raw = lit.value();
    let trimmed = raw.trim();
    let mut segments = Vec::new();
    let mut seen_rest = false;

    for part in trimmed.split('/') {
        if part.is_empty() {
            continue;
        }

        if seen_rest {
            return Err(syn::Error::new(
                lit.span(),
                "catch-all `..rest` segment must be the last segment of the route pattern",
            ));
        }

        if let Some(name) = part.strip_prefix("..") {
            let ident = parse_segment_ident(name, lit.span(), "catch-all parameter")?;
            segments.push(Segment::Rest(ident));
            seen_rest = true;
        } else if let Some(name) = part.strip_prefix(':') {
            let ident = parse_segment_ident(name, lit.span(), "path parameter")?;
            segments.push(Segment::Param(ident));
        } else {
            segments.push(Segment::Static(part.to_owned()));
        }
    }

    Ok(segments)
}

fn parse_segment_ident(name: &str, span: Span, kind: &str) -> syn::Result<Ident> {
    if name.is_empty() {
        return Err(syn::Error::new(span, format!("expected a name for {kind}")));
    }

    syn::parse_str::<Ident>(name)
        .map_err(|_| syn::Error::new(span, format!("invalid {kind} identifier `{name}`")))
}

/// View constructor specification in `view: ...` or `#[layout(...)]`.
#[derive(Clone)]
enum ViewSpec {
    /// Bare path (`ChannelView` or `views::ChannelView`): auto-forwards route fields when used on
    /// `view:`, or constructs with `elg_new(())` when used on `#[layout(...)]`.
    Path(Path),
    /// Explicit call with named or shorthand props: `WorkspaceLayout(id)` or
    /// `WorkspaceLayout(workspace_id: id)`.
    Call { path: Path, args: Vec<ViewArg> },
    /// Arbitrary Rust expression (e.g. a closure `|| Text::new("Hi")` or function call).
    Expr(Expr),
}

#[derive(Clone)]
enum ViewArg {
    Named(Ident, Expr),
    Shorthand(Ident),
}

impl Parse for ViewSpec {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        // Closure or non-path expression.
        if input.peek(Token![|]) || input.peek(Token![move]) {
            return Ok(Self::Expr(input.parse()?));
        }

        let path: Path = input.parse()?;

        if input.peek(syn::token::Paren) {
            let content;
            syn::parenthesized!(content in input);
            let mut args = Vec::new();

            while !content.is_empty() {
                if content.peek(Ident) && content.peek2(Token![:]) {
                    let name: Ident = content.parse()?;
                    let _colon: Token![:] = content.parse()?;
                    let value: Expr = content.parse()?;
                    args.push(ViewArg::Named(name, value));
                } else if content.peek(Ident)
                    && (content.peek2(Token![,]) || content.peek2(syn::parse::End))
                {
                    let name: Ident = content.parse()?;
                    args.push(ViewArg::Shorthand(name));
                } else {
                    // Arbitrary positional expression: treat whole thing as a plain function call.
                    let rest: Punctuated<Expr, Token![,]> =
                        content.parse_terminated(Expr::parse, Token![,])?;
                    let mut exprs = Vec::new();
                    for prev in args {
                        match prev {
                            ViewArg::Shorthand(ident) => {
                                exprs.push(syn::parse_quote!(#ident));
                            }
                            ViewArg::Named(ident, _) => {
                                return Err(syn::Error::new_spanned(
                                    ident,
                                    "cannot mix named `prop: expr` arguments with positional arguments",
                                ));
                            }
                        }
                    }
                    exprs.extend(rest);
                    return Ok(Self::Expr(syn::parse_quote!(#path(#(#exprs),*))));
                }

                if content.peek(Token![,]) {
                    let _comma: Token![,] = content.parse()?;
                }
            }

            Ok(Self::Call { path, args })
        } else {
            Ok(Self::Path(path))
        }
    }
}

impl ViewSpec {
    fn layout_id(&self) -> String {
        match self {
            Self::Path(path) | Self::Call { path, .. } => path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect::<Vec<_>>()
                .join("::"),
            Self::Expr(expr) => quote!(#expr).to_string(),
        }
    }

    fn expand_layout(&self, krate: &TokenStream) -> TokenStream {
        match self {
            Self::Path(path) => quote! {
                {
                    #[allow(unused_imports)]
                    use #krate::__private::ElgNew as _;
                    #krate::IntoView::into_view(#path::elg_new(()))
                }
            },
            Self::Call { path, args } => {
                let setters = args.iter().map(|arg| match arg {
                    ViewArg::Shorthand(ident) => {
                        quote!(.#ident(::core::clone::Clone::clone(#ident)))
                    }
                    ViewArg::Named(name, expr) => quote!(.#name(#expr)),
                });

                quote! {
                    {
                        #[allow(unused_imports)]
                        use #krate::__private::ElgNew as _;
                        #krate::IntoView::into_view(#path::elg_new(()) #(#setters)*)
                    }
                }
            }
            Self::Expr(expr) => quote! {
                #krate::IntoView::into_view(#expr)
            },
        }
    }

    fn expand_route_view(
        &self,
        krate: &TokenStream,
        variant_fields: &[FieldInfo],
        is_tuple: bool,
    ) -> TokenStream {
        match self {
            Self::Path(path) => {
                let forwarded: Vec<&FieldInfo> =
                    variant_fields.iter().filter(|f| !f.is_child).collect();

                if forwarded.is_empty() {
                    quote! {
                        {
                            #[allow(unused_imports)]
                            use #krate::__private::ElgNew as _;
                            #krate::IntoView::into_view(#path::elg_new(()))
                        }
                    }
                } else if is_tuple {
                    let bindings = forwarded.iter().map(|f| {
                        let binding = &f.binding;
                        quote!(::core::clone::Clone::clone(#binding))
                    });

                    quote! {
                        {
                            #[allow(unused_imports)]
                            use #krate::__private::ElgNew as _;
                            #krate::IntoView::into_view(#path::elg_new((#(#bindings,)*)))
                        }
                    }
                } else {
                    let setters = forwarded.iter().map(|f| {
                        let name = f.name.as_ref().expect("struct field has name");
                        let binding = &f.binding;
                        quote!(.#name(::core::clone::Clone::clone(#binding)))
                    });

                    quote! {
                        {
                            #[allow(unused_imports)]
                            use #krate::__private::ElgNew as _;
                            #krate::IntoView::into_view(#path::elg_new(()) #(#setters)*)
                        }
                    }
                }
            }
            Self::Call { path, args } => {
                let setters = args.iter().map(|arg| match arg {
                    ViewArg::Shorthand(ident) => {
                        quote!(.#ident(::core::clone::Clone::clone(#ident)))
                    }
                    ViewArg::Named(name, expr) => quote!(.#name(#expr)),
                });

                quote! {
                    {
                        #[allow(unused_imports)]
                        use #krate::__private::ElgNew as _;
                        #krate::IntoView::into_view(#path::elg_new(()) #(#setters)*)
                    }
                }
            }
            Self::Expr(expr) => match expr {
                Expr::Closure(_) => quote! {
                    #krate::IntoView::into_view((#expr)())
                },
                other => quote! {
                    #krate::IntoView::into_view(#other)
                },
            },
        }
    }
}

/// Parsed `#[layout(...)]` attribute.
enum LayoutAttr {
    None,
    ResetTo(ViewSpec),
    Push(ViewSpec),
}

impl Parse for LayoutAttr {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.peek(Ident) {
            let fork = input.fork();
            let ident: Ident = fork.parse()?;

            if ident == "none" && fork.is_empty() {
                let _: Ident = input.parse()?;
                return Ok(Self::None);
            }

            if ident == "reset_to" && fork.peek(Token![:]) {
                let _: Ident = input.parse()?;
                let _: Token![:] = input.parse()?;
                let spec: ViewSpec = input.parse()?;
                return Ok(Self::ResetTo(spec));
            }
        }

        Ok(Self::Push(input.parse()?))
    }
}

/// Parsed `#[route("/path", view: ..., title: ...)]` attribute.
struct RouteAttr {
    pattern: LitStr,
    view: Option<ViewSpec>,
    title: Option<Expr>,
}

impl Parse for RouteAttr {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let pattern: LitStr = input.parse()?;
        let mut view = None;
        let mut title = None;

        while input.peek(Token![,]) {
            let _: Token![,] = input.parse()?;
            if input.is_empty() {
                break;
            }

            let key: Ident = input.parse()?;
            if input.peek(Token![:]) {
                let _: Token![:] = input.parse()?;
            } else if input.peek(Token![=]) {
                let _: Token![=] = input.parse()?;
            } else {
                return Err(syn::Error::new_spanned(
                    key,
                    "expected `:` or `=` after option name in `#[route(...)]`",
                ));
            }

            if key == "view" {
                view = Some(input.parse()?);
            } else if key == "title" {
                title = Some(input.parse()?);
            } else {
                return Err(syn::Error::new_spanned(
                    key,
                    "unknown option in `#[route(...)]`; expected `view` or `title`",
                ));
            }
        }

        Ok(Self {
            pattern,
            view,
            title,
        })
    }
}

/// Parsed `#[query]` / `#[query(default)]` / `#[query("q")]` / `#[query(name = "q", default)]`.
#[derive(Default)]
struct QueryAttr {
    name: Option<String>,
    use_default: bool,
}

impl Parse for QueryAttr {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut out = Self::default();

        while !input.is_empty() {
            if input.peek(LitStr) {
                let lit: LitStr = input.parse()?;
                out.name = Some(lit.value());
            } else {
                let key: Ident = input.parse()?;

                if key == "default" {
                    out.use_default = true;
                } else if key == "name" {
                    if input.peek(Token![=]) {
                        let _: Token![=] = input.parse()?;
                    } else {
                        let _: Token![:] = input.parse()?;
                    }
                    let lit: LitStr = input.parse()?;
                    out.name = Some(lit.value());
                } else {
                    return Err(syn::Error::new_spanned(
                        key,
                        "expected `default`, `name = \"...\"`, or a string literal in `#[query(...)]`",
                    ));
                }
            }

            if input.peek(Token![,]) {
                let _: Token![,] = input.parse()?;
            }
        }

        Ok(out)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TypeShape {
    Option,
    Vec,
    Plain,
}

fn type_shape(ty: &Type) -> TypeShape {
    if let Type::Path(path) = ty
        && let Some(last) = path.path.segments.last()
        && let PathArguments::AngleBracketed(args) = &last.arguments
        && args.args.len() == 1
        && matches!(args.args.first(), Some(GenericArgument::Type(_)))
    {
        if last.ident == "Option" {
            return TypeShape::Option;
        }
        if last.ident == "Vec" {
            return TypeShape::Vec;
        }
    }

    TypeShape::Plain
}

enum FieldRole {
    PathOrRest,
    Query { key: String, use_default: bool },
    Hash,
    Child,
}

struct FieldInfo {
    name: Option<Ident>,
    binding: Ident,
    ty: Type,
    shape: TypeShape,
    role: FieldRole,
    is_child: bool,
}

enum VariantKind {
    Route(Vec<Segment>),
    Nest { prefix: Vec<Segment> },
    Fallback,
}

struct VariantSpec {
    ident: Ident,
    is_tuple: bool,
    is_unit: bool,
    fields: Vec<FieldInfo>,
    kind: VariantKind,
    view: Option<ViewSpec>,
    reset_layouts: bool,
    layouts: Vec<ViewSpec>,
    title: Option<Expr>,
    redirect: Option<Expr>,
}

fn parse_field(index: usize, field: &Field) -> syn::Result<FieldInfo> {
    let binding = field
        .ident
        .clone()
        .unwrap_or_else(|| format_ident!("__field_{index}"));
    let mut role = FieldRole::PathOrRest;
    let mut is_child = false;

    for attr in &field.attrs {
        if attr.path().is_ident("query") {
            let parsed = if matches!(attr.meta, syn::Meta::Path(_)) {
                QueryAttr::default()
            } else {
                attr.parse_args::<QueryAttr>()?
            };
            let key = parsed.name.unwrap_or_else(|| {
                field
                    .ident
                    .as_ref()
                    .map_or_else(|| format!("q{index}"), ToString::to_string)
            });
            role = FieldRole::Query {
                key,
                use_default: parsed.use_default,
            };
        } else if attr.path().is_ident("hash") {
            role = FieldRole::Hash;
        } else if attr.path().is_ident("child") {
            role = FieldRole::Child;
            is_child = true;
        }
    }

    Ok(FieldInfo {
        name: field.ident.clone(),
        binding,
        ty: field.ty.clone(),
        shape: type_shape(&field.ty),
        role,
        is_child,
    })
}

fn parse_variant(variant: &Variant, enum_nest: &[Segment]) -> syn::Result<VariantSpec> {
    let (is_unit, is_tuple, mut fields) = match &variant.fields {
        Fields::Unit => (true, false, Vec::new()),
        Fields::Unnamed(unnamed) => {
            let mut list = Vec::new();
            for (i, field) in unnamed.unnamed.iter().enumerate() {
                list.push(parse_field(i, field)?);
            }
            (false, true, list)
        }
        Fields::Named(named) => {
            let mut list = Vec::new();
            for (i, field) in named.named.iter().enumerate() {
                list.push(parse_field(i, field)?);
            }
            (false, false, list)
        }
    };

    let mut route_attr: Option<RouteAttr> = None;
    let mut nest_lit: Option<LitStr> = None;
    let mut variant_has_child = false;
    let mut is_fallback = false;
    let mut reset_layouts = false;
    let mut layouts = Vec::new();
    let mut title: Option<Expr> = None;
    let mut redirect: Option<Expr> = None;

    for attr in &variant.attrs {
        if attr.path().is_ident("route") {
            let parsed: RouteAttr = attr.parse_args()?;
            if parsed.title.is_some() {
                title = parsed.title.clone();
            }
            route_attr = Some(parsed);
        } else if attr.path().is_ident("nest") {
            nest_lit = Some(attr.parse_args::<LitStr>()?);
        } else if attr.path().is_ident("child") {
            variant_has_child = true;
        } else if attr.path().is_ident("fallback") {
            is_fallback = true;
        } else if attr.path().is_ident("layout") {
            match attr.parse_args::<LayoutAttr>()? {
                LayoutAttr::None => {
                    reset_layouts = true;
                    layouts.clear();
                }
                LayoutAttr::ResetTo(spec) => {
                    reset_layouts = true;
                    layouts.clear();
                    layouts.push(spec);
                }
                LayoutAttr::Push(spec) => {
                    layouts.push(spec);
                }
            }
        } else if attr.path().is_ident("title") {
            title = Some(attr.parse_args::<Expr>()?);
        } else if attr.path().is_ident("redirect") {
            redirect = Some(attr.parse_args::<Expr>()?);
        }
    }

    if variant_has_child && !fields.iter().any(|f| f.is_child) {
        if fields.len() == 1 {
            fields[0].role = FieldRole::Child;
            fields[0].is_child = true;
        } else {
            return Err(syn::Error::new_spanned(
                &variant.ident,
                "`#[child]` on a multi-field variant requires marking the nested route field with `#[child]`",
            ));
        }
    }

    let child_count = fields.iter().filter(|f| f.is_child).count();
    if child_count > 1 {
        return Err(syn::Error::new_spanned(
            &variant.ident,
            "a route variant can have at most one `#[child]` field",
        ));
    }

    let has_child = child_count == 1;
    let view = route_attr.as_ref().and_then(|r| r.view.clone());

    let kind = if is_fallback {
        VariantKind::Fallback
    } else if has_child {
        let mut prefix = clone_segments(enum_nest);
        if let Some(lit) = &nest_lit {
            prefix.extend(parse_pattern(lit)?);
        } else if let Some(route) = &route_attr {
            prefix.extend(parse_pattern(&route.pattern)?);
        }
        if prefix.iter().any(|seg| matches!(seg, Segment::Rest(_))) {
            return Err(syn::Error::new_spanned(
                &variant.ident,
                "`#[nest(...)]` prefix cannot contain a catch-all `..rest` segment",
            ));
        }
        VariantKind::Nest { prefix }
    } else if let Some(route) = &route_attr {
        let mut segments = clone_segments(enum_nest);
        segments.extend(parse_pattern(&route.pattern)?);
        VariantKind::Route(segments)
    } else if let Some(lit) = &nest_lit {
        let mut segments = clone_segments(enum_nest);
        segments.extend(parse_pattern(lit)?);
        VariantKind::Route(segments)
    } else {
        return Err(syn::Error::new_spanned(
            &variant.ident,
            "every variant of `#[derive(Route)]` needs `#[route(\"/...\")]`, `#[nest(\"/...\")]` with `#[child]`, or `#[fallback]`",
        ));
    };

    Ok(VariantSpec {
        ident: variant.ident.clone(),
        is_tuple,
        is_unit,
        fields,
        kind,
        view,
        reset_layouts,
        layouts,
        title,
        redirect,
    })
}

fn clone_segments(segments: &[Segment]) -> Vec<Segment> {
    segments
        .iter()
        .map(|seg| match seg {
            Segment::Static(s) => Segment::Static(s.clone()),
            Segment::Param(id) => Segment::Param(id.clone()),
            Segment::Rest(id) => Segment::Rest(id.clone()),
        })
        .collect()
}

fn pattern_for_variant(spec: &VariantSpec) -> TokenStream {
    let variant = &spec.ident;

    if spec.is_unit {
        quote!(Self::#variant)
    } else if spec.is_tuple {
        let bindings = spec.fields.iter().map(|f| &f.binding);
        quote!(Self::#variant(#(#bindings),*))
    } else {
        let names = spec.fields.iter().map(|f| &f.binding);
        quote!(Self::#variant { #(#names),* })
    }
}

fn construct_variant(spec: &VariantSpec) -> TokenStream {
    let variant = &spec.ident;

    if spec.is_unit {
        quote!(Self::#variant)
    } else if spec.is_tuple {
        let bindings = spec.fields.iter().map(|f| &f.binding);
        quote!(Self::#variant(#(#bindings),*))
    } else {
        let names = spec.fields.iter().map(|f| &f.binding);
        quote!(Self::#variant { #(#names),* })
    }
}

fn parse_query_and_hash_fields(spec: &VariantSpec, helpers: &TokenStream) -> Vec<TokenStream> {
    let mut stmts = Vec::new();

    for field in &spec.fields {
        let binding = &field.binding;
        let ty = &field.ty;

        match &field.role {
            FieldRole::Query { key, use_default } => {
                let stmt = match field.shape {
                    TypeShape::Option => quote! {
                        let #binding: #ty = #helpers::parse_query_option(__url, #key);
                    },
                    TypeShape::Vec => quote! {
                        let #binding: #ty = #helpers::parse_query_vec(__url, #key);
                    },
                    TypeShape::Plain if *use_default => quote! {
                        let #binding: #ty = #helpers::parse_query_default(__url, #key);
                    },
                    TypeShape::Plain => quote! {
                        let #binding: #ty = #helpers::parse_query_required(__url, #key)?;
                    },
                };
                stmts.push(stmt);
            }
            FieldRole::Hash => {
                let stmt = match field.shape {
                    TypeShape::Option => quote! {
                        let #binding: #ty = #helpers::parse_hash_option(__url);
                    },
                    TypeShape::Plain | TypeShape::Vec => quote! {
                        let #binding: #ty = #helpers::parse_hash_default(__url);
                    },
                };
                stmts.push(stmt);
            }
            FieldRole::PathOrRest | FieldRole::Child => {}
        }
    }

    stmts
}

fn write_query_and_hash_fields(spec: &VariantSpec, helpers: &TokenStream) -> Vec<TokenStream> {
    let mut stmts = Vec::new();

    for field in &spec.fields {
        let binding = &field.binding;

        match &field.role {
            FieldRole::Query { key, use_default } => {
                let stmt = match field.shape {
                    TypeShape::Option => quote! {
                        #helpers::write_query_option(&mut __url, #key, #binding);
                    },
                    TypeShape::Vec => quote! {
                        #helpers::write_query_vec(&mut __url, #key, #binding);
                    },
                    TypeShape::Plain if *use_default => quote! {
                        #helpers::write_query_default(&mut __url, #key, #binding);
                    },
                    TypeShape::Plain => quote! {
                        #helpers::write_query_value(&mut __url, #key, #binding);
                    },
                };
                stmts.push(stmt);
            }
            FieldRole::Hash => {
                let stmt = match field.shape {
                    TypeShape::Option => quote! {
                        #helpers::write_hash_option(&mut __url, #binding);
                    },
                    TypeShape::Plain | TypeShape::Vec => quote! {
                        #helpers::write_hash_value(&mut __url, #binding);
                    },
                };
                stmts.push(stmt);
            }
            FieldRole::PathOrRest | FieldRole::Child => {}
        }
    }

    stmts
}

fn find_param_binding<'a>(spec: &'a VariantSpec, param: &Ident) -> syn::Result<&'a FieldInfo> {
    // Match by field name for struct variants, or fall back to positional matching if tuple.
    if let Some(found) = spec
        .fields
        .iter()
        .find(|f| f.name.as_ref().is_some_and(|n| n == param))
    {
        return Ok(found);
    }

    Err(syn::Error::new_spanned(
        param,
        format!(
            "route parameter `{param}` does not match any field on variant `{}`",
            spec.ident
        ),
    ))
}

fn expand_from_url_attempt(
    spec: &VariantSpec,
    krate: &TokenStream,
    helpers: &TokenStream,
) -> syn::Result<TokenStream> {
    let query_and_hash = parse_query_and_hash_fields(spec, helpers);
    let ctor = construct_variant(spec);

    match &spec.kind {
        VariantKind::Route(segments) => {
            let has_rest = segments
                .last()
                .is_some_and(|s| matches!(s, Segment::Rest(_)));
            let fixed_count = if has_rest {
                segments.len() - 1
            } else {
                segments.len()
            };

            let len_check = if has_rest {
                quote!(if __segs.len() < #fixed_count { return ::core::option::Option::None; })
            } else {
                quote!(if __segs.len() != #fixed_count { return ::core::option::Option::None; })
            };

            let mut seg_checks = Vec::new();
            let mut tuple_param_index = 0_usize;

            for (i, seg) in segments.iter().enumerate() {
                match seg {
                    Segment::Static(lit) => {
                        seg_checks.push(quote! {
                            if __segs[#i] != #lit {
                                return ::core::option::Option::None;
                            }
                        });
                    }
                    Segment::Param(ident) => {
                        let field = if spec.is_tuple {
                            let f = spec
                                .fields
                                .iter()
                                .filter(|f| matches!(f.role, FieldRole::PathOrRest))
                                .nth(tuple_param_index)
                                .ok_or_else(|| {
                                    syn::Error::new_spanned(
                                        ident,
                                        "not enough tuple fields for route parameters",
                                    )
                                })?;
                            tuple_param_index += 1;
                            f
                        } else {
                            find_param_binding(spec, ident)?
                        };
                        let binding = &field.binding;
                        let ty = &field.ty;

                        seg_checks.push(quote! {
                            let #binding: #ty = #helpers::parse_param(&__segs[#i])?;
                        });
                    }
                    Segment::Rest(ident) => {
                        let field = if spec.is_tuple {
                            let f = spec
                                .fields
                                .iter()
                                .filter(|f| matches!(f.role, FieldRole::PathOrRest))
                                .nth(tuple_param_index)
                                .ok_or_else(|| {
                                    syn::Error::new_spanned(
                                        ident,
                                        "not enough tuple fields for catch-all route parameter",
                                    )
                                })?;
                            tuple_param_index += 1;
                            f
                        } else {
                            find_param_binding(spec, ident)?
                        };
                        let binding = &field.binding;
                        let ty = &field.ty;

                        seg_checks.push(quote! {
                            let #binding: #ty = #helpers::parse_rest(&__segs[#i..])?;
                        });
                    }
                }
            }

            Ok(quote! {
                if let ::core::option::Option::Some(__matched) = (|| -> ::core::option::Option<Self> {
                    #len_check
                    #(#seg_checks)*
                    #(#query_and_hash)*
                    ::core::option::Option::Some(#ctor)
                })() {
                    return ::core::option::Option::Some(__matched);
                }
            })
        }
        VariantKind::Nest { prefix } => {
            let prefix_len = prefix.len();
            let mut seg_checks = Vec::new();
            let mut tuple_param_index = 0_usize;

            for (i, seg) in prefix.iter().enumerate() {
                match seg {
                    Segment::Static(lit) => {
                        seg_checks.push(quote! {
                            if __segs[#i] != #lit {
                                return ::core::option::Option::None;
                            }
                        });
                    }
                    Segment::Param(ident) => {
                        let field = if spec.is_tuple {
                            let f = spec
                                .fields
                                .iter()
                                .filter(|f| matches!(f.role, FieldRole::PathOrRest))
                                .nth(tuple_param_index)
                                .ok_or_else(|| {
                                    syn::Error::new_spanned(
                                        ident,
                                        "not enough tuple fields for nested route parameters",
                                    )
                                })?;
                            tuple_param_index += 1;
                            f
                        } else {
                            find_param_binding(spec, ident)?
                        };
                        let binding = &field.binding;
                        let ty = &field.ty;

                        seg_checks.push(quote! {
                            let #binding: #ty = #helpers::parse_param(&__segs[#i])?;
                        });
                    }
                    Segment::Rest(_) => unreachable!(),
                }
            }

            let child_field = spec
                .fields
                .iter()
                .find(|f| f.is_child)
                .expect("Nest variant has a child field");
            let child_binding = &child_field.binding;
            let child_ty = &child_field.ty;

            Ok(quote! {
                if let ::core::option::Option::Some(__matched) = (|| -> ::core::option::Option<Self> {
                    if __segs.len() < #prefix_len {
                        return ::core::option::Option::None;
                    }
                    #(#seg_checks)*
                    #(#query_and_hash)*
                    let __sub = __url.strip_prefix_segments(#prefix_len);
                    let #child_binding: #child_ty = <#child_ty as #krate::Routable>::from_url(&__sub)?;
                    ::core::option::Option::Some(#ctor)
                })() {
                    return ::core::option::Option::Some(__matched);
                }
            })
        }
        VariantKind::Fallback => {
            let rest_binds: Vec<TokenStream> = spec
                .fields
                .iter()
                .filter(|f| matches!(f.role, FieldRole::PathOrRest))
                .map(|f| {
                    let binding = &f.binding;
                    let ty = &f.ty;
                    quote! {
                        let #binding: #ty = #helpers::parse_rest(__segs)?;
                    }
                })
                .collect();

            Ok(quote! {
                if let ::core::option::Option::Some(__matched) = (|| -> ::core::option::Option<Self> {
                    #(#rest_binds)*
                    #(#query_and_hash)*
                    ::core::option::Option::Some(#ctor)
                })() {
                    return ::core::option::Option::Some(__matched);
                }
            })
        }
    }
}

fn expand_to_url_arm(
    spec: &VariantSpec,
    krate: &TokenStream,
    helpers: &TokenStream,
) -> syn::Result<TokenStream> {
    let pat = pattern_for_variant(spec);
    let write_qh = write_query_and_hash_fields(spec, helpers);

    match &spec.kind {
        VariantKind::Route(segments) => {
            let mut pushes = Vec::new();
            let mut tuple_param_index = 0_usize;

            for seg in segments {
                match seg {
                    Segment::Static(lit) => {
                        pushes.push(quote!(__url.push_segment(#lit);));
                    }
                    Segment::Param(ident) => {
                        let field = if spec.is_tuple {
                            let f = spec
                                .fields
                                .iter()
                                .filter(|f| matches!(f.role, FieldRole::PathOrRest))
                                .nth(tuple_param_index)
                                .expect("validated in from_url");
                            tuple_param_index += 1;
                            f
                        } else {
                            find_param_binding(spec, ident)?
                        };
                        let binding = &field.binding;
                        pushes.push(quote!(__url.push_segment(#helpers::format_param(#binding));));
                    }
                    Segment::Rest(ident) => {
                        let field = if spec.is_tuple {
                            let f = spec
                                .fields
                                .iter()
                                .filter(|f| matches!(f.role, FieldRole::PathOrRest))
                                .nth(tuple_param_index)
                                .expect("validated in from_url");
                            tuple_param_index += 1;
                            f
                        } else {
                            find_param_binding(spec, ident)?
                        };
                        let binding = &field.binding;
                        pushes.push(quote! {
                            for __seg in #helpers::format_rest(#binding) {
                                __url.push_segment(__seg);
                            }
                        });
                    }
                }
            }

            Ok(quote! {
                #pat => {
                    let mut __url = #krate::UrlPath::root();
                    #(#pushes)*
                    #(#write_qh)*
                    __url
                }
            })
        }
        VariantKind::Nest { prefix } => {
            let mut pushes = Vec::new();
            let mut tuple_param_index = 0_usize;

            for seg in prefix {
                match seg {
                    Segment::Static(lit) => {
                        pushes.push(quote!(__url.push_segment(#lit);));
                    }
                    Segment::Param(ident) => {
                        let field = if spec.is_tuple {
                            let f = spec
                                .fields
                                .iter()
                                .filter(|f| matches!(f.role, FieldRole::PathOrRest))
                                .nth(tuple_param_index)
                                .expect("validated in from_url");
                            tuple_param_index += 1;
                            f
                        } else {
                            find_param_binding(spec, ident)?
                        };
                        let binding = &field.binding;
                        pushes.push(quote!(__url.push_segment(#helpers::format_param(#binding));));
                    }
                    Segment::Rest(_) => unreachable!(),
                }
            }

            let child_field = spec
                .fields
                .iter()
                .find(|f| f.is_child)
                .expect("Nest variant has a child field");
            let child_binding = &child_field.binding;

            Ok(quote! {
                #pat => {
                    let mut __url = #krate::UrlPath::root();
                    #(#pushes)*
                    let __child_url = #krate::Routable::to_url(#child_binding);
                    for __seg in __child_url.segments() {
                        __url.push_segment(__seg.clone());
                    }
                    for (__k, __v) in __child_url.query_pairs() {
                        __url.push_query_pair(__k.clone(), __v.clone());
                    }
                    if let ::core::option::Option::Some(__h) = __child_url.hash() {
                        __url.set_hash(::core::option::Option::Some(::std::borrow::ToOwned::to_owned(__h)));
                    }
                    #(#write_qh)*
                    __url
                }
            })
        }
        VariantKind::Fallback => {
            let rest_writes: Vec<TokenStream> = spec
                .fields
                .iter()
                .filter(|f| matches!(f.role, FieldRole::PathOrRest))
                .map(|f| {
                    let binding = &f.binding;
                    quote! {
                        for __seg in #helpers::format_rest(#binding) {
                            __url.push_segment(__seg);
                        }
                    }
                })
                .collect();

            Ok(quote! {
                #pat => {
                    let mut __url = #krate::UrlPath::root();
                    #(#rest_writes)*
                    #(#write_qh)*
                    __url
                }
            })
        }
    }
}

fn parse_enum_attrs(
    attrs: &[Attribute],
) -> syn::Result<(TokenStream, Vec<Segment>, Vec<ViewSpec>)> {
    let mut krate = quote!(::eleganceui);
    let mut enum_nest = Vec::new();
    let mut enum_layouts = Vec::new();

    for attr in attrs {
        if attr.path().is_ident("route_crate") {
            let path: Path = attr.parse_args()?;
            krate = quote!(#path);
        } else if attr.path().is_ident("nest") {
            let lit: LitStr = attr.parse_args()?;
            enum_nest.extend(parse_pattern(&lit)?);
        } else if attr.path().is_ident("layout") {
            match attr.parse_args::<LayoutAttr>()? {
                LayoutAttr::Push(spec) => enum_layouts.push(spec),
                LayoutAttr::None | LayoutAttr::ResetTo(_) => {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "`#[layout(none)]` and `#[layout(reset_to: ...)]` belong on route variants, not the enum",
                    ));
                }
            }
        }
    }

    Ok((krate, enum_nest, enum_layouts))
}

fn expand_inner(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`#[derive(Route)]` can only be derived on enums",
        ));
    };

    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "`#[derive(Route)]` does not support generic route enums",
        ));
    }

    let enum_name = &input.ident;
    let (krate, enum_nest, enum_layouts) = parse_enum_attrs(&input.attrs)?;
    let helpers = quote!(#krate::route_helpers);

    let mut variants = Vec::new();
    for variant in &data.variants {
        variants.push(parse_variant(variant, &enum_nest)?);
    }

    // Matching attempts: regular routes & nests first, then any #[fallback] variants last.
    let mut from_url_attempts = Vec::new();
    for spec in variants
        .iter()
        .filter(|v| !matches!(v.kind, VariantKind::Fallback))
    {
        from_url_attempts.push(expand_from_url_attempt(spec, &krate, &helpers)?);
    }
    for spec in variants
        .iter()
        .filter(|v| matches!(v.kind, VariantKind::Fallback))
    {
        from_url_attempts.push(expand_from_url_attempt(spec, &krate, &helpers)?);
    }

    let mut to_url_arms = Vec::new();
    for spec in &variants {
        to_url_arms.push(expand_to_url_arm(spec, &krate, &helpers)?);
    }

    let render_arms = variants.iter().map(|spec| {
        let pat = pattern_for_variant(spec);
        let child_binding = spec.fields.iter().find(|f| f.is_child).map(|f| &f.binding);

        if let Some(view_spec) = &spec.view {
            let body = view_spec.expand_route_view(&krate, &spec.fields, spec.is_tuple);
            quote!(#pat => { #body })
        } else if let Some(child) = child_binding {
            quote!(#pat => #krate::Routable::render(#child))
        } else {
            quote!(#pat => #krate::View::empty())
        }
    });

    let layout_arms = variants.iter().map(|spec| {
        let pat = pattern_for_variant(spec);
        let child_binding = spec.fields.iter().find(|f| f.is_child).map(|f| &f.binding);

        let enum_layer_pushes: Vec<TokenStream> = enum_layouts
            .iter()
            .map(|layout| {
                let id = layout.layout_id();
                let view = layout.expand_layout(&krate);
                quote!(__layers.push(#krate::LayoutLayer::new(#id, #view));)
            })
            .collect();

        let variant_layer_pushes: Vec<TokenStream> = spec
            .layouts
            .iter()
            .map(|layout| {
                let id = layout.layout_id();
                let view = layout.expand_layout(&krate);
                quote!(__layers.push(#krate::LayoutLayer::new(#id, #view));)
            })
            .collect();

        if spec.reset_layouts {
            if let Some(child) = child_binding {
                quote! {
                    #pat => {
                        let mut __layers = ::std::vec::Vec::new();
                        #(#variant_layer_pushes)*
                        let mut __stack = #krate::Routable::layout_stack(#child).with_ancestors(__layers);
                        __stack.reset = true;
                        __stack
                    }
                }
            } else {
                quote! {
                    #pat => {
                        let mut __layers = ::std::vec::Vec::new();
                        #(#variant_layer_pushes)*
                        #krate::LayoutStack::reset(__layers)
                    }
                }
            }
        } else if let Some(child) = child_binding {
            quote! {
                #pat => {
                    let mut __layers = ::std::vec::Vec::new();
                    #(#enum_layer_pushes)*
                    #(#variant_layer_pushes)*
                    #krate::Routable::layout_stack(#child).with_ancestors(__layers)
                }
            }
        } else {
            quote! {
                #pat => {
                    let mut __layers = ::std::vec::Vec::new();
                    #(#enum_layer_pushes)*
                    #(#variant_layer_pushes)*
                    #krate::LayoutStack::new(__layers)
                }
            }
        }
    });

    let title_arms = variants.iter().map(|spec| {
        let pat = pattern_for_variant(spec);
        let child_binding = spec.fields.iter().find(|f| f.is_child).map(|f| &f.binding);
        let own_title = match &spec.title {
            Some(expr) => quote!(::core::option::Option::Some(::core::convert::Into::<::std::string::String>::into(#expr))),
            None => quote!(::core::option::Option::None),
        };

        if let Some(child) = child_binding {
            quote!(#pat => #krate::Routable::title(#child).or_else(|| #own_title))
        } else {
            quote!(#pat => #own_title)
        }
    });

    let redirect_arms = variants.iter().map(|spec| {
        let pat = pattern_for_variant(spec);
        let child_binding = spec.fields.iter().find(|f| f.is_child).map(|f| &f.binding);

        if let Some(expr) = &spec.redirect {
            quote! {
                #pat => {
                    #[allow(unused_imports)]
                    use #helpers::{
                        RedirectFromRoutable as _, RedirectFromStr as _, RedirectFromUrlPath as _,
                    };
                    let __target = #expr;
                    ::core::option::Option::Some((&&&#helpers::RedirectValue(&__target)).to_redirect_url())
                }
            }
        } else if let Some(child) = child_binding {
            quote!(#pat => #krate::Routable::redirect(#child))
        } else {
            quote!(#pat => ::core::option::Option::None)
        }
    });

    let route_key_arms = variants.iter().map(|spec| {
        let pat = pattern_for_variant(spec);
        let child_binding = spec.fields.iter().find(|f| f.is_child).map(|f| &f.binding);
        let variant_name = &spec.ident;

        if let Some(child) = child_binding {
            quote!(#pat => #krate::Routable::route_key(#child))
        } else {
            quote!(#pat => ::core::concat!(::core::module_path!(), "::", ::core::stringify!(#enum_name), "::", ::core::stringify!(#variant_name)))
        }
    });

    Ok(quote! {
        #[allow(unused_variables, clippy::all)]
        impl #krate::Routable for #enum_name {
            fn from_url(__url: &#krate::UrlPath) -> ::core::option::Option<Self> {
                let __segs = __url.segments();
                #(#from_url_attempts)*
                ::core::option::Option::None
            }

            fn to_url(&self) -> #krate::UrlPath {
                match self {
                    #(#to_url_arms,)*
                }
            }

            fn render(&self) -> #krate::View {
                match self {
                    #(#render_arms,)*
                }
            }

            fn layout_stack(&self) -> #krate::LayoutStack {
                match self {
                    #(#layout_arms,)*
                }
            }

            fn title(&self) -> ::core::option::Option<::std::string::String> {
                match self {
                    #(#title_arms,)*
                }
            }

            fn redirect(&self) -> ::core::option::Option<#krate::UrlPath> {
                match self {
                    #(#redirect_arms,)*
                }
            }

            fn route_key(&self) -> &'static str {
                match self {
                    #(#route_key_arms,)*
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::expand_inner;
    use quote::quote;

    #[test]
    fn derives_route_for_stacked_layouts_nested_child_query_hash_title_and_redirect() {
        let tokens = expand_inner(quote! {
            #[layout(RootLayout)]
            enum AppRoute {
                #[route("/", view: HomeView)]
                #[title("Home")]
                Home,

                #[route("/channels/:guild/:channel", view: ChannelView)]
                Channel {
                    guild: String,
                    channel: u64,
                    #[query(default)]
                    q: String,
                    #[query]
                    tag: Vec<String>,
                    #[hash]
                    section: Option<String>,
                },

                #[nest("/settings")]
                #[layout(SettingsLayout)]
                Settings(#[child] SettingsRoute),

                #[route("/old")]
                #[redirect(AppRoute::Home)]
                Old,

                #[route("/print", view: PrintView)]
                #[layout(none)]
                Print,

                #[route("/focus", view: FocusView)]
                #[layout(reset_to: MinimalLayout)]
                Focus,

                #[route("/files/..rest", view: FilesView)]
                Files { rest: Vec<String> },

                #[fallback]
                NotFound { path: String },
            }
        })
        .expect("valid Route enum expands cleanly");

        let rendered = tokens.to_string();
        assert!(rendered.contains("impl :: eleganceui :: Routable for AppRoute"));
        assert!(rendered.contains("parse_query_default"));
        assert!(rendered.contains("parse_query_vec"));
        assert!(rendered.contains("parse_hash_option"));
        assert!(rendered.contains("parse_rest"));
        assert!(rendered.contains("strip_prefix_segments"));
        assert!(rendered.contains("LayoutStack :: reset"));
        assert!(rendered.contains("with_ancestors"));
        assert!(rendered.contains("RedirectValue"));
    }

    #[test]
    fn rejects_invalid_route_definitions_with_clear_errors() {
        let non_enum = expand_inner(quote! {
            struct NotAnEnum;
        })
        .unwrap_err();
        assert!(non_enum.to_string().contains("enums"));

        let bad_rest = expand_inner(quote! {
            enum BadRest {
                #[route("/files/..rest/more")]
                Files { rest: Vec<String> },
            }
        })
        .unwrap_err();
        assert!(bad_rest.to_string().contains("last segment"));

        let missing_field = expand_inner(quote! {
            enum MissingParam {
                #[route("/users/:id")]
                User { other: u64 },
            }
        })
        .unwrap_err();
        assert!(
            missing_field
                .to_string()
                .contains("does not match any field")
        );

        let missing_attr = expand_inner(quote! {
            enum MissingAttr {
                Home,
            }
        })
        .unwrap_err();
        assert!(missing_attr.to_string().contains("#[route"));

        let layout_none_on_enum = expand_inner(quote! {
            #[layout(none)]
            enum BadLayout {
                #[route("/")]
                Home,
            }
        })
        .unwrap_err();
        assert!(layout_none_on_enum.to_string().contains("variants"));
    }
}
