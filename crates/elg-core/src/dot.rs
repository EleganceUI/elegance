//! The witnesses that `elg!` asks for the type a leading-dot name is looked up in. They are here, at
//! the bottom, so that every crate that has modifiers can say what its parameters take (see
//! `eleganceui_macros::dot_helpers`); what makes the names is in the `eleganceui` crate.

/// A zero-sized argument-type witness used to resolve leading-dot namespaces.
///
/// Creating a witness does not require `T: DotValues`: types without a namespace
/// retain global marker lookup instead of acquiring a new bound.
pub struct DotTarget<T: ?Sized>(std::marker::PhantomData<fn() -> *const T>);

impl<T: ?Sized> DotTarget<T> {
    pub const fn new() -> Self {
        Self(std::marker::PhantomData)
    }

    #[doc(hidden)]
    pub fn constrain(&self, _: &T) {}
}

impl<T: ?Sized> Default for DotTarget<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Sentinel for builder arguments without a generated type witness.
#[doc(hidden)]
pub enum NoDotValues {}
