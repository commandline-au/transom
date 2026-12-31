# accesskit_unix 0.21.1 with Transom's fix

This is accesskit_unix 0.21.1 as published on crates.io (MIT OR
Apache-2.0, see `Cargo.toml`), used by transom-a11y through
`[patch.crates-io]` in the workspace `Cargo.toml`.

## The changes

`src/context.rs`, `run_event_loop`: it waits for `org.a11y.Status`'s
`IsEnabled` instead of `ScreenReaderEnabled` before putting windows on the
accessibility bus. at-spi2-core 2.62 (Transom's) has only `IsEnabled`, so
0.21.1 never activated and no Transom window could be read by Orca (found
by `tests/vm/access-reader.ini`, R14). accesskit_unix 0.24 makes the same
change upstream.

`src/context.rs`, `app_name`: the application's name on the bus is the
name the program was started by (`argv[0]`), not the file `current_exe`
resolves: Transom's desktop programs are one binary (`transom-desktop`)
started through symlinks, so every one was called transom-desktop.
accesskit_unix 0.24 still uses `current_exe`; when dropping this copy,
keep the names some other way (transom-a11y can't set them: accesskit
takes them only here).

## When to drop it

transom-a11y passes accesskit's `Node` and `TreeUpdate` to Slint's text
code (i-slint-core's `accessibility-text`), so accesskit must match Slint's:
0.24 with Slint 1.18, which pairs with accesskit_unix 0.21. When Slint
moves to accesskit 0.25 or later, move transom-a11y to the matching
accesskit_unix (0.24 or later), and remove this copy and the patch line.
