**English** · [简体中文](README.md)

# Young TV Box

An app written in Rust: its UI is `src/lib.rs`, and `nsh.json` names the root component (`"root": "App"`).

```sh
nsh run                      # this machine's backend; --target ios, android, web, macos, linux or windows
nsh check                    # cargo check of the crate, then type checks App.test.tsx
nsh test                     # cargo test, then App.test.tsx: the root tested from TypeScript, headless; --target to run it on a platform
nsh test nsh.json --trace    # headless: what the root mounts, and the time of each commit
nsh package --target web     # or ios, android, macos, linux, windows
```

`nsh run` and `nsh package` mount the root on every platform, the browser included, without QuickJS: the app is Rust
and native code from start to end (in the browser, with NSH's page script). Rust edits rebuild and restart the app.

```sh
cargo run
```

This starts the root directly on the machine's native desktop backend: GTK 4 on Linux, AppKit on macOS, Win32 on
Windows. Install the backend's development libraries before building.

The `nsh` commands build the app's runners from the NSH crates `Cargo.toml` depends on: crates.io's at the version of
the `nsh` you run (keep the `nsh-*` dependencies at that version when you upgrade `nsh`), or an NSH checkout's by path.

## A title bar of your own

The window keeps the system's title bar. To draw your own in its place (the window's background up to its top edge,
your controls beside the window's), hide the system's and lay out a `title_bar()` row at the top: it moves the window
and keeps its content clear of the window controls where it meets them, so a bar over each pane of a split view only
steps aside on the pane at the window's edge.

```rust
use nsh_base::title_bar;
use nsh_core::{desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes}, prelude::*};

app_window()
    .id("main")
    .attributes(WindowAttributes {
        title_bar: Some(TitleBarOptions { style: TitleBarStyle::Hidden, ..Default::default() }),
        ..Default::default()
    })
    .content(|| {
        view().flex_1().child(
            title_bar().h(px(44.0)).child(view().px_3().child(text("Young TV Box"))),
        )
    })
```

Its own padding goes on a view inside it; see [TitleBar](https://nsh.dev/elements/title-bar).

## Adding a TSX entry

TSX screens can use the Rust components and modules, with hot reloading for the TSX. The crate's set,
`#[native_module("young-tv-box/native")]` in `src/lib.rs`, already exports `App`. Add an `App.tsx`:

```tsx
import { mount } from "nsh";
import { App } from "young-tv-box/native";

mount(App);
```

then run it with `nsh run App.tsx` (`tsconfig.json` is there for it and the test): a named TSX entry
runs on QuickJS, while `nsh run` alone keeps running the Rust root. The first `nsh build App.tsx` writes the TypeScript
declarations of `young-tv-box/native` into `.nsh/types`. Register more with `registry.register::<…>()` (components),
`registry.module::<…>()` and `registry.class::<…>()`.

NSH-generated files stay in `.nsh/`: runner sources in `.nsh/rust/` and default packages in `.nsh/out/`.
Cargo keeps its normal `target/` directory and respects your existing `CARGO_TARGET_DIR`.

We recommend building with [huacnlee/cargo](https://github.com/huacnlee/cargo), the Cargo NSH is developed with: a
drop-in fork that builds each dependency once for all your projects and Git worktrees and keeps its build directory
under a size limit on its own, with nothing to configure. It builds under `~/.cargo/targets/` and still puts the
binaries in `target/`; it replaces `~/.cargo/bin/cargo`, and its README says how to put rustup's back.

```sh
curl -fsSL https://huacnlee.github.io/cargo/install.sh | sh     # Windows: irm https://huacnlee.github.io/cargo/install.ps1 | iex
```

## Young TV Box

A TVBox-compatible desktop client:

- **Config sources**: JSON / JSON5 / comments / Base64 / JPEG-tail Base64 / hex config decoding with diagnostics; plain class/dex jar Java spider (`csp_*`) sites. Adding a source preloads, verifies, and converts every referenced Java spider jar into the cache; jars carrying native/guard payloads are rejected.
- **Browse / search / detail**: categories, pagination, current-site search, parallel all-site search, automatic cross-site search for TVBox `msearch:` listing entries, play-line splitting (`$$$` / `#` / `$`) and detail metadata.
- **Playback**: local loopback media proxy (Range/206/HEAD/redirect/headers), in-window playback with two switchable players: NSH's built-in video component (AVPlayer/AVPlayerLayer on macOS) and embedded MPV (libmpv OpenGL render API drawing into an `NSOpenGLView`, no external window). Switch the current title's player from the player screen's top-right button, or choose the default player in Settings / Diagnostics, JSON parse interface (`type 1`) resolution, WebView page for `type 0` scope, poster cache, resumable progress saved every 5 seconds.
- **Library**: favorites, watch history and per-episode progress in SQLite under the app data directory.
- **Settings / diagnostics**: JVM host pid/port/health, heap, logs and cache clearing.

### Development

```sh
./scripts/build-host.sh          # builds crawler-host-java/build/install/crawler-host/lib
cargo test -p tvbox-core -p tvbox-jvm
nsh run                          # macOS native UI
nsh test                         # headless UI smoke test
```

On macOS the embedded MPV player requires libmpv (`brew install mpv`); the built-in player does not. `MPV_LIB_DIR` overrides the libmpv search directory (default `/opt/homebrew/lib`), and `make doctor` checks for libmpv.

Environment overrides: `YOUNGTV_DATA_DIR`, `YOUNGTV_CACHE_DIR`, `YOUNGTV_JAVA`, `YOUNGTV_HOST_CP`, `YOUNGTV_ROOT`.

### Packaging

```sh
./scripts/package.sh macos       # bundles minimal JRE (jlink), host jars, licenses, checksums
YOUNGTV_LINUX_JRE=... ./scripts/package.sh linux
YOUNGTV_WINDOWS_JRE=... ./scripts/package.sh windows
```

The macOS package is written to `.nsh/out/Young TV Box.app` with runtime files under `Contents/Resources/`
(`jre/`, `host/lib/`, `lib/`, `licenses/`, `checksums.txt`). The app locates `jre` and `host/lib` beside the
executable or its bundled resources. On macOS, libmpv and its Homebrew dynamic-library dependencies are copied into
`Resources/lib/` with rewritten install names, and their license files are included under `Resources/licenses/`.
Linux/Windows JREs should be produced with `jlink` and include `jdk.httpserver` (the JVM host's HTTP server uses
`com.sun.net.httpserver`), `java.net.http`, `jdk.crypto.ec`, `jdk.unsupported`, `jdk.zipfs` and the
desktop/sql/logging/xml modules.

### Releases (GitHub Actions)

Pushing a `v*` tag runs `.github/workflows/release.yml`, builds packages for macOS, Linux and Windows, and creates a
GitHub Release:

```sh
git tag v0.0.1
git push origin v0.0.1
```

Release assets:

- `Young-TV-Box-<version>-macos.dmg` (macOS disk image with a drag-to-Applications `.app`)
- `Young-TV-Box-<version>-linux-amd64.deb` / `Young-TV-Box-<version>-linux-amd64.tar.gz` (Ubuntu / Debian x86_64)
- `Young-TV-Box-<version>-linux-arm64.deb` / `Young-TV-Box-<version>-linux-arm64.tar.gz` (64-bit Raspberry Pi OS / Ubuntu ARM64)
- `Young-TV-Box-<version>-linux-arm32.deb` / `Young-TV-Box-<version>-linux-arm32.tar.gz` (32-bit armhf Raspberry Pi OS Trixie / Debian 13 / Ubuntu 24.04+)
- `Young-TV-Box-<version>-windows-setup.exe` (Windows installer built with Inno Setup)

Linux install:

```sh
sudo apt install ./Young-TV-Box-<version>-linux-amd64.deb
# or 64-bit Raspberry Pi / ARM64 Ubuntu:
sudo apt install ./Young-TV-Box-<version>-linux-arm64.deb
# or 32-bit armhf Raspberry Pi OS:
sudo apt install ./Young-TV-Box-<version>-linux-arm32.deb
```

The `.deb` installs to `/usr/lib/com.bluesyoung.youngtvbox`, creates `/usr/bin/YoungTVBox` and a desktop entry, and
depends on the system GTK4 / WebKitGTK 6.0 libraries. The 32-bit ARM packages require GTK4 >= 4.14 and support
Raspberry Pi OS Trixie, Debian 13, Ubuntu 24.04 and newer. Raspberry Pi OS Bookworm 32 (GTK4 4.8) and Bullseye are not
supported. The armhf build targets Pi 2/3/4/5; ARMv6 Pi 1 / Pi Zero is not included.

v1 boundaries: JS/XML/remote-API sites, `proxy://` local proxy callbacks from playback URLs, cloud-drive cookie login,
and automatic `type 0` WebView sniff replacement are out of scope; the host protocol still exposes `proxyLocal` for
future routing.

### License and scope

This project is released under the **GNU GPL v3.0 or later** (`GPL-3.0-or-later`); see `LICENSE`. Third-party components and license texts are listed in `THIRD_PARTY_NOTICES.md` and `LICENSES/`.

The repository contains no media content, playback sources, source configurations or third-party hardened spiders. Users supply their own config sources and referenced plugin jars and are responsible for their legality; jars carrying native/guard payloads are unsupported and rejected by the host.
