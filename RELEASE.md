# Releasing Overgrove

Overgrove is a Windows-only Rust launcher. This document describes how to build
the `Overgrove.exe` binaries for a release and how to publish them.

## Before you start

- **Rust stable** that supports **edition 2024** — at least **1.85**.
  Check with `rustc --version`.
- A Windows machine (the builds produce Windows executables).
- The release must be tagged in git (`vX.Y.Z`) and the version in `Cargo.toml`
  must match the tag — the updater and the build both read `CARGO_PKG_VERSION`.

## The executable name

The release binary must be called **`Overgrove.exe`**. Overgrove's own updater
looks for exactly that name, so after building, copy or rename the produced
`overgrove.exe` to `Overgrove.exe` before publishing.

## Build with MSVC (recommended)

This is the same target the CI uses and the one that produces a self-contained
executable (static CRT, no dependency on the Visual C++ runtime).

1. Install the **Visual Studio Build Tools** (or Visual Studio) with the
   **"Desktop development with C++"** workload. This provides `link.exe` and
   the Windows SDK.
2. Make sure Rust is installed: `rustup install stable`.
3. From the project root:

```powershell
cargo build --release --locked
```

4. Copy the result:

```powershell
Copy-Item target\x86_64-pc-windows-msvc\release\overgrove.exe Overgrove.exe
```

The MSVC target is already the default in `.cargo/config.toml`, and it sets
`+crt-static`, so no extra flags are needed.

## Build with MinGW / GNU

Use this if you do not have the MSVC toolchain. It needs `windres` from
MinGW-w64 on the `PATH` (the build script looks for it and fails without it).

1. Install **MinGW-w64** — for example via MSYS2:

```powershell
pacman -S mingw-w64-x86_64-toolchain
```

   Add `mingw64\bin` to your `PATH` and confirm `windres` runs.
2. Add the GNU target:

```powershell
rustup target add x86_64-pc-windows-gnu
```

3. Build with the target set explicitly:

```powershell
cargo build --release --locked --target x86_64-pc-windows-gnu
```

4. Copy the result:

```powershell
Copy-Item target\x86_64-pc-windows-gnu\release\overgrove.exe Overgrove.exe
```

The GNU build links against the MinGW runtime, so ship it alongside the MinGW
runtime files if you distribute it standalone.

## Environment variables

These are optional; the build works without them.

- `OVERGROVE_MICROSOFT_APP` — the Microsoft application ID, baked into the
  binary so Discord/Microsoft integrations know the app. CI passes it from a
  repository secret. Leave it unset for a plain build.

## Publishing a release

1. Bump the version in `Cargo.toml` and add a section to `NEWS.md`.
2. Commit and tag:

```powershell
git add -A
git commit -m "Release vX.Y.Z"
git tag -a vX.Y.Z -m "Overgrove vX.Y.Z"
git push origin main
git push origin vX.Y.Z
```

3. Upload the built `Overgrove.exe` to the release. Two options:

   **a. Let GitHub Actions do it.** Pushing a tag that matches `v*` triggers
   `.github/workflows/build.yml`, which builds on `windows-latest`, uploads the
   artifact and creates the release with `NEWS.md` as the notes. This requires
   GitHub Actions to be enabled on the repository.

   **b. Do it manually.** Create the release and attach the binary:

```powershell
gh release create vX.Y.Z Overgrove.exe --title "Overgrove vX.Y.Z" --notes-file NEWS.md
```

## Checklist

- [ ] `Cargo.toml` version matches the tag `vX.Y.Z`.
- [ ] `NEWS.md` has a section for the new version.
- [ ] `Overgrove.exe` built (MSVC or MinGW) and renamed correctly.
- [ ] `Overgrove.exe` runs and the launcher opens.
- [ ] Release published with the binary and the notes.
