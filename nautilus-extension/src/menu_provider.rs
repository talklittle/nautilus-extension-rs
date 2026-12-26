use crate::glib_ffi::{g_list_append, gpointer, GList};
use crate::gobject_ffi::{
    g_object_unref, g_object_weak_ref, g_signal_connect_data, g_weak_ref_clear, g_weak_ref_get,
    g_weak_ref_init, GClosure, GObject, GWeakRef,
};
use crate::gtk_ffi::GtkWidget;
use crate::info_provider::FileInfo;
use crate::nautilus_ffi::{
    nautilus_menu_append_item, nautilus_menu_item_new, nautilus_menu_item_set_submenu,
    nautilus_menu_new,
};
use crate::nautilus_ffi::{
    NautilusFileInfo, NautilusMenu, NautilusMenuItem, NautilusMenuProviderIface,
};
use crate::translate::{catch_panic, file_info_vec_from_g_list, lock, to_cstring};
use libc::c_void;
use std::borrow::Cow;
use std::ffi::CString;
use std::mem;
use std::panic::{RefUnwindSafe, UnwindSafe};
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub trait MenuProvider: Send + Sync {
    #[allow(unused_variables)]
    fn get_file_items(&self, window: *mut GtkWidget, files: &[FileInfo]) -> Vec<MenuItem> {
        Vec::new()
    }

    #[allow(unused_variables)]
    fn get_background_items(
        &self,
        window: *mut GtkWidget,
        current_folder: &FileInfo,
    ) -> Vec<MenuItem> {
        Vec::new()
    }
}

#[derive(Clone)]
pub struct Menu {
    menu_items: Vec<MenuItem>,
}

impl Menu {
    pub fn new(menu_items: &[MenuItem]) -> Menu {
        Menu {
            menu_items: menu_items.to_owned(),
        }
    }

    fn to_g_list(&self, files: &Rc<MenuFiles>) -> *mut GList {
        let mut raw_file_items: *mut GList = ptr::null_mut();

        for menu_item in &self.menu_items {
            let raw_name = to_cstring(&menu_item.name as &str).into_raw();
            let raw_label = to_cstring(&menu_item.label as &str).into_raw();
            let raw_tip = to_cstring(&menu_item.tip as &str).into_raw();
            let raw_icon = match menu_item.icon {
                Some(ref ic) => to_cstring(ic as &str).into_raw(),
                None => ptr::null_mut(),
            };

            unsafe {
                let raw_menuitem = nautilus_menu_item_new(raw_name, raw_label, raw_tip, raw_icon);
                raw_file_items = g_list_append(raw_file_items, raw_menuitem as *mut c_void);

                if let Some(ref submenu) = menu_item.submenu {
                    process_submenu(raw_menuitem, submenu, files);
                }

                if let Some(ref activate_fn) = menu_item.activate_fn {
                    connect_activate_signal(raw_menuitem, activate_fn, files);
                }

                // deallocate CStrings
                let _ = CString::from_raw(raw_name);
                let _ = CString::from_raw(raw_label);
                let _ = CString::from_raw(raw_tip);
                if !raw_icon.is_null() {
                    let _ = CString::from_raw(raw_icon);
                }
            }
        }

        raw_file_items
    }

