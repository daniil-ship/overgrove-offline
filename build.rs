//! Compiles the shaders and the Windows resources (icon, manifest) ahead of time, so nothing is compiled on the player's PC.
//!
//! Cross-building from a non-Windows host: point `OVERGROVE_CSO_DIR` at a folder holding one
//! `<entry>.cso` per shader entry point (SM 5_0 DXBC, e.g. from FXC), and they are copied in
//! place of calling D3DCompile. The `.res` and the MSVC-only link flags are then skipped, so
//! this only matters to whoever cross-builds; a plain Windows build is unchanged.
use std::{env, fs, path::Path};

const ENTRIES: [&str; 13] = ["vsMain", "vsShadow", "psShadow", "psBlock", "psSkin", "psWater", "psPortal", "psCloud", "psCard", "vsSky", "psSky", "vsBits", "psBits"];

fn main() {
    let out = env::var("OUT_DIR").unwrap();
    println!("cargo:rerun-if-env-changed=OVERGROVE_CSO_DIR");
    println!("cargo:rerun-if-changed=src/shaders/scene.hlsl");
    println!("cargo:rerun-if-changed=assets/overgrove.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let out = Path::new(&out);
    match env::var("OVERGROVE_CSO_DIR") {
        Ok(dir) => {
            for entry in ENTRIES {
                let from = Path::new(&dir).join(format!("{entry}.cso"));
                fs::copy(&from, out.join(format!("{entry}.cso")))
                    .unwrap_or_else(|e| panic!("couldn't copy {} from OVERGROVE_CSO_DIR={dir}: {e}", from.display()));
            }
        }
        Err(_) => compile_shaders(out),
    }
    let target = env::var("TARGET").unwrap_or_default();
    if target.ends_with("windows-msvc") {
        let res = out.join("overgrove.res");
        fs::write(&res, resources(&fs::read("assets/overgrove.ico").unwrap())).unwrap();
        println!("cargo:rustc-link-arg-bins={}", res.display());
        // The libraries named in the exe come from System32 only.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    } else if target.ends_with("windows-gnu") {
        // GNU ld cannot take the .res above, and the window's icon is loaded from the exe's own
        // resources at startup, so compile the same icon and manifest with windres instead.
        let manifest = out.join("overgrove.manifest");
        fs::write(&manifest, MANIFEST).unwrap();
        let ico = env::current_dir().unwrap().join("assets/overgrove.ico");
        let rc = out.join("overgrove.rc");
        let path = |p: &Path| p.to_string_lossy().replace('\\', "/");
        fs::write(&rc, format!("1 ICON \"{}\"\n1 RT_MANIFEST \"{}\"\n", path(&ico), path(&manifest))).unwrap();
        let obj = out.join("overgrove-res.o");
        let windres = ["x86_64-w64-mingw32-windres", "windres"]
            .iter()
            .find(|bin| std::process::Command::new(bin).arg("--version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()))
            .unwrap_or_else(|| panic!("a windows-gnu build needs windres from MinGW-w64 in PATH"));
        let made = std::process::Command::new(windres).arg("-O").arg("coff").arg(&rc).arg("-o").arg(&obj).status();
        assert!(made.is_ok_and(|s| s.success()), "windres couldn't build {} from {}", obj.display(), rc.display());
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    }
}

/// The application manifest: PerMonitorV2 DPI awareness and long paths. Also used for the
/// .res of a Microsoft-linker build, so both toolchains embed the same thing.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo><application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness><longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware></windowsSettings></application></assembly>"#;

/// FXC through D3DCompile, as on a Windows build machine.
#[cfg(windows)]
fn compile_shaders(out: &Path) {
    use windows::{Win32::Graphics::Direct3D::Fxc::*, core::PCSTR};
    let src = fs::read("src/shaders/scene.hlsl").unwrap();
    for entry in ENTRIES {
        let (e, t) = (format!("{entry}\0"), if entry.starts_with("vs") { "vs_5_0\0" } else { "ps_5_0\0" });
        unsafe {
            let (mut code, mut err) = (None, None);
            let r = D3DCompile(src.as_ptr() as _, src.len(), None, None, None, PCSTR(e.as_ptr()), PCSTR(t.as_ptr()), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut err));
            if r.is_err() {
                let e = err.unwrap();
                panic!("{entry}: {}", String::from_utf8_lossy(std::slice::from_raw_parts(e.GetBufferPointer() as *const u8, e.GetBufferSize())));
            }
            let c = code.unwrap();
            fs::write(out.join(format!("{entry}.cso")), std::slice::from_raw_parts(c.GetBufferPointer() as *const u8, c.GetBufferSize())).unwrap();
        }
    }
}

#[cfg(not(windows))]
fn compile_shaders(_out: &Path) {
    panic!("set OVERGROVE_CSO_DIR to a folder of precompiled SM 5_0 .cso files when building off Windows");
}

/// A .res file, written by hand: every icon size, their group, and the manifest.
fn resources(ico: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut entry = |kind: u16, name: u16, data: &[u8]| {
        for v in [data.len() as u32, 32] {
            out.extend(v.to_le_bytes());
        }
        for v in [0xffff, kind, 0xffff, name] {
            out.extend(v.to_le_bytes());
        }
        out.extend([0u8; 4]);
        out.extend(0x1030u16.to_le_bytes());
        out.extend(1033u16.to_le_bytes());
        out.extend([0u8; 8]);
        out.extend(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    entry(0, 0, &[]);
    let n = ico[4] as usize;
    let mut group = ico[..6].to_vec();
    for i in 0..n {
        let d = &ico[6 + i * 16..22 + i * 16];
        let int = |k: usize| u32::from_le_bytes(d[k..k + 4].try_into().unwrap()) as usize;
        entry(3, i as u16 + 1, &ico[int(12)..int(12) + int(8)]);
        group.extend(&d[..12]);
        group.extend((i as u16 + 1).to_le_bytes());
    }
    entry(14, 1, &group);
    entry(16, 1, &version());
    entry(24, 1, MANIFEST.as_bytes());
    out
}

/// What Task Manager and the file's Properties show.
fn version() -> Vec<u8> {
    let v = env::var("CARGO_PKG_VERSION").unwrap();
    let mut n = v.split(['.', '-']).map(|n| n.parse::<u16>().unwrap_or(0)).chain([0; 4]);
    let n: [u16; 4] = std::array::from_fn(|_| n.next().unwrap());
    let mut fixed = Vec::new();
    let (hi, lo) = ((n[0] as u32) << 16 | n[1] as u32, (n[2] as u32) << 16 | n[3] as u32);
    for x in [0xFEEF04BD, 0x10000, hi, lo, hi, lo, 0x3f, 0, 0x40004, 1, 0, 0, 0u32] {
        fixed.extend(x.to_le_bytes());
    }
    let words: Vec<Vec<u8>> = [("CompanyName", "Overgrove"), ("FileDescription", "Overgrove"), ("FileVersion", &v), ("InternalName", "Overgrove"), ("LegalCopyright", "GPL-3.0. Not an official Minecraft product."), ("OriginalFilename", "Overgrove.exe"), ("ProductName", "Overgrove"), ("ProductVersion", &v)]
        .iter()
        .map(|(k, v)| {
            let v: Vec<u8> = v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            block(k, 1, (v.len() / 2) as u16, &v, &[])
        })
        .collect();
    let table = block("040904b0", 1, 0, &[], &words);
    let translation = block("Translation", 0, 4, &[0x09, 0x04, 0xb0, 0x04], &[]);
    block("VS_VERSION_INFO", 0, 52, &fixed, &[block("StringFileInfo", 1, 0, &[], &[table]), block("VarFileInfo", 1, 0, &[], &[translation])])
}
/// One piece of a version resource: sizes, name, value and pieces inside, each starting on a multiple of four.
fn block(name: &str, text: u16, len: u16, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(len.to_le_bytes());
    b.extend(text.to_le_bytes());
    b.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    for part in std::iter::once(value).chain(inside.iter().map(|v| &v[..])) {
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(part);
    }
    let n = (b.len() as u16).to_le_bytes();
    (b[0], b[1]) = (n[0], n[1]);
    b
}
