fn main() {
    tauri_build::build();

    #[cfg(target_os = "macos")]
    {
        let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
        if target_os == "macos" {
            println!("cargo:rerun-if-changed=src/audio/macos_tap.m");
            cc::Build::new()
                .file("src/audio/macos_tap.m")
                .flag("-fobjc-arc")
                .flag("-Wno-deprecated-declarations")
                .flag("-mmacosx-version-min=13.0")
                .compile("macos_tap");

            println!("cargo:rustc-link-lib=framework=CoreAudio");
            println!("cargo:rustc-link-lib=framework=AudioToolbox");
            println!("cargo:rustc-link-lib=framework=Foundation");
            println!("cargo:rustc-link-lib=framework=CoreMedia");
            println!("cargo:rustc-link-lib=framework=AppKit");
            println!("cargo:rustc-link-arg=-Wl,-weak_framework,ScreenCaptureKit");

            // Rust links with -nodefaultlibs, so Objective-C @available(...) needs clang's
            // compiler-rt helper (___isPlatformVersionAtLeast) from libclang_rt.osx.a.
            if let Ok(output) = std::process::Command::new("clang")
                .arg("--print-runtime-dir")
                .output()
            {
                if output.status.success() {
                    let dir = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !dir.is_empty() && std::path::Path::new(&dir).join("libclang_rt.osx.a").exists() {
                        println!("cargo:rustc-link-search=native={dir}");
                        println!("cargo:rustc-link-lib=static=clang_rt.osx");
                    }
                }
            }
        }
    }
}