    /// Returns the menu and its items. The menu holds the only references on the items.
    fn to_raw(&self, files: &Rc<MenuFiles>) -> (*mut NautilusMenu, Vec<*mut NautilusMenuItem>) {
        let raw_menu = unsafe { nautilus_menu_new() };
        let mut raw_menuitems = Vec::new();

        let menu_items = &self.menu_items;

        for menu_item in menu_items {
            let raw_name = to_cstring(&menu_item.name as &str).into_raw();
            let raw_label = to_cstring(&menu_item.label as &str).into_raw();
            let raw_tip = to_cstring(&menu_item.tip as &str).into_raw();
            let raw_icon = match menu_item.icon {
                Some(ref icon) => to_cstring(icon as &str).into_raw(),
                None => ptr::null_mut(),
            };

            unsafe {
                let raw_menuitem = nautilus_menu_item_new(raw_name, raw_label, raw_tip, raw_icon);
                nautilus_menu_append_item(raw_menu, raw_menuitem);
                raw_menuitems.push(raw_menuitem);

                if let Some(ref submenu) = menu_item.submenu {
                    process_submenu(raw_menuitem, submenu, files);
                }

                if let Some(ref activate_fn) = menu_item.activate_fn {
                    connect_activate_signal(raw_menuitem, activate_fn, files);
                }

                // deallocate CStrings
                let _ = CString::from_raw(raw_name);
                let _ = CString::from_raw(raw_label);
                let _ = CString::from_raw(raw_tip);
                if !raw_icon.is_null() {
                    let _ = CString::from_raw(raw_icon);
                }

                // Release the creation reference: the menu took its own in append_item.
                g_object_unref(raw_menuitem as *mut GObject);
            }
        }

        (raw_menu, raw_menuitems)
    }
}

#[derive(Clone)]
pub struct MenuItem {
    name: Cow<'static, str>,
    label: Cow<'static, str>,
    tip: Cow<'static, str>,
    icon: Option<Cow<'static, str>>,
    submenu: Option<Menu>,
    activate_fn: Option<ActivateFn>,
}

// Implement these by hand, because the closure in `ActivateFn` turns off the automatic
// impls. A panic in that closure is caught when the item is activated.
impl UnwindSafe for MenuItem {}
impl RefUnwindSafe for MenuItem {}

#[derive(Clone)]
enum ActivateFn {
    Raw(unsafe extern "C" fn(*mut GObject, gpointer)),
    Closure(Arc<dyn Fn(Vec<FileInfo>) + Send + Sync>),
}

impl MenuItem {
    pub fn new<S: Into<Cow<'static, str>>>(name: S, label: S, tip: S, icon: Option<S>) -> MenuItem {
        let icon = icon.map(|s| s.into());
        MenuItem {
            name: name.into(),
            label: label.into(),
            tip: tip.into(),
            icon,
            submenu: None,
            activate_fn: None,
        }
    }

    pub fn set_submenu(&mut self, submenu: &Menu) -> &mut MenuItem {
        self.submenu = Some(submenu.clone());
        self
    }

    /// Calls `f` each time the user activates the item. `f` receives the selected files,
    /// or only the current folder if the item came from `get_background_items()`.
    ///
    /// Replaces any callback set earlier on this item.
    pub fn on_activate<F>(&mut self, f: F) -> &mut MenuItem
    where
        F: Fn(Vec<FileInfo>) + Send + Sync + 'static,
    {
        self.activate_fn = Some(ActivateFn::Closure(Arc::new(f)));
        self
    }

    /// `activate_cb` must free its `user_data` with `Box::from_raw`. The `user_data` is a
    /// `Box<Vec<FileInfo>>` for file items, and a `Box<FileInfo>` for background items.
    #[deprecated(since = "0.8.1", note = "use `MenuItem::on_activate` instead")]
    pub fn set_activate_cb(
        &mut self,
        activate_cb: unsafe extern "C" fn(*mut GObject, gpointer),
    ) -> &mut MenuItem {
        self.activate_fn = Some(ActivateFn::Raw(activate_cb));
        self
    }
}

