use crate::glib_ffi::{gpointer, GList};
use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub struct Column {
    pub name: Cow<'static, str>,
    pub attribute: Cow<'static, str>,
    pub label: Cow<'static, str>,
    pub description: Cow<'static, str>,
}

impl Column {
    pub fn new<S: Into<Cow<'static, str>>>(
        name: S,
        attribute: S,
        label: S,
        description: S,
    ) -> Column {
        Column {
            name: name.into(),
            attribute: attribute.into(),
            label: label.into(),
            description: description.into(),
        }
    }
}

pub trait ColumnProvider: Send + Sync {
    fn get_columns(&self) -> Vec<Column>;
}

macro_rules! column_provider_iface {
    ($iface_init_fn:ident, $get_columns_fn:ident, $rust_provider:ident, $set_rust_provider:ident) => {
        /// # Safety
        ///
        /// This generated function is used as a Nautilus callback. Do not call directly.
        /// Use `NautilusModule.add_column_provider()` instead.
        #[no_mangle]
        pub unsafe extern "C" fn $iface_init_fn(iface: gpointer, _: gpointer) {
            use crate::nautilus_ffi::NautilusColumnProviderIface;

            let iface_struct = iface as *mut NautilusColumnProviderIface;
            (*iface_struct).get_columns = Some($get_columns_fn);
        }

        /// # Safety
        ///
        /// This generated function is used as a Nautilus callback. Do not call directly.
        #[no_mangle]
        pub unsafe extern "C" fn $get_columns_fn(_provider: gpointer) -> *mut GList {
            use crate::glib_ffi::g_list_append;
            use crate::nautilus_ffi::nautilus_column_new;
            use crate::translate::{catch_panic, lock, to_cstring};
            use libc::c_void;
            use std::ffi::CString;
            use std::ptr;

            let mut columns_g_list = ptr::null_mut();

            let columns = catch_panic(|| match *lock(&$rust_provider) {
                Some(ref p) => p.get_columns(),
                None => Vec::new(),
            })
            .unwrap_or_default();

            for column in columns {
                let name = to_cstring(&column.name as &str).into_raw();
                let attribute = to_cstring(&column.attribute as &str).into_raw();
                let label = to_cstring(&column.label as &str).into_raw();
                let description = to_cstring(&column.description as &str).into_raw();

                unsafe {
                    let column_c = nautilus_column_new(name, attribute, label, description);
                    columns_g_list = g_list_append(columns_g_list, column_c as *mut c_void);

                    // deallocate CStrings
                    let _ = CString::from_raw(name);
                    let _ = CString::from_raw(attribute);
                    let _ = CString::from_raw(label);
                    let _ = CString::from_raw(description);
                }
            }

            columns_g_list
        }

        pub fn $set_rust_provider(column_provider: Box<dyn ColumnProvider>) {
            *crate::translate::lock(&$rust_provider) = Some(column_provider);
        }

        lazy_static! {
            static ref $rust_provider: Mutex<Option<Box<dyn ColumnProvider>>> = Mutex::new(None);
        }
    };
}

// Let library consumer add up to 10 ColumnProviders, should be more than enough. Each has its own Vec of columns.
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_0, column_provider_get_columns_0, COLUMN_PROVIDER_0, set_column_provider_0);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_1, column_provider_get_columns_1, COLUMN_PROVIDER_1, set_column_provider_1);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_2, column_provider_get_columns_2, COLUMN_PROVIDER_2, set_column_provider_2);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_3, column_provider_get_columns_3, COLUMN_PROVIDER_3, set_column_provider_3);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_4, column_provider_get_columns_4, COLUMN_PROVIDER_4, set_column_provider_4);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_5, column_provider_get_columns_5, COLUMN_PROVIDER_5, set_column_provider_5);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_6, column_provider_get_columns_6, COLUMN_PROVIDER_6, set_column_provider_6);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_7, column_provider_get_columns_7, COLUMN_PROVIDER_7, set_column_provider_7);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_8, column_provider_get_columns_8, COLUMN_PROVIDER_8, set_column_provider_8);
#[rustfmt::skip] column_provider_iface!(column_provider_iface_init_9, column_provider_get_columns_9, COLUMN_PROVIDER_9, set_column_provider_9);

pub fn column_provider_iface_externs() -> Vec<unsafe extern "C" fn(gpointer, gpointer)> {
    vec![
        column_provider_iface_init_0,
        column_provider_iface_init_1,
        column_provider_iface_init_2,
        column_provider_iface_init_3,
        column_provider_iface_init_4,
        column_provider_iface_init_5,
        column_provider_iface_init_6,
        column_provider_iface_init_7,
        column_provider_iface_init_8,
        column_provider_iface_init_9,
    ]
}

pub fn rust_column_provider_setters() -> Vec<fn(Box<dyn ColumnProvider>)> {
    vec![
        set_column_provider_0,
        set_column_provider_1,
        set_column_provider_2,
        set_column_provider_3,
        set_column_provider_4,
        set_column_provider_5,
        set_column_provider_6,
        set_column_provider_7,
        set_column_provider_8,
        set_column_provider_9,
    ]
}

static NEXT_COLUMN_PROVIDER_IFACE_INDEX: AtomicUsize = AtomicUsize::new(0);

pub fn take_next_column_provider_iface_index() -> usize {
    NEXT_COLUMN_PROVIDER_IFACE_INDEX.fetch_add(1, Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glib_ffi::{g_list_free, g_list_length, g_list_nth_data};
    use crate::gobject_ffi::{g_object_unref, GObject};
    use std::ptr;

    struct TwoColumns;

    impl ColumnProvider for TwoColumns {
        fn get_columns(&self) -> Vec<Column> {
            vec![
                Column::new("first", "first", "First", "First column"),
                Column::new("second", "second", "Second", "Second column"),
            ]
        }
    }

    struct Panics;

    impl ColumnProvider for Panics {
        fn get_columns(&self) -> Vec<Column> {
            panic!("expected panic");
        }
    }

    // Give each test its own provider slot, because parallel tests share the slot statics.

    #[test]
    fn get_columns_lists_each_column_from_the_provider() {
        set_column_provider_0(Box::new(TwoColumns));

        unsafe {
            let list = column_provider_get_columns_0(ptr::null_mut());

            assert_eq!(g_list_length(list), 2);
            for i in 0..g_list_length(list) {
                g_object_unref(g_list_nth_data(list, i) as *mut GObject);
            }
            g_list_free(list);
        }
    }

    #[test]
    fn get_columns_returns_null_if_the_provider_panics() {
        set_column_provider_1(Box::new(Panics));

        let list = unsafe { column_provider_get_columns_1(ptr::null_mut()) };

        assert!(list.is_null());
    }
}
