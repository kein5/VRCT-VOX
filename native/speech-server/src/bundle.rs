//! The integrity check of the fixed speech.cpp package resource. No PATH lookup.
//!
//! A folder that fails the check says why, as a cause for the diagnostic log (#1796): which folder
//! of the app's it is, which file of it failed and how, with the OS's error number when a file
//! could not be read. Never a path or what a file holds.

use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use astarot_error_codes::DiagnosticCause;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::cause::{BUNDLE, BUNDLE_FOLDERS};
use crate::Code;

/// The release the bundle has to be.
pub const VERSION: &str = "0.18.0";

/// SHA-256 of the executable of each variant, as in tools/speechcpp-bundle-artifacts.json.
pub const HASHES: [(&str, &str); 3] = [
    ("linux-x64-cpu", "f34a646b1d19173ad742658250bd6406ab194cb1b8a57695efa14d04b7cb8308"),
    ("linux-x64-vulkan", "1dd93fda889db4759e526c2bb81b411e7cbd9a9b5ff7ccc627e806271eaf7b3e"),
    ("windows-x64-vulkan", "edb20cde1f6a3a80718af0cc8acfe4591a97d50e27fdb8b0e91dc4264bdb8623"),
];

pub const EXECUTABLE: &str = if cfg!(windows) { "speech.exe" } else { "speech" };

/// The pinned (variant, SHA-256) pairs a bundle is checked against: [`HASHES`], or in tests
/// the hash of a stand-in executable.
pub type Pins = std::sync::Arc<[(String, String)]>;

/// [`HASHES`] as [`Pins`].
pub fn pinned() -> Pins {
    HASHES.iter().map(|(variant, hash)| ((*variant).to_owned(), (*hash).to_owned())).collect()
}

/// What a bundle's executable computes on, from the end of its variant's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    /// `linux-x64-cpu`: the CPU only. It needs no Vulkan loader.
    Cpu,
    /// `linux-x64-vulkan`, `windows-x64-vulkan`: Vulkan GPUs and the CPU. The executable loads
    /// the Vulkan loader (`libvulkan.so.1`, `vulkan-1.dll`) when it starts.
    Vulkan,
}

impl Build {
    pub fn name(self) -> &'static str {
        match self {
            Build::Cpu => "cpu",
            Build::Vulkan => "vulkan",
        }
    }

    fn of_variant(variant: &str) -> Option<Build> {
        if variant.ends_with("-cpu") {
            Some(Build::Cpu)
        } else if variant.ends_with("-vulkan") {
            Some(Build::Vulkan)
        } else {
            None
        }
    }
}

#[cfg(unix)]
fn executable(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_metadata: &std::fs::Metadata) -> bool {
    true
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The SHA-256 of a file in lowercase hex, as the pins hold it; None when it cannot be read.
pub fn file_sha256(path: &Path) -> Option<String> {
    sha256(path).ok()
}

fn sha256(path: &Path) -> std::io::Result<String> {
    let mut digest = Sha256::new();
    let mut source = File::open(path)?;
    let mut block = vec![0u8; 1024 * 1024];
    loop {
        let read = source.read(&mut block)?;
        if read == 0 {
            break;
        }
        digest.update(&block[..read]);
    }
    Ok(hex(&digest.finalize()))
}

/// The executable in `bundle` (the app's `build/speechcpp`), once its release, variant
/// and SHA-256 match the pinned ones.
pub fn bundled_binary(bundle: &Path) -> Result<PathBuf, Code> {
    checked_bundle(bundle, &pinned()).map(|(binary, _)| binary).map_err(|_| Code::SpeechBundleMissingOrInvalid)
}

/// The origin a cause names `bundle` by: the folder of the app's it is ([`BUNDLE_FOLDERS`]), or
/// [`BUNDLE`] for a folder of another name.
pub fn origin(bundle: &Path) -> &'static str {
    let name = bundle.file_name().and_then(OsStr::to_str);
    BUNDLE_FOLDERS.iter().find(|(folder, _)| name == Some(*folder)).map_or(BUNDLE, |(_, origin)| origin)
}

