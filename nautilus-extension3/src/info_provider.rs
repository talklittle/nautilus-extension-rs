use crate::glib_ffi::gpointer;
use crate::glib_ffi::{
    g_free, g_idle_add_full, g_main_context_default, g_main_context_is_owner, gboolean, GFALSE,
    G_PRIORITY_DEFAULT, G_SOURCE_REMOVE,
};
use crate::gobject_ffi::{
    g_closure_ref, g_closure_unref, g_object_ref, g_object_unref, GClosure, GObject,
};
use crate::nautilus_ffi::{
    nautilus_file_info_add_string_attribute, nautilus_file_info_get_uri,
    nautilus_file_info_get_uri_scheme,
};
use crate::nautilus_ffi::{
    nautilus_file_info_invalidate_extension_info, nautilus_info_provider_update_complete_invoke,
};
use crate::nautilus_ffi::{
    NautilusFileInfo, NautilusInfoProvider, NautilusOperationHandle, NautilusOperationResult,
};
use crate::translate::{catch_panic, lock, to_cstring};
use libc::c_char;
use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub trait InfoProvider: Send + Sync {
    fn should_update_file_info(&self, file_info: &FileInfo) -> bool;
    fn update_file_info(&self, file_info: &mut FileInfo);

    /// Tells whether `update_file_info` may run on several threads at once.
    ///
    /// By default, this provider gets one `update_file_info` call at a time. Return `true`
    /// to keep a slow folder from delaying the other open folders. Calls can then overlap
    /// even for the same file, because a cancelled update keeps running.
    ///
    /// Return the same value every time, because a call that waits for its turn does not
    /// wait for calls that were allowed to run in parallel.
    fn allow_parallel_updates(&self) -> bool {
        false
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub struct FileInfo {
    pub attributes: HashMap<String, String>,
    reference: FileReference,
}

unsafe impl Send for FileInfo {}

/// A strong reference on a Nautilus file.
///
/// Implement `Drop` on this type and not on `FileInfo`, because Rust doesn't allow moving
/// a field out of a type that implements `Drop`.
struct FileReference(*mut NautilusFileInfo);

impl FileReference {
    fn new(raw_file_info: *mut NautilusFileInfo) -> FileReference {
        unsafe {
            g_object_ref(raw_file_info as *mut GObject);
        }
        FileReference(raw_file_info)
    }
}

impl Clone for FileReference {
    fn clone(&self) -> FileReference {
        FileReference::new(self.0)
    }
}

impl Drop for FileReference {
    /// Releases the reference on the main thread, because releasing the last reference
    /// finalizes the Nautilus file, and Nautilus finalizes files without locking.
    fn drop(&mut self) {
        unsafe extern "C" fn unref(raw_file_info: gpointer) -> gboolean {
            g_object_unref(raw_file_info as *mut GObject);
            G_SOURCE_REMOVE
        }

        unsafe {
            if g_main_context_is_owner(g_main_context_default()) != GFALSE {
                g_object_unref(self.0 as *mut GObject);
            } else {
                g_idle_add_full(G_PRIORITY_DEFAULT, Some(unref), self.0 as gpointer, None);
            }
        }
    }
}

impl FileInfo {
    /// Takes its own reference on `raw_file_info`, so the `FileInfo` stays valid
    /// after Nautilus releases the pointer it passed in.
    ///
    /// # Safety
    ///
    /// `raw_file_info` must point to a Nautilus file that has not been freed.
    pub unsafe fn new(raw_file_info: *mut NautilusFileInfo) -> FileInfo {
        FileInfo {
            attributes: HashMap::new(),
            reference: FileReference::new(raw_file_info),
        }
    }

    /// Use the pointer only while this `FileInfo` or a clone of it exists.
    pub fn raw_file_info(&self) -> *mut NautilusFileInfo {
        self.reference.0
    }

    pub fn get_uri(&self) -> String {
        unsafe { string_from_g_string(nautilus_file_info_get_uri(self.raw_file_info())) }
    }

    pub fn get_uri_scheme(&self) -> String {
        unsafe { string_from_g_string(nautilus_file_info_get_uri_scheme(self.raw_file_info())) }
    }

    pub fn invalidate_extension_info(&self) {
        unsafe {
            nautilus_file_info_invalidate_extension_info(self.raw_file_info());
        }
    }

    pub fn add_attribute(&mut self, name: &str, value: &str) -> &mut FileInfo {
        self.attributes.insert(name.to_string(), value.to_string());
        self
    }
}

/// Copies and frees a string allocated by GLib. Returns an empty string for NULL.
unsafe fn string_from_g_string(g_string: *mut c_char) -> String {
    if g_string.is_null() {
        return String::new();
    }
    let string = CStr::from_ptr(g_string).to_string_lossy().into_owned();
    g_free(g_string as gpointer);
    string
}

pub struct UpdateFileInfoOperationHandle {
    pub skip_response: bool,
}

type SharedOperationHandle = Arc<Mutex<UpdateFileInfoOperationHandle>>;

/// Frees the handle given to Nautilus in update_file_info.
///
/// Call once per update, on the main thread, when the update is cancelled or
/// completed: Nautilus does not pass the handle back after either.
unsafe fn free_operation_handle(handle: *mut NautilusOperationHandle) {
    drop(Box::from_raw(handle as *mut SharedOperationHandle));
}

/// An update in flight: the provider fills in `file_info` on a worker thread,
/// then `finish` reports the result to Nautilus on the main thread.
struct PendingUpdate {
    file_info: FileInfo,
    provider: *mut NautilusInfoProvider,
    update_complete: *mut GClosure,
    handle: *mut NautilusOperationHandle,
    state: SharedOperationHandle,
    failed: bool,
}

unsafe impl Send for PendingUpdate {}

impl PendingUpdate {
    /// Nautilus objects are not thread-safe, and cancel_update runs on the main
    /// thread, so everything that touches them is queued there.
    fn finish_on_main_thread(self) {
        unsafe extern "C" fn finish(data: gpointer) -> gboolean {
            Box::from_raw(data as *mut PendingUpdate).finish();
            G_SOURCE_REMOVE
        }

        unsafe {
            // An idle source always runs on the thread that owns the default main
            // context. g_main_context_invoke could run `finish` on this thread instead.
            g_idle_add_full(
                G_PRIORITY_DEFAULT,
                Some(finish),
                Box::into_raw(Box::new(self)) as gpointer,
                None,
            );
        }
    }

    fn is_cancelled(&self) -> bool {
        lock(&self.state).skip_response
    }

    unsafe fn finish(self) {
        let result = if self.failed {
            NautilusOperationResult::NautilusOperationFailed
        } else {
            for (attr_name, attr_value) in &self.file_info.attributes {
                // Check before every attribute, because adding an attribute runs signal
                // handlers that can cancel this update, which frees `self.handle`.
                if self.is_cancelled() {
                    break;
                }

                let attr_name_c = to_cstring(attr_name);
                let attr_value_c = to_cstring(attr_value);

                nautilus_file_info_add_string_attribute(
                    self.file_info.raw_file_info(),
                    attr_name_c.as_ptr(),
                    attr_value_c.as_ptr(),
                );
            }
            NautilusOperationResult::NautilusOperationComplete
        };

        if !self.is_cancelled() {
            nautilus_info_provider_update_complete_invoke(
                self.update_complete,
                self.provider,
                self.handle,
                result,
            );
            free_operation_handle(self.handle);
        }

        g_closure_unref(self.update_complete);
    }
}

macro_rules! info_provider_iface {
    ($iface_init_fn:ident, $update_file_info_fn:ident, $cancel_update_fn:ident, $rust_provider:ident, $set_rust_provider:ident) => {
        /// # Safety
        ///
        /// This generated function is used as a Nautilus callback. Do not call directly.
        /// Use `NautilusModule.add_info_provider()` instead.
        #[no_mangle]
        pub unsafe extern "C" fn $iface_init_fn(iface: gpointer, _: gpointer) {
            use crate::nautilus_ffi::NautilusInfoProviderIface;

            let iface_struct = iface as *mut NautilusInfoProviderIface;
            (*iface_struct).update_file_info = Some($update_file_info_fn);
            (*iface_struct).cancel_update = Some($cancel_update_fn);
        }

        /// # Safety
        ///
        /// This generated function is used as a Nautilus callback. Do not call directly.
        #[no_mangle]
        pub unsafe extern "C" fn $update_file_info_fn(
            provider: *mut NautilusInfoProvider,
            file: *mut NautilusFileInfo,
            update_complete: *mut GClosure,
            handle: *mut *mut NautilusOperationHandle,
        ) -> NautilusOperationResult {
            use std::sync::{Arc, Mutex};
            use std::thread;

            let file_info = FileInfo::new(file);

            let should_update_file_info = catch_panic(|| match *lock(&$rust_provider) {
                Some(ref p) => p.should_update_file_info(&file_info),
                None => false,
            })
            .unwrap_or(false);

            let state = Arc::new(Mutex::new(UpdateFileInfoOperationHandle {
                skip_response: false,
            }));
            *handle = Box::into_raw(Box::new(state.clone())) as *mut NautilusOperationHandle;

            let mut pending = PendingUpdate {
                file_info,
                provider,
                update_complete: g_closure_ref(update_complete),
                handle: *handle,
                state,
                failed: false,
            };

            // Finish later even without an update, because Nautilus can discard the attributes
            // from all providers if one provider completes immediately.
            if !should_update_file_info {
                pending.finish_on_main_thread();
                return NautilusOperationResult::NautilusOperationInProgress;
            }

            lazy_static! {
                static ref UPDATE_LOCK: Mutex<()> = Mutex::new(());
            }

            thread::spawn(move || {
                // Clone the provider out of the lock, so a slow update does not
                // block the main thread's callbacks on the lock.
                let rust_provider = lock(&$rust_provider).clone();
                let parallel = catch_panic(|| match rust_provider {
                    Some(ref p) => p.allow_parallel_updates(),
                    None => false,
                })
                .unwrap_or(false);
                // Run one update at a time unless the provider allows more, because a
                // cancelled update keeps running and a provider may not expect a second
                // update to overlap it.
                let _update_guard = if parallel {
                    None
                } else {
                    Some(lock(&UPDATE_LOCK))
                };
                // Skip the provider call if this update was cancelled while waiting for
                // UPDATE_LOCK, so later updates do not wait for a discarded result.
                if lock(&pending.state).skip_response {
                    pending.finish_on_main_thread();
                    return;
                }
                let updated = catch_panic(|| {
                    if let Some(ref p) = rust_provider {
                        p.update_file_info(&mut pending.file_info);
                    }
                });
                pending.failed = updated.is_none();
                // Always finish, so Nautilus is not left waiting on this file.
                pending.finish_on_main_thread();
            });

            return NautilusOperationResult::NautilusOperationInProgress;
        }

        /// # Safety
        ///
        /// This generated function is used as a Nautilus callback. Do not call directly.
        #[no_mangle]
        pub unsafe extern "C" fn $cancel_update_fn(
            _provider: *mut NautilusInfoProvider,
            handle: *mut NautilusOperationHandle,
        ) {
            let state = &*(handle as *const SharedOperationHandle);
            lock(state).skip_response = true;
            free_operation_handle(handle);
        }

        pub fn $set_rust_provider(info_provider: Box<dyn InfoProvider>) {
            *lock(&$rust_provider) = Some(Arc::from(info_provider));
        }

        lazy_static! {
            static ref $rust_provider: Mutex<Option<Arc<dyn InfoProvider>>> = Mutex::new(None);
        }
    };
}

#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_0, info_provider_update_file_info_0, info_provider_cancel_update_0, INFO_PROVIDER_0, set_info_provider_0);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_1, info_provider_update_file_info_1, info_provider_cancel_update_1, INFO_PROVIDER_1, set_info_provider_1);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_2, info_provider_update_file_info_2, info_provider_cancel_update_2, INFO_PROVIDER_2, set_info_provider_2);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_3, info_provider_update_file_info_3, info_provider_cancel_update_3, INFO_PROVIDER_3, set_info_provider_3);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_4, info_provider_update_file_info_4, info_provider_cancel_update_4, INFO_PROVIDER_4, set_info_provider_4);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_5, info_provider_update_file_info_5, info_provider_cancel_update_5, INFO_PROVIDER_5, set_info_provider_5);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_6, info_provider_update_file_info_6, info_provider_cancel_update_6, INFO_PROVIDER_6, set_info_provider_6);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_7, info_provider_update_file_info_7, info_provider_cancel_update_7, INFO_PROVIDER_7, set_info_provider_7);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_8, info_provider_update_file_info_8, info_provider_cancel_update_8, INFO_PROVIDER_8, set_info_provider_8);
#[rustfmt::skip] info_provider_iface!(info_provider_iface_init_9, info_provider_update_file_info_9, info_provider_cancel_update_9, INFO_PROVIDER_9, set_info_provider_9);

pub fn info_provider_iface_externs() -> Vec<unsafe extern "C" fn(gpointer, gpointer)> {
    vec![
        info_provider_iface_init_0,
        info_provider_iface_init_1,
        info_provider_iface_init_2,
        info_provider_iface_init_3,
        info_provider_iface_init_4,
        info_provider_iface_init_5,
        info_provider_iface_init_6,
        info_provider_iface_init_7,
        info_provider_iface_init_8,
        info_provider_iface_init_9,
    ]
}

pub fn rust_info_provider_setters() -> Vec<fn(Box<dyn InfoProvider>)> {
    vec![
        set_info_provider_0,
        set_info_provider_1,
        set_info_provider_2,
        set_info_provider_3,
        set_info_provider_4,
        set_info_provider_5,
        set_info_provider_6,
        set_info_provider_7,
        set_info_provider_8,
        set_info_provider_9,
    ]
}

static NEXT_INFO_PROVIDER_IFACE_INDEX: AtomicUsize = AtomicUsize::new(0);

pub fn take_next_info_provider_iface_index() -> usize {
    NEXT_INFO_PROVIDER_IFACE_INDEX.fetch_add(1, Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gobject_ffi::{g_cclosure_new, g_object_new, G_TYPE_OBJECT};
    use std::ptr;
    use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
    use std::time::Duration;

    type UpdateFileInfoFn = unsafe extern "C" fn(
        *mut NautilusInfoProvider,
        *mut NautilusFileInfo,
        *mut GClosure,
        *mut *mut NautilusOperationHandle,
    ) -> NautilusOperationResult;

    /// Reports the start of each update, then blocks the update until the test releases it.
    struct SerialProvider {
        started: Sender<()>,
        release: Mutex<Receiver<()>>,
    }

    impl InfoProvider for SerialProvider {
        fn should_update_file_info(&self, _file_info: &FileInfo) -> bool {
            true
        }

        fn update_file_info(&self, _file_info: &mut FileInfo) {
            self.started.send(()).unwrap();
            let _ = lock(&self.release).recv();
        }
    }

    struct ParallelProvider(SerialProvider);

    impl InfoProvider for ParallelProvider {
        fn should_update_file_info(&self, file_info: &FileInfo) -> bool {
            self.0.should_update_file_info(file_info)
        }

        fn update_file_info(&self, file_info: &mut FileInfo) {
            self.0.update_file_info(file_info)
        }

        fn allow_parallel_updates(&self) -> bool {
            true
        }
    }

    struct DecliningProvider;

    impl InfoProvider for DecliningProvider {
        fn should_update_file_info(&self, _file_info: &FileInfo) -> bool {
            false
        }

        fn update_file_info(&self, _file_info: &mut FileInfo) {
            unreachable!()
        }
    }

    fn new_provider() -> (SerialProvider, Receiver<()>, Sender<()>) {
        let (started_sender, started) = channel();
        let (release, release_receiver) = channel();
        let provider = SerialProvider {
            started: started_sender,
            release: Mutex::new(release_receiver),
        };
        (provider, started, release)
    }

    fn start_update(update_file_info: UpdateFileInfoFn) {
        unsafe extern "C" fn update_complete() {}

        unsafe {
            // Use a plain GObject and an empty closure, because no test runs the main loop
            // that would report the result to Nautilus.
            let file = g_object_new(G_TYPE_OBJECT, ptr::null()) as *mut NautilusFileInfo;
            let closure = g_cclosure_new(Some(update_complete), ptr::null_mut(), None);
            let mut handle = ptr::null_mut();
            let result = update_file_info(ptr::null_mut(), file, closure, &mut handle);
            assert!(matches!(
                result,
                NautilusOperationResult::NautilusOperationInProgress
            ));
        }
    }

    #[test]
    fn updates_run_one_at_a_time_by_default() {
        let (provider, started, release) = new_provider();
        set_info_provider_8(Box::new(provider));

        start_update(info_provider_update_file_info_8);
        start_update(info_provider_update_file_info_8);

        started.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            started.recv_timeout(Duration::from_millis(200)),
            Err(RecvTimeoutError::Timeout)
        );
        release.send(()).unwrap();
        started.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn updates_overlap_if_the_provider_allows_it() {
        let (provider, started, _release) = new_provider();
        set_info_provider_9(Box::new(ParallelProvider(provider)));

        start_update(info_provider_update_file_info_9);
        start_update(info_provider_update_file_info_9);

        started.recv_timeout(Duration::from_secs(5)).unwrap();
        started.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn declined_update_does_not_complete_immediately() {
        set_info_provider_7(Box::new(DecliningProvider));

        start_update(info_provider_update_file_info_7);
    }

    #[test]
    fn new_and_clone_each_add_a_reference() {
        unsafe {
            // Use a plain GObject as the file, because `new` only calls g_object_ref on the pointer.
            let object = g_object_new(G_TYPE_OBJECT, ptr::null());
            assert_eq!((*object).ref_count, 1);

            let file_info = FileInfo::new(object as *mut NautilusFileInfo);
            assert_eq!((*object).ref_count, 2);

            let _clone = file_info.clone();
            assert_eq!((*object).ref_count, 3);
        }
    }

    #[test]
    fn attributes_can_be_moved_out() {
        let mut file_info = unsafe {
            let object = g_object_new(G_TYPE_OBJECT, ptr::null());
            FileInfo::new(object as *mut NautilusFileInfo)
        };
        file_info.add_attribute("name", "value");

        let attributes = file_info.attributes;

        assert_eq!(attributes["name"], "value");
    }
}
