# Building from source

Runtion is one Rust crate. It needs Rust 1.100.0 or newer; `rust-toolchain.toml` pins it, so [rustup](https://rustup.rs) installs the right one on first build.

```sh
git clone https://github.com/lassejlv/runtion
cd runtion
cargo build --release
./target/release/runtion
```

The first build compiles Rune and takes a few minutes. Later builds take seconds.

## macOS

Install the Xcode command line tools (`xcode-select --install`). Nothing else.

## Windows

Install the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the **Desktop development with C++** workload, then build from a normal terminal.

## Linux

Debian and Ubuntu:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev \
  libxcursor-dev libxi-dev libxrandr-dev libvulkan-dev mesa-vulkan-drivers libfontconfig-dev libdbus-1-dev
```

Fedora:

```sh
sudo dnf install gcc pkgconf libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel \
  libXi-devel libXrandr-devel vulkan-loader-devel mesa-vulkan-drivers fontconfig-devel dbus-devel
```

Install a colour emoji font (`fonts-noto-color-emoji`) to see page icons.

On Wayland the window draws GNOME-style controls and blurs the desktop behind it where the compositor supports it. On X11 it's solid.

## Checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
NOTION_TOKEN=… cargo test live_writes -- --ignored --nocapture
```

To type-check the other platforms from Linux: `cargo xwin clippy --target x86_64-pc-windows-msvc` ([cargo-xwin](https://github.com/rust-cross/cargo-xwin) fetches the Windows SDK), and for macOS `rustup target add aarch64-apple-darwin`, then `cargo clippy --target aarch64-apple-darwin` with `CC_aarch64_apple_darwin=clang` and `CFLAGS_aarch64_apple_darwin="--target=arm64-apple-macos11 -isysroot <MacOSX.sdk>"`.

The last test makes a test page in your workspace, writes to it in every way the app does, checks what Notion saved, and moves it to the trash.

## Screenshots without a window

Every build can render its scenes to PNG, which is how the screenshots here are made:

```sh
cargo run -- --list-scenes
cargo run -- --snap docs/images/home-dark.png --scene page --theme dark --scale 2
```
