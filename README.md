# nautilus-extension3

[![Build Status](https://github.com/talklittle/nautilus-extension3-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/talklittle/nautilus-extension3-rs/actions?query=workflow%3ACI)

**For Nautilus 43 and later (GTK 4), use [nautilus-extension4](https://github.com/talklittle/nautilus-extension4-rs).**

A safe Rust wrapper for the GTK 3 version of the libnautilus-extension C library, to write extensions for the GNOME Nautilus file browser (Files). Supports Nautilus 3.x to 42.

## Example

See [tmsu-nautilus-rs](https://github.com/talklittle/tmsu-nautilus-rs) for a usage example.

## Requirements

* Nautilus 3.x to 42
* Gtk+ 3.22+
* GLib 2.56+
* Rust 1.92+

## Moving from nautilus-extension

`nautilus-extension` is the old name of this crate and is deprecated. Depend on `nautilus-extension3` and replace `nautilus_extension` with `nautilus_extension3` in your code. The API is the same.

## Release notes

See the [changelog](https://github.com/talklittle/nautilus-extension3-rs/blob/master/CHANGELOG.md) for changes between versions.

## License

[GNU General Public License version 3](https://github.com/talklittle/nautilus-extension3-rs/blob/master/COPYING.txt)