macro_rules! menu_provider_iface {
    ($iface_init_fn:ident, $get_file_items_fn:ident, $get_background_items_fn:ident, $rust_provider:ident, $set_rust_provider:ident) => {
        /// # Safety
        ///
        /// This generated function is used as a Nautilus callback. Do not call directly.
        /// Use `NautilusModule.add_menu_provider()` instead.
        #[no_mangle]
        pub unsafe extern "C" fn $iface_init_fn(iface: gpointer, _: gpointer) {
            let iface_struct = iface as *mut NautilusMenuProviderIface;
            (*iface_struct).get_file_items = Some($get_file_items_fn);
            (*iface_struct).get_background_items = Some($get_background_items_fn);
        }

        #[no_mangle]
        pub extern "C" fn $get_file_items_fn(
            _provider: *mut c_void,
            window: *mut GtkWidget,
            files: *mut GList,
        ) -> *mut GList {
            if files.is_null() {
                return ptr::null_mut() as *mut GList;
            }

            let files_vec = file_info_vec_from_g_list(files);

            let file_items: Vec<MenuItem> = catch_panic(|| match *lock(&$rust_provider) {
                Some(ref p) => p.get_file_items(window, &files_vec),
                None => Vec::new(),
            })
            .unwrap_or_default();

            // dummy top-level Menu for easy recursion
            let top_menu = Menu {
                menu_items: file_items,
            };

            top_menu.to_g_list(&Rc::new(MenuFiles::Selection(files_vec)))
        }

        #[no_mangle]
        pub extern "C" fn $get_background_items_fn(
            _provider: *mut c_void,
            window: *mut GtkWidget,
            current_folder: *mut NautilusFileInfo,
        ) -> *mut GList {
            if current_folder.is_null() {
                return ptr::null_mut() as *mut GList;
            }

            let file_info = FileInfo::new(current_folder);

            let file_items: Vec<MenuItem> = catch_panic(|| match *lock(&$rust_provider) {
                Some(ref p) => p.get_background_items(window, &file_info),
                None => Vec::new(),
            })
            .unwrap_or_default();

            // dummy top-level Menu for easy recursion
            let top_menu = Menu {
                menu_items: file_items,
            };

            top_menu.to_g_list(&Rc::new(MenuFiles::Folder(file_info)))
        }

        pub fn $set_rust_provider(menu_provider: Box<dyn MenuProvider>) {
            *lock(&$rust_provider) = Some(menu_provider);
        }

        lazy_static! {
            static ref $rust_provider: Mutex<Option<Box<dyn MenuProvider>>> = Mutex::new(None);
        }
    };
}

/// The files a menu acts on.
///
/// Holds a reference on each file, so an activation gets every file even if Nautilus
/// releases some of them while the menu is open.
enum MenuFiles {
    Selection(Vec<FileInfo>),
    Folder(FileInfo),
}

impl MenuFiles {
    fn to_vec(&self) -> Vec<FileInfo> {
        match self {
            MenuFiles::Selection(files) => files.clone(),
            MenuFiles::Folder(folder) => vec![folder.clone()],
        }
    }

    /// Allocates the `user_data` that one call of a raw activate callback frees.
    fn to_user_data(&self) -> gpointer {
        match self {
            MenuFiles::Selection(files) => Box::into_raw(Box::new(files.clone())) as gpointer,
            MenuFiles::Folder(folder) => Box::into_raw(Box::new(folder.clone())) as gpointer,
        }
    }
}

lazy_static! {
    static ref MENU_LEAKS_ITEMS: bool = menu_leaks_items();
}

/// Checks whether a NautilusMenu is finalized without releasing its items, as in upstream
/// Nautilus 3. Check at run time, because releasing the items of a fixed NautilusMenu
/// would free them twice.
fn menu_leaks_items() -> bool {
    let text = to_cstring("leak-check");
    unsafe {
        let raw_menu = nautilus_menu_new();
        let raw_menuitem =
            nautilus_menu_item_new(text.as_ptr(), text.as_ptr(), text.as_ptr(), ptr::null());
        nautilus_menu_append_item(raw_menu, raw_menuitem);

        let mut weak_ref: GWeakRef = mem::zeroed();
        g_weak_ref_init(&mut weak_ref, raw_menuitem as *mut GObject);
        g_object_unref(raw_menuitem as *mut GObject);
        g_object_unref(raw_menu as *mut GObject);

        let leaked = g_weak_ref_get(&mut weak_ref);
        g_weak_ref_clear(&mut weak_ref);
        if leaked.is_null() {
            return false;
        }
        // Release the reference from g_weak_ref_get, then the leaked one.
        g_object_unref(leaked);
        g_object_unref(leaked);
        true
    }
}

