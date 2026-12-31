//! Deprecated: use [`nautilus-extension3`](https://crates.io/crates/nautilus-extension3) for
//! Nautilus 3, or [`nautilus-extension4`](https://crates.io/crates/nautilus-extension4) for
//! Nautilus 43 and later.

pub use nautilus_extension3::*;

// Import nothing, only so that Cargo doesn't report the dependency as unused.
use nautilus_extension_sys as _;

#[doc(hidden)]
pub use nautilus_extension3::nautilus_module as __nautilus_module;

#[deprecated(
    note = "nautilus-extension was renamed to nautilus-extension3. For Nautilus 43 and later, use nautilus-extension4."
)]
#[macro_export]
macro_rules! nautilus_module {
    ($register_fn:ident) => {
        $crate::__nautilus_module!($register_fn);
    };
}
