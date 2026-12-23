**简体中文** · [English](README.en.md)

# Young TV Box

一个用 Rust 编写的应用：UI 在 `src/lib.rs`，根组件由 `nsh.json` 声明（`"root": "App"`）。

```sh
nsh run                      # 本机后端；--target ios、android、web、macos、linux 或 windows
nsh check                    # 先对该 crate 执行 cargo check，再对 App.test.tsx 做类型检查
nsh test                     # 先 cargo test，再运行 App.test.tsx：从 TypeScript 测试根组件，无头模式；加 --target 在某个平台上运行
nsh test nsh.json --trace    # 无头模式：根组件挂载了什么，以及每次 commit 的耗时
nsh package --target web     # 或 ios、android、macos、linux、windows
```

`nsh run` 与 `nsh package` 会在每个平台（含浏览器）上挂载根组件，且不依赖 QuickJS：整个应用从始至终都是 Rust 与原生代码（在浏览器中借助 NSH 的页面脚本）。修改 Rust 会自动重新构建并重启应用。

```sh
cargo run
```

这会在本机的原生桌面后端上直接启动根组件：Linux 为 GTK 4，macOS 为 AppKit，Windows 为 Win32。构建前请先安装对应后端所需的开发库。

`nsh` 命令使用 `Cargo.toml` 所依赖的 NSH crate 构建应用的 runner：即与所运行 `nsh` 版本一致的 crates.io 版本（升级 `nsh` 时请把 `nsh-*` 依赖保持在同一版本），或通过路径指向某个 NSH 检出目录。

## 自定义标题栏

窗口默认保留系统标题栏。若想在原位置改由自己绘制（把窗口背景一直铺到顶边，将你的控件排到窗口旁边），可隐藏系统标题栏，并在顶部排布一个 `title_bar()` 行：它会移动窗口，并在与窗口控制按钮相接处让内容避让，因此覆盖在分栏视图各面板之上的标题栏，只在贴近窗口边缘的那个面板上侧让开。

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

