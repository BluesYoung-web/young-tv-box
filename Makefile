# Young TV Box 开发调试入口
SHELL := /bin/bash
.DEFAULT_GOAL := help
MAKEFLAGS += --no-print-directory

CARGO ?= cargo
NSH ?= nsh
JAVA ?= java
GRADLE ?=
OUT ?= $(CURDIR)/.nsh/out
VERIFY_CONFIG ?=
VERIFY_API ?=
PKG_TARGET ?=
HOST_ARGS ?= serve

GRADLE_DEFAULT := $(shell command -v gradle 2>/dev/null)
GRADLE_WRAPPER := $(firstword $(wildcard $(HOME)/.gradle/wrapper/dists/gradle-9.2.1-all/*/gradle-9.2.1/bin/gradle))
GRADLE_BIN = $(if $(strip $(GRADLE)),$(GRADLE),$(if $(GRADLE_DEFAULT),$(GRADLE_DEFAULT),$(GRADLE_WRAPPER)))

.PHONY: help doctor setup fmt fmt-check clippy lint fix check check-rust check-workspace test test-workspace test-ui test-all build build-release run run-cargo debug debug-verbose host-build host-test host-run host-clean verify verify-host clean clean-verify clean-cache package package-macos package-linux package-windows distclean

help:
	@printf '%s\n' 'Young TV Box 常用命令：'
	@printf '  %-16s %s\n' 'make doctor' '检查 cargo/nsh/java/gradle/python3/rustfmt/clippy 是否可用'
	@printf '  %-16s %s\n' 'make setup' '安装缺失的 rustfmt/clippy 组件'
	@printf '  %-16s %s\n' 'make run' '启动 nsh 桌面端（Rust 修改后自动重建）'
	@printf '  %-16s %s\n' 'make debug' '带 RUST_LOG=debug 启动桌面端'
	@printf '  %-16s %s\n' 'make check' 'nsh check：Rust check + TSX 类型检查'
	@printf '  %-16s %s\n' 'make test' '核心 Rust 测试：cargo test -p tvbox-core -p tvbox-jvm'
	@printf '  %-16s %s\n' 'make test-all' '核心 Rust 测试 + nsh test + JVM host test'
	@printf '  %-16s %s\n' 'make fmt-check' 'cargo fmt --all -- --check'
	@printf '  %-16s %s\n' 'make lint' 'fmt-check + cargo clippy --workspace --all-targets'
	@printf '  %-16s %s\n' 'make fix' 'cargo fmt --all + cargo clippy --fix（会修改代码）'
	@printf '  %-16s %s\n' 'make host-build' '构建 crawler-host-java 到 build/install/crawler-host/lib'
	@printf '  %-16s %s\n' 'make verify-host' '通过 JVM HTTP 宿主协议验证用户提供的配置；VERIFY_CONFIG=<url> VERIFY_API=csp_*'
	@printf '  %-16s %s\n' 'make package' '按当前平台打包；PKG_TARGET=macos|linux|windows 可指定'
	@printf '  %-16s %s\n' 'make clean' '清理 cargo/Gradle/包产物/验证缓存；保留 jar 缓存'
	@printf '  %-16s %s\n' 'make distclean' 'clean + 删除 .cache'
	@printf '\n示例：\n'
	@printf '  make test-all\n'
	@printf '  make verify-host VERIFY_CONFIG=https://example.test/config.json VERIFY_API=csp_Demo\n'
	@printf '  GRADLE=/path/to/gradle make host-test\n'

doctor:
	@missing=0; \
	for c in "$(CARGO)" "$(NSH)" "$(JAVA)" python3; do \
		if command -v "$$c" >/dev/null 2>&1; then \
			printf '[ok] %-8s %s\n' "$$c" "$$(command -v "$$c")"; \
		else \
			printf '[缺] %-8s 未找到\n' "$$c"; \
			missing=1; \
		fi; \
	done; \
	g='$(GRADLE_BIN)'; \
	if [ -n "$$g" ] && [ -x "$$g" ]; then \
		printf '[ok] %-8s %s\n' gradle "$$g"; \
	else \
		printf '[缺] %-8s 未找到；设置 GRADLE=/path/to/gradle\n' gradle; \
		missing=1; \
	fi; \
	if command -v "$(CARGO)" >/dev/null 2>&1; then \
		printf '       %s\n' "$$($(CARGO) --version 2>&1 | head -n 1)"; \
	fi; \
	if command -v "$(JAVA)" >/dev/null 2>&1; then \
		printf '       %s\n' "$$($(JAVA) -version 2>&1 | head -n 1)"; \
	fi; \
	for sub in fmt clippy; do \
		if "$(CARGO)" "$$sub" --version >/dev/null 2>&1; then \
			printf '[ok] %-8s cargo %s\n' "$$sub" "$$sub"; \
		else \
			printf '[缺] %-8s 未安装；运行 make setup\n' "cargo-$$sub"; \
			missing=1; \
		fi; \
	done; \
	mpv_ok=0; \
	if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists mpv 2>/dev/null; then \
		mpv_ok=1; \
		printf '[ok] %-8s pkg-config mpv\n' libmpv; \
	elif [ -e /opt/homebrew/lib/libmpv.dylib ] || [ -e /opt/homebrew/opt/mpv/lib/libmpv.dylib ] || [ -e /usr/local/lib/libmpv.so ] || [ -e /usr/lib/x86_64-linux-gnu/libmpv.so ]; then \
		mpv_ok=1; \
		printf '[ok] %-8s libmpv\n' libmpv; \
	fi; \
	if [ "$$mpv_ok" -ne 1 ]; then \
		printf '[缺] %-8s 未找到；macOS 运行 brew install mpv\n' libmpv; \
		missing=1; \
	fi; \
	exit $$missing

setup:
	rustup component add rustfmt clippy

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

clippy:
	$(CARGO) clippy --workspace --all-targets

lint: fmt-check clippy

fix:
	$(CARGO) fmt --all
	$(CARGO) clippy --fix --allow-dirty --allow-staged --workspace --all-targets

check:
	$(NSH) check

check-rust:
	$(CARGO) check -p tvbox-core -p tvbox-jvm

check-workspace:
	$(CARGO) check --workspace --all-targets

test:
	$(CARGO) test -p tvbox-core -p tvbox-jvm

test-workspace:
	$(CARGO) test --workspace

test-ui:
	$(NSH) test

test-all:
	$(MAKE) test
	$(MAKE) test-ui
	$(MAKE) host-test

build:
	$(CARGO) build --workspace

build-release:
	$(CARGO) build --workspace --release

run:
	$(NSH) run

run-cargo:
	$(CARGO) run

debug:
	RUST_LOG=debug $(NSH) run

debug-verbose:
	RUST_LOG=debug,nsh=debug $(NSH) run

host-build:
	GRADLE="$(GRADLE_BIN)" ./scripts/build-host.sh

host-test:
	@if [ -z "$(GRADLE_BIN)" ]; then \
		printf '%s\n' 'gradle 9.2.1 not found; set GRADLE=/path/to/gradle' >&2; \
		exit 2; \
	fi; \
	"$(GRADLE_BIN)" --console=plain -p crawler-host-java test

host-run:
	@if [ -z "$(GRADLE_BIN)" ]; then \
		printf '%s\n' 'gradle 9.2.1 not found; set GRADLE=/path/to/gradle' >&2; \
		exit 2; \
	fi; \
	"$(GRADLE_BIN)" --console=plain -p crawler-host-java run --args='$(HOST_ARGS)'

host-clean:
	rm -rf crawler-host-java/build crawler-host-java/.gradle

verify: verify-host

verify-host: host-build
	@if [ -z "$(VERIFY_CONFIG)" ] || [ -z "$(VERIFY_API)" ]; then \
		echo "usage: make verify-host VERIFY_CONFIG=<config-url> VERIFY_API=csp_Api" >&2; \
		exit 2; \
	fi
	./scripts/verify-host.sh "$(VERIFY_CONFIG)" "$(VERIFY_API)"

clean-verify:
	rm -rf .cache/verify-*

package:
	./scripts/package.sh $(PKG_TARGET)

package-macos:
	./scripts/package.sh macos

package-linux:
	./scripts/package.sh linux

package-windows:
	./scripts/package.sh windows

clean: host-clean clean-verify
	rm -rf .nsh/out
	@command -v "$(CARGO)" >/dev/null 2>&1 && $(CARGO) clean || true

clean-cache:
	rm -rf .cache

distclean: clean clean-cache