/// Releases the submenu's references on its items when `raw_menuitem` is finalized, if the
/// submenu would leak them. A submenu item that can still be activated stays alive, because
/// Nautilus holds a separate reference on the item for its action.
fn process_submenu(raw_menuitem: *mut NautilusMenuItem, submenu: &Menu, files: &Rc<MenuFiles>) {
    unsafe extern "C" fn release_items(raw_submenu_items: gpointer, _menuitem: *mut GObject) {
        for item in *Box::from_raw(raw_submenu_items as *mut Vec<*mut NautilusMenuItem>) {
            g_object_unref(item as *mut GObject);
        }
    }

    let (raw_submenu, raw_submenu_items) = submenu.to_raw(files);
    unsafe {
        nautilus_menu_item_set_submenu(raw_menuitem, raw_submenu);
        // Release the creation reference: the item took its own in set_submenu.
        g_object_unref(raw_submenu as *mut GObject);

        if *MENU_LEAKS_ITEMS {
            g_object_weak_ref(
                raw_menuitem as *mut GObject,
                Some(release_items),
                Box::into_raw(Box::new(raw_submenu_items)) as gpointer,
            );
        }
    }
}

struct ActivateHandler {
    activate_fn: ActivateFn,
    files: Rc<MenuFiles>,
}

/// Calls a raw `activate_fn` with newly allocated `user_data` on each activation, because
/// the callback frees its `user_data` and the item can be activated any number of times.
fn connect_activate_signal(
    raw_menuitem: *mut NautilusMenuItem,
    activate_fn: &ActivateFn,
    files: &Rc<MenuFiles>,
) {
    unsafe extern "C" fn on_activate(raw_menuitem: *mut GObject, handler: gpointer) {
        let handler = &*(handler as *const ActivateHandler);
        match handler.activate_fn {
            ActivateFn::Raw(activate_cb) => {
                activate_cb(raw_menuitem, handler.files.to_user_data());
            }
            ActivateFn::Closure(ref f) => {
                catch_panic(|| f(handler.files.to_vec()));
            }
        }
    }

    unsafe extern "C" fn drop_handler(handler: gpointer, _closure: *mut GClosure) {
        drop(Box::from_raw(handler as *mut ActivateHandler));
    }

    let activate_name = CString::new("activate").unwrap().into_raw();
    let handler = Box::into_raw(Box::new(ActivateHandler {
        activate_fn: activate_fn.clone(),
        files: files.clone(),
    }));

    unsafe {
        g_signal_connect_data(
            raw_menuitem as *mut GObject,
            activate_name,
            Some(mem::transmute::<*mut c_void, unsafe extern "C" fn()>(
                on_activate as *mut c_void,
            )),
            handler as *mut c_void,
            Some(drop_handler),
            0,
        );

        // deallocate CStrings
        let _ = CString::from_raw(activate_name);
    }
}

#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_0, menu_provider_get_file_items_0, menu_provider_get_background_items_0, MENU_PROVIDER_0, set_menu_provider_0);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_1, menu_provider_get_file_items_1, menu_provider_get_background_items_1, MENU_PROVIDER_1, set_menu_provider_1);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_2, menu_provider_get_file_items_2, menu_provider_get_background_items_2, MENU_PROVIDER_2, set_menu_provider_2);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_3, menu_provider_get_file_items_3, menu_provider_get_background_items_3, MENU_PROVIDER_3, set_menu_provider_3);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_4, menu_provider_get_file_items_4, menu_provider_get_background_items_4, MENU_PROVIDER_4, set_menu_provider_4);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_5, menu_provider_get_file_items_5, menu_provider_get_background_items_5, MENU_PROVIDER_5, set_menu_provider_5);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_6, menu_provider_get_file_items_6, menu_provider_get_background_items_6, MENU_PROVIDER_6, set_menu_provider_6);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_7, menu_provider_get_file_items_7, menu_provider_get_background_items_7, MENU_PROVIDER_7, set_menu_provider_7);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_8, menu_provider_get_file_items_8, menu_provider_get_background_items_8, MENU_PROVIDER_8, set_menu_provider_8);
#[rustfmt::skip] menu_provider_iface!(menu_provider_iface_init_9, menu_provider_get_file_items_9, menu_provider_get_background_items_9, MENU_PROVIDER_9, set_menu_provider_9);