它自身的内边距要加在其内部的一个视图上；参见 [TitleBar](https://nsh.dev/elements/title-bar)。

## 添加 TSX 入口

TSX 页面可以使用 Rust 组件与模块，并支持 TSX 热重载。crate 的模块集 `#[native_module("young-tv-box/native")]`（位于 `src/lib.rs`）已经导出了 `App`。新增一个 `App.tsx`：

```tsx
import { mount } from "nsh";
import { App } from "young-tv-box/native";

mount(App);
```

然后用 `nsh run App.tsx` 运行它（`tsconfig.json` 就是为它和测试准备的）：具名 TSX 入口在 QuickJS 上运行，而单独的 `nsh run` 仍运行 Rust 根组件。首次 `nsh build App.tsx` 会把 `young-tv-box/native` 的 TypeScript 声明写入 `.nsh/types`。用 `registry.register::<…>()`（组件）、`registry.module::<…>()` 和 `registry.class::<…>()` 注册更多。

NSH 生成的文件都留在 `.nsh/`：runner 源码在 `.nsh/rust/`，默认产物包在 `.nsh/out/`。Cargo 仍使用其普通的 `target/` 目录，并尊重你已有的 `CARGO_TARGET_DIR`。

推荐使用 [huacnlee/cargo](https://github.com/huacnlee/cargo) 构建，即 NSH 开发所用的 Cargo：一个可直接替换的 fork，为你所有的项目与 Git worktree 中每个依赖只构建一次，并自行把构建目录控制在大小上限内，无需任何配置。它在 `~/.cargo/targets/` 下构建，产物仍放到 `target/`；它会替换 `~/.cargo/bin/cargo`，其 README 说明了如何换回 rustup 的 cargo。

```sh
curl -fsSL https://huacnlee.github.io/cargo/install.sh | sh     # Windows: irm https://huacnlee.github.io/cargo/install.ps1 | iex
```

## Young TV Box

一个兼容 TVBox 的桌面客户端：

- **配置源**：JSON / JSON5 / 注释 / Base64 / JPEG 尾部 Base64 / hex 配置解码，并给出诊断；支持普通 class/dex jar 的 Java spider（`csp_*`）站点。添加配置源时自动下载、校验并预转换所有 Java spider jar 到缓存；带 native/guard 加固载荷的 jar 会被拒绝。
- **浏览 / 搜索 / 详情**：分类、分页、当前站点搜索、全站并行搜索、TVBox `msearch:` 片单条目自动跨站搜索、播放线路拆分（`$$$` / `#` / `$`）与详情元数据。
- **播放**：本地回环媒体代理（Range/206/HEAD/重定向/请求头），应用窗口内播放并支持双播放器切换：内置 NSH 视频组件（macOS 为 AVPlayer/AVPlayerLayer）与嵌入式 MPV（libmpv OpenGL render API 绘制到 `NSOpenGLView`，不打开外部窗口）；可在播放页右上角即时切换当前影片的播放器，也可在「设置 / 诊断」中选择默认播放器；解析 JSON 解析接口（`type 1`）结果，`type 0` 提供 WebView 页面，海报缓存，每 5 秒保存可续播进度。
- **媒体库**：收藏、观看历史与按集进度，存于应用数据目录下的 SQLite。
- **设置 / 诊断**：JVM 宿主的 pid/端口/健康状态、堆内存、日志与缓存清理。

### 开发

```sh
./scripts/build-host.sh          # 构建 crawler-host-java/build/install/crawler-host/lib
cargo test -p tvbox-core -p tvbox-jvm
nsh run                          # macOS 原生 UI
nsh test                         # 无头 UI 冒烟测试
```

macOS 使用嵌入式 MPV 需安装 libmpv（`brew install mpv`）；内置播放器不依赖该库。`MPV_LIB_DIR` 可覆盖链接库目录（默认 `/opt/homebrew/lib`），`make doctor` 会检查 libmpv 是否可用。

环境变量覆盖：`YOUNGTV_DATA_DIR`、`YOUNGTV_CACHE_DIR`、`YOUNGTV_JAVA`、`YOUNGTV_HOST_CP`、`YOUNGTV_ROOT`。

### 打包

```sh
./scripts/package.sh macos       # 捆绑精简 JRE（jlink）、宿主 jar、许可证与校验和
YOUNGTV_LINUX_JRE=... ./scripts/package.sh linux
YOUNGTV_WINDOWS_JRE=... ./scripts/package.sh windows
```

macOS 包写入 `.nsh/out/Young TV Box.app`，运行时文件位于 `Contents/Resources/` 下（`jre/`、`host/lib/`、`lib/`、`licenses/`、`checksums.txt`）。应用会在可执行文件旁或其打包资源中定位 `jre` 与 `host/lib`；macOS 包会把 libmpv 及其 Homebrew 动态库依赖一并复制到 `Resources/lib/` 并重写引用，相关许可证也会进入 `Resources/licenses/`。Linux/Windows 的 JRE 建议用 `jlink` 生成，并包含 `jdk.httpserver`（JVM 宿主的 HTTP 服务使用 `com.sun.net.httpserver`）、`java.net.http`、`jdk.crypto.ec`、`jdk.unsupported`、`jdk.zipfs` 以及 desktop/sql/logging/xml 模块。

### 发布（GitHub Actions）

推送 `v*` 标签会触发 `.github/workflows/release.yml`，分别打包 macOS、Linux、Windows 产物并创建 GitHub Release：

```sh
git tag v0.0.1
git push origin v0.0.1
```

产物命名：

- `Young-TV-Box-<version>-macos.dmg`（macOS 磁盘映像，内含可拖入 Applications 的 `.app`）
- `Young-TV-Box-<version>-linux-amd64.deb` / `Young-TV-Box-<version>-linux-amd64.tar.gz`（Ubuntu / Debian x86_64）
- `Young-TV-Box-<version>-linux-arm64.deb` / `Young-TV-Box-<version>-linux-arm64.tar.gz`（树莓派 64 位系统 / Ubuntu ARM64）
- `Young-TV-Box-<version>-linux-arm32.deb` / `Young-TV-Box-<version>-linux-arm32.tar.gz`（树莓派 32 位 armhf，Raspberry Pi OS Trixie / Debian 13 / Ubuntu 24.04+）
- `Young-TV-Box-<version>-windows-setup.exe`（Windows 安装程序，由 Inno Setup 生成）

Linux 安装：

```sh
sudo apt install ./Young-TV-Box-<version>-linux-amd64.deb
# 或树莓派 64 位 / ARM64 Ubuntu：
sudo apt install ./Young-TV-Box-<version>-linux-arm64.deb
# 或树莓派 32 位 armhf：
sudo apt install ./Young-TV-Box-<version>-linux-arm32.deb
```

`.deb` 会安装到 `/usr/lib/com.bluesyoung.youngtvbox`，创建 `/usr/bin/YoungTVBox` 和桌面入口，依赖系统 GTK4/WebKitGTK 6.0。32 位 ARM 包依赖 GTK4 ≥ 4.14，只支持 Raspberry Pi OS Trixie / Debian 13 / Ubuntu 24.04 及更新系统；Raspberry Pi OS Bookworm 32 位（GTK4 4.8）和 Bullseye 暂不支持。32 位支持面向 Pi 2/3/4/5 的 armhf，不包含 ARMv6 的 Pi 1/Zero。

v1 范围边界：JS/XML/远程 API 站点、播放地址中的 `proxy://` 本地代理回调、云盘 Cookie 登录、`type 0` 的 WebView 自动嗅探替换均不在范围内；宿主协议仍暴露 `proxyLocal` 以备后续接入。

### 许可与使用边界

本项目以 **GNU GPL v3.0 或更高版本**（`GPL-3.0-or-later`）发布，详见 `LICENSE`。第三方组件与许可文本见 `THIRD_PARTY_NOTICES.md` 与 `LICENSES/`。

仓库不包含任何影视内容、播放源地址、源代码配置或第三方加固 spider。用户自行提供配置源及其引用的插件 jar，并自行确认其合法性；带 native/guard 加固载荷的 jar 不在支持范围内，会被宿主拒绝。
