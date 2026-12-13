//! What `astarot-app.exe` itself says on Windows: its icon, its version information and whether
//! it opens a console. Read from the built file, as Explorer and Windows' prompts read them.
#![cfg(windows)]

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use serde_json::Value;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::System::LibraryLoader::{
    FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW, LoadResource,
    LockResource, SizeofResource,
};

const EXECUTABLE: &str = env!("CARGO_BIN_EXE_astarot-app");
/// `IMAGE_SUBSYSTEM_WINDOWS_GUI` and `IMAGE_SUBSYSTEM_WINDOWS_CUI`.
const SUBSYSTEM_GUI: u16 = 2;
const SUBSYSTEM_CONSOLE: u16 = 3;
/// `RT_GROUP_ICON` and `IDI_APPLICATION`, as resource numbers.
const RT_GROUP_ICON: usize = 14;
const IDI_APPLICATION: usize = 32512;
/// `RT_MANIFEST` and `CREATEPROCESS_MANIFEST_RESOURCE_ID`: where Windows reads a program's own
/// manifest when it starts it.
const RT_MANIFEST: usize = 24;
const MANIFEST_ID: usize = 1;

fn wide(text: &str) -> Vec<u16> {
    Path::new(text).as_os_str().encode_wide().chain(Some(0)).collect()
}

/// The executable's version block, as `GetFileVersionInfoW` returns it.
fn version_block() -> Vec<u8> {
    let path = wide(EXECUTABLE);
    // SAFETY: `path` is NUL-terminated and the buffer is as large as the size the API reported.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
        assert!(size > 0, "{EXECUTABLE} has no version information");
        let mut block = vec![0u8; size as usize];
        assert_ne!(GetFileVersionInfoW(path.as_ptr(), 0, size, block.as_mut_ptr().cast()), 0);
        block
    }
}

/// One string of the language-neutral Unicode block, the one the Tauri app's executable has.
fn version_string(block: &[u8], name: &str) -> Option<String> {
    let query = wide(&format!("\\StringFileInfo\\000004b0\\{name}"));
    let mut text: *mut c_void = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `block` came from `GetFileVersionInfoW`; on success `text` points into it at
    // `length` UTF-16 units, the terminating NUL included.
    unsafe {
        if VerQueryValueW(block.as_ptr().cast(), query.as_ptr(), &mut text, &mut length) == 0 || length == 0 {
            return None;
        }
        let units = std::slice::from_raw_parts(text.cast::<u16>(), length as usize);
        Some(String::from_utf16_lossy(units).trim_end_matches('\0').to_string())
    }
}

/// The PE header's subsystem: what decides whether Windows opens a console for the program.
fn subsystem() -> u16 {
    let image = std::fs::read(EXECUTABLE).expect("read the executable");
    let header = u32::from_le_bytes(image[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&image[header..header + 4], b"PE\0\0");
    // 4 bytes of signature, 20 of the file header, then the optional header: its subsystem is
    // 68 bytes in, for 32-bit and 64-bit images alike.
    let at = header + 4 + 20 + 68;
    u16::from_le_bytes(image[at..at + 2].try_into().unwrap())
}

#[test]
fn the_executable_names_itself_as_the_installer_does() {
    let conf: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../distribution/product.json"))
            .expect("read product.json"),
    )
    .expect("product.json is JSON");
    let product = conf["productName"].as_str().expect("productName");
    let block = version_block();

    assert_eq!(version_string(&block, "ProductName").as_deref(), Some(product));
    // Windows' microphone and firewall questions show this as the program's name.
    assert_eq!(version_string(&block, "FileDescription").as_deref(), Some(product));
    assert_eq!(version_string(&block, "CompanyName").as_deref(), conf["bundle"]["publisher"].as_str());
    // Character for character: an apostrophe must not gain a backslash on the way in.
    assert_eq!(version_string(&block, "LegalCopyright").as_deref(), conf["bundle"]["copyright"].as_str());
}

#[test]
fn the_executable_carries_the_package_version() {
    let block = version_block();
    let version = env!("CARGO_PKG_VERSION");

    assert_eq!(version_string(&block, "ProductVersion").as_deref(), Some(version));
    assert_eq!(version_string(&block, "FileVersion").as_deref(), Some(version));
    // The same version tools/update_version.py writes to every file from package.json.
    let package: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../package.json")).expect("read package.json"),
    )
    .expect("package.json is JSON");
    assert_eq!(package["version"].as_str(), Some(version));
}

#[test]
fn the_executable_has_the_application_icon() {
    let path = wide(EXECUTABLE);
    // SAFETY: the file is opened as data only, nothing in it runs, and the handle is freed.
    unsafe {
        let module = LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
        );
        assert!(!module.is_null(), "{EXECUTABLE} could not be opened as a resource file");
        // An integer resource name or type is passed as a pointer whose value is the number.
        let icon = FindResourceW(module, IDI_APPLICATION as *const u16, RT_GROUP_ICON as *const u16);
        FreeLibrary(module);
        assert!(!icon.is_null(), "no icon group {IDI_APPLICATION} in {EXECUTABLE}");
    }
}

#[test]
fn a_release_build_opens_no_console_and_a_debug_build_keeps_one() {
    // A debug build keeps its console so that `eprintln!` and a panic's message can be read.
    let expected = if cfg!(debug_assertions) { SUBSYSTEM_CONSOLE } else { SUBSYSTEM_GUI };
    assert_eq!(subsystem(), expected);
}

/// The manifest embedded in the executable, as text.
fn embedded_manifest() -> String {
    let path = wide(EXECUTABLE);
    // SAFETY: the file is opened as data only; the bytes are copied out before it is freed.
    unsafe {
        let module = LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
        );
        assert!(!module.is_null(), "{EXECUTABLE} could not be opened as a resource file");
        let found = FindResourceW(module, MANIFEST_ID as *const u16, RT_MANIFEST as *const u16);
        assert!(!found.is_null(), "no application manifest in {EXECUTABLE}");
        let size = SizeofResource(module, found) as usize;
        let data = LockResource(LoadResource(module, found)).cast::<u8>();
        assert!(!data.is_null() && size > 0, "the manifest resource is empty");
        let manifest = String::from_utf8_lossy(std::slice::from_raw_parts(data, size)).into_owned();
        FreeLibrary(module);
        manifest
    }
}

#[test]
fn the_executable_tells_windows_how_to_run_it() {
    let manifest = embedded_manifest();
    // The file in the repository, whole: nothing is added or lost on the way in.
    let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/astarot-app.manifest"))
        .expect("read astarot-app.manifest");
    assert_eq!(manifest.replace("\r\n", "\n").trim(), source.replace("\r\n", "\n").trim());

    // What it declares, each a line a reader can find.
    assert!(manifest.contains(r#"name="Microsoft.Windows.Common-Controls""#), "as the Tauri app's executable");
    assert!(manifest.contains(r#"version="6.0.0.0""#));
    assert!(manifest.contains("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"), "Windows 10 and 11");
    assert!(manifest.contains(">PerMonitorV2</dpiAwareness>"), "what winit asks for at run time");
    assert!(manifest.contains(r#"level="asInvoker""#), "never administrator rights");
    // Left out on purpose: they change how file names are handled.
    assert!(!manifest.contains("<longPathAware") && !manifest.contains("<activeCodePage"));
}
