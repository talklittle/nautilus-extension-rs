# Changelog

## 0.9.2 (unreleased)

* Renamed the crates to `nautilus-extension3` and `nautilus-extension3-sys`, to make clear that they are for GTK 3. The API is the same as in `nautilus-extension` 0.9.1.
* `nautilus-extension` and `nautilus-extension-sys` 0.9.2 are deprecated and only re-export the new crates.
* For Nautilus 43 and later, use [nautilus-extension4](https://github.com/talklittle/nautilus-extension4-rs).
* Fixed missing column values for files where `should_update_file_info()` returns `false`. Nautilus could discard the values that another extension had already set for the file.

## 0.9.1 (2026-12-26)

* Added `InfoProvider::allow_parallel_updates()`. Return `true` to let `update_file_info()` run for several folders at once, so a slow folder doesn't delay the others. The default is still one call at a time.

## 0.9.0 (2026-12-26)

* Updated gtk-rs dependencies to gtk-sys 0.19 and glib-sys 0.22, which still use GTK+ 3. Extensions that depend on gtk-rs crates directly must update them to matching versions.
* Require GTK+ 3.22, GLib 2.56 and Rust 1.92.
* Removed `MenuItem::set_activate_cb()`, `nautilus_menu_item_activate_cb!` and `nautilus_menu_background_activate_cb!`, which were deprecated in 0.8.1. Use `MenuItem::on_activate()` instead.
* Changed `FileInfo::raw_file_info` from a public field to a read-only method. Use `file_info.raw_file_info()` to get the pointer.
* Changed `FileInfo::new()` to an `unsafe fn`. The caller must pass a pointer to a valid Nautilus file.
* Changed the `get_columns`, `get_file_items`, `get_background_items` and `get_pages` callback types in nautilus-extension-sys to `unsafe extern "C" fn`. Extensions that only use nautilus-extension need no changes for this.

## 0.8.1 (2026-12-26)

* Added `MenuItem::on_activate()`. It takes a Rust closure that receives the files as a `Vec<FileInfo>`. The Vec has a single element (the current folder) for a background menu item.
* Deprecated `MenuItem::set_activate_cb()`, `nautilus_menu_item_activate_cb!` and `nautilus_menu_background_activate_cb!`. Use `on_activate()` in new code.
* Fixed `FileInfo` stale reference bug. A `FileInfo { .. }` struct literal no longer compiles; use `FileInfo::new()` instead. A pattern that destructures a `FileInfo` must now include `..`.
* Fixed crash when a menu item is activated more than once.
* Fixed crash with strings containing a NUL byte, by cutting at the NUL byte.
* Fixed `FileInfo::get_uri()` and `get_uri_scheme()` to return an empty string instead of crashing when Nautilus returns NULL.
* Fixed issue so a slow `InfoProvider::update_file_info()` no longer blocks the Nautilus UI.
* Fixed memory leaks in `InfoProvider` updates, menus, and the `FileInfo` URI getters.
* Worked around a Nautilus 3 bug that leaked every submenu item each time a menu was built.
* Fixed a race where a cancelled update could still be reported. Apply `InfoProvider` results on the main thread.
* Fixed Nautilus crash when a provider or menu callback panics. Now the provider returns no items, or the update is reported as failed.

## 0.8.0 (2022-07-27)

* Fixed Clippy lint errors and warnings.
* Bumped version due to trait function signature changes.

## 0.7.0 (2022-07-26)

* Update gtk-rs and related dependencies to version 0.15.
* Require GTK+ 3.20 and Rust 1.57.
* Match -sys crate's minor version to main crate's (0.7).

## 0.6.1 (2020-05-13)

* Make methods in the `MenuProvider` trait optional.

## 0.6.0 (2020-05-10)

* Add `get_background_items()`

## 0.5.0 (2020-04-29)

* Replace deprecated `ATOMIC_USIZE_INIT`.
* Update dependencies

## 0.4.0 (2019-04-18)

* Replace `static mut` with safer alternatives.
* Require Rust 1.27.

## 0.3.1 (2018-04-03)

* Minor performance improvement using `Cow` instead of `String` when possible.

## 0.3.0 (2018-02-19)

* Require GTK+ 3.18 and Rust 1.24.

## 0.2.3 (2018-02-19)

* Fix warnings on Rust 1.24.

## 0.2.1 (2016-11-20)

* Convenience functions: `Column::new()`, `PropertyPage::new()`, `FileInfo.add_attribute()`.
* `Menu` and `MenuItem` functions prefer borrowing rather than moving.

## 0.2.0 (2016-11-19)

* Added PropertyPageProvider.

## 0.1.2 (2016-11-16)

* Removed unnecessary unsafe code and argument mutability.

## 0.1.1 (2016-11-12)

* Fixed unnecessary `FileInfo` lifetime and argument mutability.

## 0.1.0 (2016-11-10)

* First public release.
* ColumnProvider, InfoProvider, and MenuProvider are implemented.
* Enough code to allow [tmsu-nautilus-rs](https://github.com/talklittle/tmsu-nautilus-rs) to work.
