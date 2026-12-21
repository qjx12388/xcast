use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/text_expander.swift");
    println!("cargo:rerun-if-changed=src/clipboard_watcher.swift");
    println!("cargo:rerun-if-changed=src/window_management.swift");
    println!("cargo:rerun-if-changed=src/space_move.m");
    println!("cargo:rerun-if-changed=src/app_registry.swift");
    println!("cargo:rerun-if-changed=src/native_apple.swift");
    let target = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let expansion_status = Command::new("/usr/bin/swiftc")
        .arg("src/text_expander.swift")
        .arg("-o")
        .arg(target.join("xcast-text-expander"))
        .args([
            "-framework",
            "AppKit",
            "-framework",
            "ApplicationServices",
            "-framework",
            "CoreGraphics",
        ])
        .status()
        .expect("Swift compiler");
    assert!(
        expansion_status.success(),
        "text expander failed to compile"
    );
    let clipboard_status = Command::new("/usr/bin/swiftc")
        .arg("src/clipboard_watcher.swift")
        .arg("-o")
        .arg(target.join("xcast-clipboard-watcher"))
        .args(["-framework", "AppKit"])
        .status()
        .expect("Swift compiler");
    assert!(
        clipboard_status.success(),
        "clipboard watcher failed to compile"
    );
    println!("cargo:rerun-if-changed=src/accessibility.m");
    let ax_object = target.join("accessibility.o");
    assert!(Command::new("/usr/bin/clang")
        .args(["-c", "src/accessibility.m", "-o"])
        .arg(&ax_object)
        .status()
        .expect("Objective-C compiler")
        .success());
    assert!(Command::new("/usr/bin/ar")
        .arg("rcs")
        .arg(target.join("libxcast_ax.a"))
        .arg(&ax_object)
        .status()
        .expect("archiver")
        .success());
    println!("cargo:rustc-link-search=native={}", target.display());
    println!("cargo:rustc-link-lib=static=xcast_ax");
    println!("cargo:rerun-if-changed=src/clipboard_native.m");
    let clipboard_object = target.join("clipboard_native.o");
    assert!(Command::new("/usr/bin/clang")
        .args([
            "-c",
            "-fobjc-arc",
            "-Wall",
            "-Wextra",
            "src/clipboard_native.m",
            "-o",
        ])
        .arg(&clipboard_object)
        .status()
        .expect("Objective-C compiler")
        .success());
    assert!(Command::new("/usr/bin/ar")
        .arg("rcs")
        .arg(target.join("libxcast_clipboard.a"))
        .arg(&clipboard_object)
        .status()
        .expect("archiver")
        .success());
    println!("cargo:rustc-link-lib=static=xcast_clipboard");
    println!("cargo:rerun-if-changed=src/window_guides_native.m");
    let window_guides_object = target.join("window_guides_native.o");
    assert!(Command::new("/usr/bin/clang")
        .args([
            "-c",
            "-fobjc-arc",
            "-Wall",
            "-Wextra",
            "-Werror=overriding-method-mismatch",
            "src/window_guides_native.m",
            "-o",
        ])
        .arg(&window_guides_object)
        .status()
        .expect("Objective-C compiler")
        .success());
    assert!(Command::new("/usr/bin/ar")
        .arg("rcs")
        .arg(target.join("libxcast_window_guides.a"))
        .arg(&window_guides_object)
        .status()
        .expect("archiver")
        .success());
    println!("cargo:rustc-link-lib=static=xcast_window_guides");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=ApplicationServices");
    println!("cargo:rustc-link-lib=framework=CoreGraphics");
    println!("cargo:rustc-link-lib=framework=Carbon");
    let space_object = target.join("space_move.o");
    let space_status = Command::new("/usr/bin/clang")
        .args(["-c", "src/space_move.m", "-o"])
        .arg(&space_object)
        .status()
        .expect("Objective-C compiler");
    assert!(space_status.success(), "Space helper failed to compile");
    let status = Command::new("/usr/bin/swiftc")
        .arg("src/window_management.swift")
        .arg(&space_object)
        .arg("-o")
        .arg(target.join("xcast-window-management"))
        .args([
            "-framework",
            "AppKit",
            "-framework",
            "ApplicationServices",
            "-framework",
            "CoreGraphics",
        ])
        .status()
        .expect("Swift compiler");
    assert!(
        status.success(),
        "window management helper failed to compile"
    );
    let registry_status = Command::new("/usr/bin/swiftc")
        .arg("src/app_registry.swift")
        .arg("-o")
        .arg(target.join("xcast-app-registry"))
        .status()
        .expect("Swift compiler");
    assert!(
        registry_status.success(),
        "application registry helper failed to compile"
    );
    let native_apple_status = Command::new("/usr/bin/swiftc")
        .arg("src/native_apple.swift")
        .arg("-o")
        .arg(target.join("xcast-native-apple"))
        .args([
            "-framework",
            "AppKit",
            "-framework",
            "EventKit",
            "-framework",
            "Contacts",
            "-framework",
            "Vision",
            "-framework",
            "AVFoundation",
            "-framework",
            "PDFKit",
            "-framework",
            "Speech",
            "-framework",
            "ApplicationServices",
            "-framework",
            "CoreAudio",
            "-framework",
            "CoreServices",
        ])
        .status()
        .expect("Swift compiler");
    assert!(
        native_apple_status.success(),
        "native Apple helper failed to compile"
    );
}
