#!/usr/bin/env python3
"""Copy non-system dylibs of a macOS app bundle beside it and rewrite references.

Homebrew libmpv and its dependencies live under /opt/homebrew (or /usr/local);
rewriting them to @loader_path/@rpath lets the packaged .app run on a Mac that
does not have mpv installed.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path


def otool_deps(binary: Path) -> list[str]:
    out = subprocess.check_output(["otool", "-L", str(binary)], text=True)
    deps: list[str] = []
    for line in out.splitlines()[1:]:
        line = line.strip()
        if not line:
            continue
        dep = line.split(" (", 1)[0]
        if dep:
            deps.append(dep)
    return deps


def is_system(dep: str) -> bool:
    return (
        dep.startswith("/usr/lib/")
        or dep.startswith("/System/Library/")
        or dep.startswith("/Library/Apple/")
    )


def resolve_dep(dep: str, owner: Path) -> Path:
    if dep.startswith("@loader_path/"):
        return (owner.parent / dep[len("@loader_path/") :]).resolve()
    if dep.startswith("@executable_path/"):
        return (owner.parent / dep[len("@executable_path/") :]).resolve()
    if dep.startswith("@rpath/"):
        # Bundled copies resolve via @loader_path; resolve against the original
        # sibling if this is from a pre-existing bundle.
        candidate = owner.parent / dep[len("@rpath/") :]
        if candidate.exists():
            return candidate.resolve()
    return Path(dep).resolve()


def copy_license(original: Path, bundle_name: str, licenses: Path) -> None:
    """Copy Homebrew formula license files associated with a bundled dylib."""
    parts = original.parts
    try:
        cellar = parts.index("Cellar")
    except ValueError:
        return
    if len(parts) < cellar + 4:
        return
    formula_root = Path(*parts[: cellar + 3])
    if not formula_root.is_dir():
        return
    for pattern in ("COPYING*", "LICENSE*", "license*"):
        for license_file in formula_root.glob(pattern):
            if license_file.is_file():
                target = licenses / f"{bundle_name}-{license_file.name}"
                if not target.exists():
                    shutil.copy2(license_file, target)


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: bundle_macos_dylibs.py <app-bundle>", file=sys.stderr)
        return 2
    app = Path(sys.argv[1]).resolve()
    exe = app / "Contents" / "MacOS" / "YoungTVBox"
    dest = app / "Contents" / "Resources" / "lib"
    licenses = app / "Contents" / "Resources" / "licenses"
    if not exe.is_file():
        print(f"executable missing: {exe}", file=sys.stderr)
        return 2
    dest.mkdir(parents=True, exist_ok=True)
    licenses.mkdir(parents=True, exist_ok=True)

    original_for: dict[str, Path] = {}
    bundle_name: dict[str, str] = {}

    # Discover the dependency closure from the executable.
    pending: list[Path] = [exe]
    seen_originals: set[Path] = set()
    while pending:
        owner = pending.pop(0)
        if owner in seen_originals:
            continue
        seen_originals.add(owner)
        for dep in otool_deps(owner):
            if is_system(dep):
                continue
            if dep.startswith("@rpath/") and owner == exe:
                # A pre-existing bundle may already point at Resources/lib.
                candidate = (app / "Contents" / "Resources" / "lib" / dep[len("@rpath/") :]).resolve()
                if candidate.is_file():
                    bundle_name[dep] = candidate.name
                    original_for.setdefault(candidate.name, candidate)
                    continue
            resolved = resolve_dep(dep, owner)
            if not resolved.is_file():
                print(f"warning: missing dylib {dep} (from {owner})", file=sys.stderr)
                continue
            name = resolved.name
            original_for[name] = resolved
            bundle_name[dep] = name
            if resolved not in pending and resolved not in seen_originals:
                pending.append(resolved)

    # Copy all discovered dylibs, using their real file names (following symlinks).
    for name, original in sorted(original_for.items()):
        target = dest / name
        if not target.exists() or target.stat().st_size != original.stat().st_size:
            shutil.copy2(original, target)
            target.chmod(0o755)
        copy_license(original, name, licenses)

    def rewrite(binary: Path, is_executable: bool) -> None:
        deps = otool_deps(binary)
        for dep in deps:
            if is_system(dep):
                continue
            name = bundle_name.get(dep)
            if name is None:
                resolved = resolve_dep(dep, binary)
                name = original_for.get(resolved.name, resolved.name)
            target = f"@rpath/{name}" if is_executable else f"@loader_path/{name}"
            if dep != target:
                subprocess.run(
                    ["install_name_tool", "-change", dep, target, str(binary)],
                    check=False,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
        if not is_executable:
            subprocess.run(
                ["install_name_tool", "-id", f"@loader_path/{binary.name}", str(binary)],
                check=False,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )

    rewrite(exe, True)
    rpaths = subprocess.check_output(["otool", "-l", str(exe)], text=True)
    if "@executable_path/../Resources/lib" not in rpaths:
        subprocess.run(
            ["install_name_tool", "-add_rpath", "@executable_path/../Resources/lib", str(exe)],
            check=False,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    for dylib in sorted(dest.glob("*.dylib")):
        rewrite(dylib, False)
    print(f"bundled {len(list(dest.glob('*.dylib')))} dylibs into {dest}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
