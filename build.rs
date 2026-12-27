// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "haiku" {
        println!("cargo:rerun-if-changed=cpp/shortcut_installer.cpp");
        println!("cargo:rerun-if-changed=cpp/bfs_query_shim.cpp");
        println!("cargo:rerun-if-changed=cpp/haiku_desktop_bridge.cpp");
        println!("cargo:rerun-if-env-changed=HAIKU_SYSROOT");
        println!("cargo:rerun-if-env-changed=RENKU_CROSS_TOOLS");
        println!("cargo:rerun-if-env-changed=CARGO_ENCODED_RUSTFLAGS");
        let sysroot = std::env::var("HAIKU_SYSROOT")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                std::env::var("RENKU_CROSS_TOOLS")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .map(|r| format!("{r}/sysroot"))
            })
            .or_else(|| {
                let flags = std::env::var("CARGO_ENCODED_RUSTFLAGS").ok()?;
                flags.split('\x1f').find_map(|p| {
                    p.strip_prefix("link-arg=--sysroot=")
                        .or_else(|| p.strip_prefix("--sysroot="))
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
            })
            .or_else(|| {
                for var in ["CARGO_MANIFEST_DIR", "OUT_DIR"] {
                    if let Ok(base) = std::env::var(var) {
                        for anc in std::path::Path::new(&base).ancestors() {
                            let cand =
                                anc.join("haiku-nvmm/generated.x86_64/cross-tools-x86_64/sysroot");
                            if cand.is_dir() {
                                return Some(cand.to_string_lossy().into_owned());
                            }
                        }
                    }
                }
                None
            })
            .expect("set HAIKU_SYSROOT or RENKU_CROSS_TOOLS when targeting Haiku");
        let inc = format!("{}/boot/system/develop/headers", sysroot);
        let inc_os = format!("{}/os", inc);
        cc::Build::new()
            .cpp(true)
            .file("cpp/shortcut_installer.cpp")
            .file("cpp/bfs_query_shim.cpp")
            .file("cpp/haiku_desktop_bridge.cpp")
            .include(&inc)
            .include(&inc_os)
            .include(format!("{}/app", inc_os))
            .include(format!("{}/interface", inc_os))
            .include(format!("{}/storage", inc_os))
            .include(format!("{}/support", inc_os))
            .flag("-std=c++17")
            .flag("-fno-exceptions")
            .flag("-Wall")
            .flag("-Wextra")
            .compile("renku_shortcut_installer");
        println!("cargo:rustc-link-lib=be");
    }
}
