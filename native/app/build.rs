//! Gives `astarot-app.exe` its icon, its version information and its application manifest on
//! Windows.
//!
//! Explorer, the taskbar's jump list and Windows' own questions (the microphone and firewall
//! prompts name a program by its `FileDescription`) read these from the executable, not from the
//! running window. Other targets build nothing here.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    windows::embed_resources();
}

#[cfg(windows)]
mod windows {
    use std::env;
    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};

    /// The same file the Tauri app's icon is made from (`tools/astarot_app_assets.py`).
    const ICON: &str = "../../docs/brand/astarot/app-icon.ico";
    /// `IDI_APPLICATION`'s number, as the Tauri app's icon has: what asks an executable for its
    /// default icon finds it there.
    const ICON_ID: u16 = 32512;
    /// The application manifest: what the program tells Windows about itself before it runs.
    const MANIFEST: &str = "astarot-app.manifest";
    /// `RT_MANIFEST`, and the number under which Windows reads an executable's own manifest
    /// (`CREATEPROCESS_MANIFEST_RESOURCE_ID`).
    const RT_MANIFEST: u16 = 24;
    const MANIFEST_ID: u16 = 1;
    /// What the Tauri app's executable says (`productName`, `bundle.publisher` and
    /// `bundle.copyright` in `distribution/product.json`); `tests/windows_executable.rs` keeps
    /// them equal.
    const STRINGS: [(&str, &str); 4] = [
        ("ProductName", "ASTAROT"),
        ("FileDescription", "ASTAROT"),
        ("CompanyName", "kein5"),
        ("LegalCopyright", "Copyright (c) 2023 misyaguziya, Copyright (c) 2026 kein5 (VRCT-VOX changes)"),
    ];

    pub fn embed_resources() {
        // A build script is built for the host: say nothing when the target is another system.
        if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
            return;
        }
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
        let icon = manifest_dir.join(ICON);
        println!("cargo:rerun-if-changed={}", icon.display());
        assert!(icon.is_file(), "the application icon is missing: {}", icon.display());

        let manifest = manifest_dir.join(MANIFEST);
        println!("cargo:rerun-if-changed={}", manifest.display());
        assert!(manifest.is_file(), "the application manifest is missing: {}", manifest.display());

        let version = env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
        let numbers = ["MAJOR", "MINOR", "PATCH"].map(|part| {
            env::var(format!("CARGO_PKG_VERSION_{part}"))
                .ok()
                .and_then(|number| number.parse::<u16>().ok())
                .unwrap_or_else(|| panic!("the version's {part} part must fit a Windows version number"))
        });
        let script = resource_script(&icon, &manifest, &version, numbers);
        let path = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("astarot-app.rc");
        std::fs::write(&path, script).expect("write the resource script");
        // The executable only: the tests and the library need neither an icon nor a version.
        embed_resource::compile(&path, embed_resource::NONE)
            .manifest_required()
            .expect("compile the Windows resources (rc.exe, llvm-rc or windres)");
    }

    /// The resource script: one icon and one language-neutral version block, in UTF-8.
    fn resource_script(icon: &Path, manifest: &Path, version: &str, [major, minor, patch]: [u16; 3]) -> String {
        let file = |path: &Path| quoted(&path.display().to_string().replace('\\', "/"));
        let mut script = String::from("#pragma code_page(65001)\n");
        writeln!(script, "{ICON_ID} ICON \"{}\"", file(icon)).unwrap();
        writeln!(script, "{MANIFEST_ID} {RT_MANIFEST} \"{}\"", file(manifest)).unwrap();
        writeln!(script, "1 VERSIONINFO").unwrap();
        writeln!(script, "FILEVERSION {major},{minor},{patch},0").unwrap();
        writeln!(script, "PRODUCTVERSION {major},{minor},{patch},0").unwrap();
        // VS_FFI_FILEFLAGSMASK, no flags, VOS_NT_WINDOWS32, VFT_APP.
        script.push_str("FILEFLAGSMASK 0x3fL\nFILEFLAGS 0x0L\nFILEOS 0x40004L\nFILETYPE 0x1L\nFILESUBTYPE 0x0L\n");
        // 0000 = language neutral, 04b0 = Unicode: the block the Tauri app's executable has.
        script.push_str("BEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"000004b0\"\nBEGIN\n");
        for (name, value) in STRINGS {
            writeln!(script, "VALUE \"{name}\", \"{}\"", quoted(value)).unwrap();
        }
        // The whole version, a pre-release's suffix too (0.9.0-beta.1); the numbers above cannot hold it.
        for name in ["FileVersion", "ProductVersion"] {
            writeln!(script, "VALUE \"{name}\", \"{}\"", quoted(version)).unwrap();
        }
        script.push_str("END\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x0, 0x4b0\nEND\nEND\n");
        script
    }

    /// `text` inside a resource script's quotes: a quote is doubled and a backslash escaped.
    /// Nothing else is: an apostrophe written `\'` keeps its backslash in the executable.
    fn quoted(text: &str) -> String {
        text.replace('\\', "\\\\").replace('"', "\"\"")
    }
}