/// The executable in `bundle` and what it computes on, once its release, variant and SHA-256
/// match one of `pins`; otherwise why not, at the folder's [`origin`].
///
/// The checks run in this order, and the first that fails is the reason: the folder, then
/// `bundle.json` (a regular file of at most 64 KiB, JSON of schema 1 with a version and a
/// variant), its version ([`VERSION`]) and its variant (a build this app knows, with a pin), then
/// the executable (a regular file that may run) and its SHA-256.
pub fn checked_bundle(bundle: &Path, pins: &[(String, String)]) -> Result<(PathBuf, Build), DiagnosticCause> {
    let origin = origin(bundle);
    let refused = |reason| DiagnosticCause::new(origin, reason);
    // lstat: neither the folder nor a file in it may be a link out of the bundle.
    let folder = bundle.symlink_metadata().map_err(io(origin, "folder_missing", "folder_unreadable"))?;
    if folder.file_type().is_symlink() {
        return Err(refused("folder_is_link"));
    }

    let meta = bundle.join("bundle.json");
    let meta_stat = meta.symlink_metadata().map_err(io(origin, "bundle_json_missing", "bundle_json_unreadable"))?;
    regular(&meta_stat, origin, "bundle_json_is_link", "bundle_json_not_file")?;
    if meta_stat.len() > 65536 {
        return Err(refused("bundle_json_invalid"));
    }
    let text = std::fs::read(&meta).map_err(io(origin, "bundle_json_missing", "bundle_json_unreadable"))?;
    let data: Value = serde_json::from_slice(&text).map_err(|_| refused("bundle_json_invalid"))?;
    let text_of = |key| data.get(key).and_then(Value::as_str);
    let (Some(1), Some(version), Some(variant)) =
        (data.get("schema").and_then(Value::as_u64), text_of("version"), text_of("variant"))
    else {
        return Err(refused("bundle_json_invalid"));
    };
    if version != VERSION {
        return Err(refused("version_mismatch"));
    }
    let build = Build::of_variant(variant).ok_or_else(|| refused("variant_unknown"))?;
    let (_, expected) = pins.iter().find(|(name, _)| name == variant).ok_or_else(|| refused("variant_unknown"))?;

    let binary = bundle.join(EXECUTABLE);
    let binary_stat = binary.symlink_metadata().map_err(io(origin, "executable_missing", "executable_unreadable"))?;
    regular(&binary_stat, origin, "executable_is_link", "executable_not_file")?;
    if !executable(&binary_stat) {
        return Err(refused("executable_not_runnable"));
    }
    if &sha256(&binary).map_err(io(origin, "executable_missing", "executable_unreadable"))? != expected {
        return Err(refused("hash_mismatch"));
    }
    let binary = std::fs::canonicalize(&binary).map_err(io(origin, "executable_missing", "executable_unreadable"))?;
    Ok((binary, build))
}

/// Why an I/O call on the folder or a file in it failed: `missing` when the OS says it is not
/// there, `unreadable` otherwise, with the OS's number either way.
fn io(
    origin: &'static str,
    missing: &'static str,
    unreadable: &'static str,
) -> impl Fn(std::io::Error) -> DiagnosticCause {
    move |error| {
        DiagnosticCause::io(origin, if error.kind() == ErrorKind::NotFound { missing } else { unreadable }, &error)
    }
}

/// Whether `stat`, of an lstat, is a regular file; a link is refused as `link`, and anything else
/// as `other`.
fn regular(
    stat: &Metadata,
    origin: &'static str,
    link: &'static str,
    other: &'static str,
) -> Result<(), DiagnosticCause> {
    if stat.file_type().is_symlink() {
        Err(DiagnosticCause::new(origin, link))
    } else if !stat.is_file() {
        Err(DiagnosticCause::new(origin, other))
    } else {
        Ok(())
    }
}
