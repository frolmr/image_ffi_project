# image_ffi_project

A Rust study project: a command-line utility that loads an image, applies a
dynamically loaded plugin (`cdylib`), and saves the result as PNG.

The workspace contains the host binary, two example plugins, and a small
interface crate that keeps the FFI signature shared between both sides.

## Workspace layout

```text
image_ffi_project/
├── Cargo.toml                  # Workspace
├── image_processor/            # Host binary + library
│   ├── Cargo.toml
│   └── src/
│       ├── main.rs             # CLI parsing and error reporting
│       ├── lib.rs              # Pipeline orchestration
│       ├── cli.rs              # clap arguments
│       ├── error.rs            # AppError
│       ├── image_io.rs         # Decode to RGBA8 / encode PNG
│       └── plugin_loader.rs    # Plugin name -> path, Library/Symbol loading
├── plugin_interface/           # FFI contract, params parser, panic guard
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs
│       ├── ffi.rs              # ProcessImageFn + run_guarded
│       └── params.rs           # key=value parser
├── mirror_plugin/              # cdylib: horizontal/vertical mirror
│   ├── Cargo.toml
│   └── src/lib.rs
├── blur_plugin/                # cdylib: separable box blur
│   ├── Cargo.toml
│   └── src/lib.rs
├── params/
│   ├── mirror.txt
│   └── blur.txt
├── input.png
└── README.md
```

## Requirements

- Rust 1.88 or newer (edition 2024; `image` 0.25 requires 1.88).
- Linux, macOS, or Windows.

## Build

```bash
cargo build --workspace
```

This builds the host binary and both plugins. On Linux the plugin libraries
appear as `target/debug/libmirror.so` and `target/debug/libblur.so`; macOS and
Windows use `lib{name}.dylib` and `{name}.dll`.

## Launch examples

```bash
# mirror
cargo run -p image_processor -- \
  --input input.png \
  --output out_mirror.png \
  --plugin mirror \
  --params params/mirror.txt

# blur
cargo run -p image_processor -- \
  --input input.png \
  --output out_blur.png \
  --plugin blur \
  --params params/blur.txt
```

## Command-line arguments

| Argument              | Required | Description                                                               |
| --------------------- | -------- | ------------------------------------------------------------------------- |
| `--input <FILE>`      | yes      | Original image (PNG/JPEG decoding enabled); format detected from contents |
| `--output <FILE>`     | yes      | Destination path; the image is always written as PNG                      |
| `--plugin <NAME>`     | yes      | Bare plugin name, e.g. `mirror`, without `lib`/`.so`/`.dll`               |
| `--params <FILE>`     | yes      | Text file with plugin parameters                                          |
| `--plugin-path <DIR>` | no       | Directory containing the plugin library; default `target/debug`           |

Running without arguments prints the full help message.

## Parameter files

Parameters are plain text `key=value` pairs separated by commas, semicolons,
or newlines. `#` starts a comment, whitespace is trimmed, unknown keys are
ignored, and missing keys fall back to the plugin's defaults. Boolean values
are lowercase `true` or `false`.

```text
# params/mirror.txt
horizontal=true,vertical=false

# params/blur.txt
radius=4,iterations=3
```

| Plugin | Key          | Default | Meaning                               |
| ------ | ------------ | ------- | ------------------------------------- |
| mirror | `horizontal` | `false` | Reflect left-to-right                 |
| mirror | `vertical`   | `false` | Reflect top-to-bottom                 |
| blur   | `radius`     | `1`     | Half the side of the averaging square |
| blur   | `iterations` | `1`     | Number of blur passes                 |

## Plugins

- **mirror** swaps pixels in place (columns, rows, or both).
- **blur** applies a separable box blur: each iteration is one horizontal and
  one vertical averaging pass. Window bounds are clipped at the image borders,
  so border pixels average only the pixels that exist. Each pass costs
  `O(width * height)`, independently of the radius.

## FFI safety

- `plugin_interface::ProcessImageFn` is the single shared definition of the
  exported `process_image` signature.
- `plugin_interface::run_guarded` is the one place where the host's raw
  pointers are converted into Rust values. It validates dimensions and
  pointers, keeps a backup of the RGBA buffer, and restores it if the plugin
  returns an error or panics. The whole plugin body runs inside
  `std::panic::catch_unwind`, so a panic cannot cross the FFI boundary.
- `Plugin` owns the `libloading::Library`; each `Symbol` borrows from it, so
  the library cannot be unloaded while the function is being called.
- The RGBA `Vec<u8>` and the `CString` parameter live in the host for the whole
  call. The plugin receives raw pointers and never frees them.
- Because the required `process_image` signature returns `void`, plugins built
  with `plugin_interface` also export `plugin_last_error`. `run_guarded`
  records the failure message there, and the host checks it after every call.
  The pointer is valid until the next plugin call on the same thread.
- The plugin does not print failures itself: the host reports the propagated
  `PluginFailed` error exactly once. The `log` facade is not used across the
  boundary because a cdylib may link its own copy of `log`.

## Error handling

Missing input/parameter files, invalid plugin names, unreadable or broken
libraries, missing `process_image` symbols, undecodable images, and failed PNG
writes are all returned as `AppError`, printed clearly, and produce exit
code 1.

Plugin-side failures are propagated too: after `process_image` returns, the
host reads `plugin_last_error`. If it holds a message, `Plugin::process_image`
returns `AppError::PluginFailed`, and the pipeline stops **before** saving the
output. No output file is created; an older file at that path is left
untouched. The plugin still rolls back partial buffer changes; the host prints
the failure once. Plugins that do not export `plugin_last_error` (for example,
a minimal hand-written plugin) are accepted with a warning at load time, but
their internal failures cannot be detected because the required FFI signature
has no return value.