pub fn menu_provider_iface_externs() -> Vec<unsafe extern "C" fn(gpointer, gpointer)> {
    vec![
        menu_provider_iface_init_0,
        menu_provider_iface_init_1,
        menu_provider_iface_init_2,
        menu_provider_iface_init_3,
        menu_provider_iface_init_4,
        menu_provider_iface_init_5,
        menu_provider_iface_init_6,
        menu_provider_iface_init_7,
        menu_provider_iface_init_8,
        menu_provider_iface_init_9,
    ]
}

pub fn rust_menu_provider_setters() -> Vec<fn(Box<dyn MenuProvider>)> {
    vec![
        set_menu_provider_0,
        set_menu_provider_1,
        set_menu_provider_2,
        set_menu_provider_3,
        set_menu_provider_4,
        set_menu_provider_5,
        set_menu_provider_6,
        set_menu_provider_7,
        set_menu_provider_8,
        set_menu_provider_9,
    ]
}

static NEXT_MENU_PROVIDER_IFACE_INDEX: AtomicUsize = AtomicUsize::new(0);

pub fn take_next_menu_provider_iface_index() -> usize {
    NEXT_MENU_PROVIDER_IFACE_INDEX.fetch_add(1, Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glib_ffi::{g_list_free, g_list_nth_data};
    use crate::gobject_ffi::{g_object_new, g_signal_emit_by_name, G_TYPE_OBJECT};

    fn new_file() -> FileInfo {
        // Use a plain GObject as the file, because these tests call no file methods.
        let object = unsafe { g_object_new(G_TYPE_OBJECT, ptr::null()) };
        FileInfo::new(object as *mut NautilusFileInfo)
    }

    fn new_item() -> MenuItem {
        MenuItem::new("name", "label", "tip", None)
    }

    // The caller must unref the returned item.
    fn to_raw_item(item: MenuItem, files: Vec<FileInfo>) -> *mut GObject {
        let list = Menu::new(&[item]).to_g_list(&Rc::new(MenuFiles::Selection(files)));
        unsafe {
            let raw_item = g_list_nth_data(list, 0) as *mut GObject;
            g_list_free(list);
            raw_item
        }
    }

    fn activate(raw_item: *mut GObject) {
        let signal = to_cstring("activate");
        unsafe { g_signal_emit_by_name(raw_item, signal.as_ptr()) }
    }

    #[test]
    fn closure_receives_all_files_on_each_activation() {
        let file_counts = Arc::new(Mutex::new(Vec::new()));
        let recorded = file_counts.clone();
        let mut item = new_item();
        item.on_activate(move |files| lock(&recorded).push(files.len()));
        let raw_item = to_raw_item(item, vec![new_file(), new_file()]);

        activate(raw_item);
        activate(raw_item);

        assert_eq!(*lock(&file_counts), [2, 2]);
        unsafe { g_object_unref(raw_item) };
    }

    #[test]
    fn panic_in_closure_does_not_stop_later_activations() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let mut item = new_item();
        item.on_activate(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            panic!("expected panic");
        });
        let raw_item = to_raw_item(item, vec![new_file()]);

        activate(raw_item);
        activate(raw_item);

        assert_eq!(calls.load(Ordering::SeqCst), 2);
        unsafe { g_object_unref(raw_item) };
    }

    #[test]
    fn releasing_an_item_drops_its_submenu_closures() {
        let token = Arc::new(());
        let captured = token.clone();
        let mut child = new_item();
        child.on_activate(move |_| {
            let _token = &captured;
        });
        let mut parent = new_item();
        parent.set_submenu(&Menu::new(&[child]));

        let raw_item = to_raw_item(parent, Vec::new());
        assert_eq!(Arc::strong_count(&token), 2);

        unsafe { g_object_unref(raw_item) };
        assert_eq!(Arc::strong_count(&token), 1);
    }
}
