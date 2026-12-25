use crate::glib_ffi::{g_list_length, g_list_nth_data, GList};
use crate::info_provider::FileInfo;
use crate::nautilus_ffi::NautilusFileInfo;
use std::ffi::CString;

/// Cuts `s` at its first NUL byte, where C would end the string anyway,
/// so provider-supplied text cannot panic inside a Nautilus callback.
pub fn to_cstring(s: &str) -> CString {
    let end = s.find('\0').unwrap_or(s.len());
    CString::new(&s[..end]).unwrap_or_default()
}

pub fn file_info_vec_from_g_list(list: *mut GList) -> Vec<FileInfo> {
    let mut vec = Vec::new();
    unsafe {
        let length = g_list_length(list);
        for i in 0..length {
            let raw_file_info = g_list_nth_data(list, i) as *mut NautilusFileInfo;
            vec.push(FileInfo::new(raw_file_info));
        }
    }
    vec
}
