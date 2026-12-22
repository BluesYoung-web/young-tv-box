# Third-party notices

Young TV Box is licensed under the GNU General Public License v3.0 or later
(`GPL-3.0-or-later`). See `LICENSE` for the full license text and `LICENSES/`
for third-party license texts.

## Bundled or linked runtimes

- **libmpv / mpv** (optional embedded MPV backend): mpv is licensed under
  `GPL-2.0-or-later` (or `LGPL-2.1-or-later` depending on build options).
  Young TV Box links libmpv dynamically and is distributed under
  `GPL-3.0-or-later`, which is compatible with GPL-2.0-or-later / GPL-3.0 terms.
  Upstream: https://github.com/mpv-player/mpv
- **NSH** (`nsh-core`, `nsh-base`, platform crates): Rust UI runtime used by
  this application. See the crates' own package metadata for license terms.

## crawler JVM host dependencies

The JVM host under `crawler-host-java/` uses the following Maven dependencies.
Their license texts are carried in the distributed jars or in `LICENSES/`
where applicable.

- **dex-translator / dex2jar** (`de.femtopedia.dex2jar:dex-translator`) —
  Apache License 2.0. `crawler-host-java/src/main/java/com/googlecode/dex2jar/ir/ts/NewTransformer.java`
  is adapted from dex2jar and retains its upstream copyright notice.
  Upstream: https://github.com/pxb1988/dex2jar
- **Gson** (`com.google.code.gson:gson`) — Apache License 2.0.
- **OkHttp** (`com.squareup.okhttp3:okhttp`) and Okio — Apache License 2.0.
- **jsoup** (`org.jsoup:jsoup`) — MIT License.
- **android-json** (`com.vaadin.external.google:android-json`) — Apache License 2.0.
- **Bouncy Castle** (`org.bouncycastle:bcprov-jdk18on`) — Bouncy Castle License
  (MIT-style).
- **JUnit** (`junit:junit`, test scope only) — Eclipse Public License 1.0.

Apache License 2.0: `LICENSES/Apache-2.0.txt`.
MIT License: `LICENSES/MIT.txt`.

## Compatibility stubs

The `com.github.catvod.*`, `android.*`, `org.json.*`, `okhttp3.*` and related
packages under `crawler-host-java/src/main/java` are minimal compatibility
declarations used to run plain Java spider jars in a desktop JVM. Android API
names follow the Android Open Source Project (Apache License 2.0); the stub
implementations in this repository are independent minimal implementations.
They are not a copy of the Android framework or of any TVBox/CatVod
application.

## Rust dependencies

Rust crate dependencies are listed in `Cargo.lock`; most are dual-licensed
MIT/Apache-2.0 or under permissive BSD/ISC/Unicode licenses. Their license
texts are available from each crate's source or `cargo metadata`.
