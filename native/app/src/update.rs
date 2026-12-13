//! Checks whether a newer version of the app is out, fetches it, and installs it.
//!
//! The same rules as the Tauri shell's updater (`src-tauri/src/app_update.rs`, issue #330):
//!
//! - Only copies the user installed themselves from the official downloads look for updates:
//!   the Windows installer and ZIP, the Linux AppImage and tar.gz. A deb or rpm install, marked
//!   by the `package-manager` file beside the binary, never checks: its package manager owns the
//!   files. A development build never checks either.
//! - The stable channel reads `latest.json` for the latest stable release. The beta channel
//!   reads it for the newest release of either kind. Without a recognized channel, this updater
//!   uses beta for any prerelease and stable otherwise.
//!   Both come from the project's update address, which forwards to the release's file on
//!   GitHub. Nothing else is followed: every redirect is checked against a fixed list of hosts.
//!
//! - Both requests go through the system's proxy where one is set (the environment variables,
//!   or else the Windows Internet Settings), as the user's browser does.
//!
//! It finds out, tells, and, when asked, fetches the new version's file and verifies its
//! signature ([`fetch_and_verify`]):
//!
//! - The file comes from the project's own release downloads on GitHub, and from nowhere else.
//! - It is checked against the project's minisign key: the key's ID, the signature over the
//!   file, the signature over the trusted comment, and that the comment names the version that
//!   was announced.
//! - A file whose signature holds is kept in the updater's folder under its own name. Until
//!   then it has another name, and after a stop or a failure nothing of it is left.
//!
//! When asked again, it installs the file it verified ([`AppUpdater::install_fetched`]), checking the
//! signature once more over the very bytes it puts in place, and the app restarts:
//!
//! - The Windows installer is copied to a folder of its own in `%TEMP%`. Once the app has ended
//!   and its core has stopped, it is checked once more and runs with the arguments the shipping
//!   updater gives it (`/P /UPDATE /R /ARGS …`, [`installer_parameters`]): it replaces the app and
//!   starts it again.
//! - A writable AppImage is replaced in one rename, as the Tauri shell does (`replace_appimage`
//!   of `src-tauri/src/app_update.rs`), and the app starts the new file.
//! - The tar.gz, which only this app installs, is unpacked beside the app's folder. Once the app
//!   has ended, the new folder and the old one trade places in one step of the system
//!   (`renameat2` with `RENAME_EXCHANGE`), and the app starts the new version. A folder that
//!   cannot be written, that holds the user's settings or data, or whose drive cannot trade two
//!   folders so, is not replaced: the install fails and says so.
//!
//! The file an install takes is this app's own: the Tauri shell's files are under the same
//! `latest.json`, and an install of one would put the other app in this one's place. Each kind
//! of copy installs from an entry only this app reads ([`InstallKind::own_target`]); a release
//! that has none for it is offered, and its release page says where to get it.
//!
//! What an install left half done (a stop, a failure) goes at the next start ([`AppUpdater::clean_up`]).
//! The Microsoft Store package is not handled.
//!
//! Nothing here sees the user's text or voice. A failure is told by the step that failed, never
//! by a URL or the server's words.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use astarot_core::controller::updates::{SoftwareUpdates, UpdateOutcome, no_update};
use astarot_error_codes::{Detail, DiagnosticCause};
use astarot_ops::downloads::transport::{Cancel, open_public_through_system_proxy_until};
use astarot_platform::{
    UpdateChannel, UpdateCheckResult, UpdateFetchProgress, UpdateFetchResult, UpdateInstallResult, UpdateMode as PlatformUpdateMode,
    UpdateService,
};
use minisign_verify::{PublicKey, Signature, StreamVerifier};
use serde_json::{Value, json};

use crate::startup_log;

/// The stable channel's `latest.json`: the project's update address, which forwards to the
/// latest stable release.
pub const STABLE_MANIFEST: &str = "https://vrct-vox-updates.kei9d09.workers.dev/latest.json";
/// The beta channel's `latest.json`: the newest release, beta or stable (#466).
pub const BETA_MANIFEST: &str = "https://vrct-vox-updates.kei9d09.workers.dev/beta/latest.json";
/// The hosts a check may be forwarded through: the update address; GitHub's release download
/// and the host GitHub serves a release's file from (the stable channel); and the host GitHub
/// serves a branch's file from (the beta channel's `latest.json` is on the branch
/// `updater-channels`, #466).
pub const MANIFEST_HOSTS: [&str; 4] = [
    "vrct-vox-updates.kei9d09.workers.dev",
    "github.com",
    "release-assets.githubusercontent.com",
    "raw.githubusercontent.com",
];
/// Where the notes of a version are: its release page.
const RELEASE_PAGE: &str = "https://github.com/kein5/astarot/releases/tag/v";
/// A `latest.json` is a few hundred bytes. More than this is not one.
const LARGEST_MANIFEST: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

/// The running build's channel before any override.
pub fn channel_of(version: &semver::Version) -> &'static str {
    update_channel(None, version)
}

/// Selects the update channel using the running build's prerelease identifier.
pub fn update_channel(named: Option<&str>, version: &semver::Version) -> &'static str {
    astarot_core::controller::updates::update_channel(named, &version.pre)
}

/// How this copy of the app was installed, which decides what an update can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// A debug build: never checks.
    Development,
    /// Installed by the Windows installer (`uninstall.exe` beside the binary).
    WindowsInstaller,
    /// Extracted from the Windows ZIP.
    WindowsPortable,
    /// A writable AppImage.
    AppImage,
    /// An AppImage in a place the user cannot write.
    AppImageReadOnly,
    /// Extracted from the tar.gz. Unlike the Tauri shell's, it replaces itself: an install
    /// whose folder cannot be replaced fails and says so.
    LinuxArchive,
    /// Installed by a package manager (deb, rpm).
    PackageManager(String),
    Unsupported,
}

/// What an update can do for an [`InstallKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateMode {
    /// Checks, and the app can replace itself.
    Install,
    /// Checks; the user downloads the new version.
    Manual,
    /// No check: the package manager updates.
    PackageManager,
    /// No check.
    Disabled,
}

impl InstallKind {
    pub fn mode(&self) -> UpdateMode {
        match self {
            Self::WindowsInstaller | Self::AppImage | Self::LinuxArchive => UpdateMode::Install,
            Self::WindowsPortable | Self::AppImageReadOnly => UpdateMode::Manual,
            Self::PackageManager(_) => UpdateMode::PackageManager,
            Self::Development | Self::Unsupported => UpdateMode::Disabled,
        }
    }

    pub fn checks(&self) -> bool {
        matches!(self.mode(), UpdateMode::Install | UpdateMode::Manual)
    }

    /// The kind as a fixed name, the same names as the Tauri shell's `app_update_info` gives.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::WindowsInstaller => "windows_installer",
            Self::WindowsPortable => "windows_portable",
            Self::AppImage => "appimage",
            Self::AppImageReadOnly => "appimage_read_only",
            Self::LinuxArchive => "linux_archive",
            Self::PackageManager(_) => "package_manager",
            Self::Unsupported => "unsupported",
        }
    }

    /// The `platforms` key of `latest.json` this copy reads, when it checks at all.
    pub fn target(&self) -> Option<&'static str> {
        if !self.checks() {
            return None;
        }
        match self {
            Self::WindowsInstaller | Self::WindowsPortable => Some("windows-x86_64"),
            Self::AppImage | Self::AppImageReadOnly | Self::LinuxArchive => Some("linux-x86_64"),
            _ => None,
        }
    }

    /// The `platforms` key of `latest.json` whose file an update of this copy installs: one only
    /// this app reads, so that the Tauri shell's file under [`Self::target`] is never put in its
    /// place. `None` for a copy the user updates by hand, or that does not check.
    pub fn own_target(&self) -> Option<&'static str> {
        match self {
            Self::WindowsInstaller => Some(WINDOWS_INSTALLER_TARGET),
            Self::AppImage => Some(APPIMAGE_TARGET),
            Self::LinuxArchive => Some(ARCHIVE_TARGET),
            _ => None,
        }
    }

    /// The `platforms` keys a check of this copy reads to learn of a version, the first one it
    /// finds: the file of this app's own kind, and then the one every copy on the system reads.
    /// The version is the manifest's; the key found says whether this copy can install it.
    fn check_targets(&self) -> Vec<&'static str> {
        let own = match self {
            Self::WindowsInstaller | Self::WindowsPortable => Some(WINDOWS_INSTALLER_TARGET),
            Self::AppImage | Self::AppImageReadOnly => Some(APPIMAGE_TARGET),
            Self::LinuxArchive => Some(ARCHIVE_TARGET),
            _ => None,
        };
        own.into_iter().chain(self.target()).collect()
    }

    /// Why this copy does not check, as a fixed name. `None` when it checks.
    fn no_check_reason(&self) -> Option<&'static str> {
        match self.mode() {
            UpdateMode::Install | UpdateMode::Manual => None,
            UpdateMode::PackageManager => Some("package_manager"),
            UpdateMode::Disabled if *self == Self::Development => Some("development_build"),
            UpdateMode::Disabled => Some("unsupported_install"),
        }
    }
}

/// Decides the install kind from the running binary and, on Linux, `$APPIMAGE`.
pub fn detect_install(executable: &Path, appimage: Option<&Path>, debug: bool) -> InstallKind {
    if debug {
        return InstallKind::Development;
    }
    let Some(directory) = executable.parent() else {
        return InstallKind::Unsupported;
    };
    if cfg!(windows) {
        if directory.join("uninstall.exe").is_file() {
            return InstallKind::WindowsInstaller;
        }
        return InstallKind::WindowsPortable;
    }
    if cfg!(target_os = "linux") {
        if let Ok(kind) = std::fs::read_to_string(directory.join("package-manager")) {
            let kind = kind.trim();
            let kind = if matches!(kind, "deb" | "rpm") { kind } else { "unknown" };
            return InstallKind::PackageManager(kind.to_owned());
        }
        if let Some(appimage) = appimage.filter(|path| path.is_file()) {
            let writable = appimage.parent().is_some_and(directory_is_writable);
            return if writable { InstallKind::AppImage } else { InstallKind::AppImageReadOnly };
        }
        return InstallKind::LinuxArchive;
    }
    InstallKind::Unsupported
}

fn directory_is_writable(directory: &Path) -> bool {
    let probe = directory.join(format!(".astarot-update-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// The `latest.json` address of a channel.
pub fn manifest_url(channel: &str) -> &'static str {
    if channel == "beta" { BETA_MANIFEST } else { STABLE_MANIFEST }
}

/// Why a check found out nothing, as a fixed name for the log and the screen's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckError {
    /// The address could not be reached or the answer could not be read.
    Network,
    /// The answer was forwarded to a host outside [`MANIFEST_HOSTS`].
    Forwarded,
    /// The answer is not a `latest.json`.
    Manifest,
    /// The manifest has no entry for this platform.
    NoPlatform,
}

impl CheckError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Network => "update_check_network",
            Self::Forwarded => "update_check_forwarded",
            Self::Manifest => "update_check_manifest",
            Self::NoPlatform => "update_check_no_platform",
        }
    }
}

/// What a manifest offers this copy of the app: a version, its file and the file's signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: semver::Version,
    /// Where the file is: checked against the project's own release downloads before it is
    /// fetched ([`release_file_name`]).
    pub url: String,
    /// The file's signature as the manifest carries it: a minisign signature file in base64.
    pub signature: String,
}

/// What a manifest offers for `target`, when it is newer than `current`.
///
/// A manifest that announces the running version or an older one means "up to date": a beta
/// tester on a build newer than the latest stable release is never offered that older release.
pub fn newer_offer(manifest: &[u8], target: &str, current: &semver::Version) -> Result<Option<Offer>, CheckError> {
    let manifest: Value = serde_json::from_slice(manifest).map_err(|_| CheckError::Manifest)?;
    let announced = manifest.get("version").and_then(Value::as_str).ok_or(CheckError::Manifest)?;
    let announced = semver::Version::parse(announced.strip_prefix('v').unwrap_or(announced)).map_err(|_| CheckError::Manifest)?;
    let platform = manifest.get("platforms").and_then(|platforms| platforms.get(target)).ok_or(CheckError::NoPlatform)?;
    // An entry the updater could not use (no file, no signature) is no offer.
    let part = |key: &str| platform.get(key).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned);
    let (Some(url), Some(signature)) = (part("url"), part("signature")) else {
        return Err(CheckError::NoPlatform);
    };
    Ok((announced > *current).then_some(Offer { version: announced, url, signature }))
}

/// What a manifest offers under the first of `targets` it has an entry for, when it is newer
/// than `current`, and that key.
fn newer_offer_of(manifest: &[u8], targets: &[&'static str], current: &semver::Version) -> Result<Option<(Offer, &'static str)>, CheckError> {
    for target in targets {
        match newer_offer(manifest, target, current) {
            Ok(found) => return Ok(found.map(|offer| (offer, *target))),
            Err(CheckError::NoPlatform) => {}
            Err(error) => return Err(error),
        }
    }
    Err(CheckError::NoPlatform)
}

/// The version a manifest announces for `target`, when it is newer than `current`.
pub fn newer_version(manifest: &[u8], target: &str, current: &semver::Version) -> Result<Option<semver::Version>, CheckError> {
    Ok(newer_offer(manifest, target, current)?.map(|offer| offer.version))
}

/// Fetches the bytes of a `latest.json`. The [`Cancel`] it is given ends the connection and its
/// reads from another thread.
pub type FetchManifest = Arc<dyn Fn(&str, &Cancel) -> Result<Vec<u8>, CheckError> + Send + Sync>;

/// Fetches over HTTPS from the fixed hosts, following only redirects to them, through the
/// system's proxy where one is set: a user behind a proxy learns of updates as their browser
/// would. A proxy that cannot be used fails the check; nothing goes around it.
fn fetch_over_https(url: &str, stop: &Cancel) -> Result<Vec<u8>, CheckError> {
    use astarot_ops::downloads::Error;
    let body = open_public_through_system_proxy_until(url, TIMEOUT, &MANIFEST_HOSTS, stop).map_err(|error| match error {
        Error::Code("download_url_rejected") => CheckError::Forwarded,
        _ => CheckError::Network,
    })?;
    let mut bytes = Vec::new();
    body.take(LARGEST_MANIFEST as u64 + 1).read_to_end(&mut bytes).map_err(|_| CheckError::Network)?;
    if bytes.len() > LARGEST_MANIFEST {
        return Err(CheckError::Manifest);
    }
    Ok(bytes)
}

// ------------------------------------------------------------------------- fetching an update

/// Base64-encoded minisign public key shared with the release manifest verifier.
pub const PUBLIC_KEY: &str = include_str!("../updater.pub").trim_ascii();
/// The hosts an update's file comes from: GitHub's release download, and the host GitHub serves
/// a release's file from.
pub const DOWNLOAD_HOSTS: [&str; 2] = ["github.com", "release-assets.githubusercontent.com"];
/// Where the project's release files are, up to the version's tag.
const RELEASE_DOWNLOAD: &str = "https://github.com/kein5/astarot/releases/download/v";
/// An installer or an AppImage is a few hundred megabytes. More than this is not one.
pub const LARGEST_UPDATE: u64 = 2 * 1024 * 1024 * 1024;
/// How much is read at a time, and so how often the progress is told and a stop is noticed.
const CHUNK: usize = 64 * 1024;
/// The name a file has while it is fetched: one that is whole never has it.
const PART_SUFFIX: &str = ".part";
/// Held by the fetch that is under way: fetches run one after another.
static FETCHING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Waits for [`FETCHING`], and gives up once `cancel` is set: a stop asked while the clean-up
/// at start removes an old folder, which takes a while, ends the wait.
fn wait_for_fetching(cancel: &AtomicBool) -> Option<std::sync::MutexGuard<'static, ()>> {
    loop {
        match FETCHING.try_lock() {
            Ok(held) => return Some(held),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => {}
        }
        if cancel.load(Ordering::SeqCst) {
            return None;
        }
        std::thread::sleep(STOP_LOOK);
    }
}
/// How often a fetch looks whether it was asked to stop, to tell its connection.
const STOP_LOOK: Duration = Duration::from_millis(50);

/// Why an update was not fetched, as a fixed name for the log and the screen's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// The manifest names a file that is not one of the project's release downloads.
    Rejected,
    /// The file could not be reached, read whole or written.
    Download,
    /// The signature does not hold: another key, a changed file, or another version than the
    /// one announced.
    Signature,
    /// The user stopped it.
    Cancelled,
}

impl FetchError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Rejected | Self::Download => "update_download_failed",
            Self::Signature => "update_signature_invalid",
            Self::Cancelled => "update_cancelled",
        }
    }
}

/// The file name of an offer's release download, when its address is one of the project's for
/// the offered version: `https://github.com/kein5/astarot/releases/download/v<version>/<file>`,
/// with a file name of plain characters. Anything else is no release download.
pub fn release_file_name(offer: &Offer) -> Option<&str> {
    let name = offer.url.strip_prefix(RELEASE_DOWNLOAD)?.strip_prefix(offer.version.to_string().as_str())?.strip_prefix('/')?;
    let plain = !name.is_empty() && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    plain.then_some(name)
}

/// Opens an update's file for reading: its bytes, and the size the server announced. The
/// [`Cancel`] it is given ends the opening and every read of those bytes from another thread.
pub type OpenDownload = Arc<dyn Fn(&str, &Cancel) -> Result<(Box<dyn Read + Send>, Option<u64>), FetchError> + Send + Sync>;

/// Opens over HTTPS from [`DOWNLOAD_HOSTS`], following only redirects among them, through the
/// system's proxy where one is set.
fn open_over_https(url: &str, stop: &Cancel) -> Result<(Box<dyn Read + Send>, Option<u64>), FetchError> {
    use astarot_ops::downloads::Error;
    let body = open_public_through_system_proxy_until(url, TIMEOUT, &DOWNLOAD_HOSTS, stop).map_err(|error| match error {
        Error::Code("download_url_rejected") => FetchError::Rejected,
        _ => FetchError::Download,
    })?;
    let length = body.length();
    Ok((Box::new(body), length))
}

/// The text a base64 value holds, as the manifest and the app's settings carry a key file and a
/// signature file.
fn text_of_base64(value: &str) -> Option<String> {
    use base64::Engine;
    String::from_utf8(base64::engine::general_purpose::STANDARD.decode(value.trim()).ok()?).ok()
}

/// The version a signature was made for: the `version:` field of its trusted comment, which the
/// signature covers (`tauri signer sign --app-version`).
fn signed_version(trusted_comment: &str) -> Option<&str> {
    trusted_comment.split('\t').find_map(|field| field.strip_prefix("version:"))
}

/// Fetches the file of `offer` into `folder` and verifies it against `public_key`, without
/// running it.
///
/// The file is written under a name of its own while it is fetched, and takes its name only once
/// its signature holds for the bytes written and for the offered version. After anything else
/// (a stop, a failure, a signature that does not hold) nothing of it is left. What an earlier
/// fetch left in `folder` is removed first: the folder holds one verified file at most.
pub fn fetch_and_verify(
    offer: &Offer,
    public_key: &str,
    open: &OpenDownload,
    folder: &Path,
    progress: &(dyn Fn(UpdateFetchProgress) + Sync),
    cancel: &AtomicBool,
) -> Result<PathBuf, FetchError> {
    let name = release_file_name(offer).ok_or(FetchError::Rejected)?;
    // Both are read before anything is fetched: a key or a signature that cannot be read
    // would not hold for any file.
    let key = text_of_base64(public_key).and_then(|text| PublicKey::decode(&text).ok()).ok_or(FetchError::Signature)?;
    let signature = text_of_base64(&offer.signature).and_then(|text| Signature::decode(&text).ok()).ok_or(FetchError::Signature)?;

    // One fetch at a time, from clearing the folder to the file taking its name: a second one
    // into the same folder would remove the first one's file and put its own unverified bytes
    // under that name. It waits here, and a stop that came meanwhile is noticed before it reads.
    let Some(_one_at_a_time) = wait_for_fetching(cancel) else { return Err(FetchError::Cancelled) };
    std::fs::create_dir_all(folder).map_err(|_| FetchError::Download)?;
    clear_folder(folder);
    let staged = folder.join(format!("{name}{PART_SUFFIX}"));
    // The stop reaches the connection too: a connection being made and a read that waits end
    // within the transport's own look at it, not at their timeouts.
    let stop = Cancel::new();
    let ended = AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !ended.load(Ordering::SeqCst) {
                if cancel.load(Ordering::SeqCst) {
                    stop.cancel();
                    break;
                }
                std::thread::sleep(STOP_LOOK);
            }
        });
        let outcome = fetch_into(offer, name, &key, &signature, open, folder, &staged, progress, cancel, &stop);
        ended.store(true, Ordering::SeqCst);
        outcome
    });
    // What a stop broke off is a stop, whichever step it reached.
    let outcome = match outcome {
        Err(FetchError::Download) if cancel.load(Ordering::SeqCst) => Err(FetchError::Cancelled),
        outcome => outcome,
    };
    if outcome.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    outcome
}

/// The fetch itself: the bytes into `staged`, and `staged` to its name once the signature holds.
#[allow(clippy::too_many_arguments)]
fn fetch_into(
    offer: &Offer,
    name: &str,
    key: &PublicKey,
    signature: &Signature,
    open: &OpenDownload,
    folder: &Path,
    staged: &Path,
    progress: &(dyn Fn(UpdateFetchProgress) + Sync),
    cancel: &AtomicBool,
    stop: &Cancel,
) -> Result<PathBuf, FetchError> {
    {
        let mut verifier = key.verify_stream(signature).map_err(|_| FetchError::Signature)?;
        let (mut body, total) = open(&offer.url, stop)?;
        if total.is_some_and(|total| total > LARGEST_UPDATE) {
            return Err(FetchError::Download);
        }
        let mut file = std::fs::File::create(staged).map_err(|_| FetchError::Download)?;
        let mut chunk = vec![0u8; CHUNK];
        let mut received = 0u64;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(FetchError::Cancelled);
            }
            let read = body.read(&mut chunk).map_err(|_| FetchError::Download)?;
            if read == 0 {
                break;
            }
            received += read as u64;
            if received > LARGEST_UPDATE {
                return Err(FetchError::Download);
            }
            verifier.update(&chunk[..read]);
            file.write_all(&chunk[..read]).map_err(|_| FetchError::Download)?;
            progress(UpdateFetchProgress { received, total });
        }
        // A body shorter than announced is a broken download, not a file to verify.
        if total.is_some_and(|total| total != received) {
            return Err(FetchError::Download);
        }
        file.sync_all().map_err(|_| FetchError::Download)?;
        drop(file);
        // The signature over the bytes written, and over its trusted comment.
        verifier.finalize().map_err(|_| FetchError::Signature)?;
        // The comment is trusted now: it must name the version that was announced, so that a
        // validly signed file of another version cannot be passed off as this one.
        if signed_version(signature.trusted_comment()) != Some(offer.version.to_string().as_str()) {
            return Err(FetchError::Signature);
        }
        // A stop that came after the last read still leaves nothing.
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        let verified = folder.join(name);
        std::fs::rename(staged, &verified).map_err(|_| FetchError::Download)?;
        Ok(verified)
    }
}

/// Removes the files an earlier fetch left in the folder. Only plain files directly in it:
/// the folder is the updater's own. The mark of a folder an update made stays with it
/// ([`FOLDER_MARK`]).
fn clear_folder(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_file()) && entry.file_name() != FOLDER_MARK {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The app's update check, for the screen ([`UpdateService`]). It also speaks the core's update
/// boundary ([`SoftwareUpdates`]), so that the same check can answer the core's start-up check
/// once a screen shows that answer; until then the host does not hand it to the core.
pub struct AppUpdater {
    version: String,
    install: InstallKind,
    fetch: FetchManifest,
    /// How an update's file is opened, and the key its signature is checked against.
    open: OpenDownload,
    public_key: String,
    /// Where a fetched update is kept; none where the host named no folder, and then nothing
    /// is fetched.
    folder: Option<PathBuf>,
    /// Where this copy is, which an install replaces.
    place: InstallPlace,
    /// The update the last fetch verified.
    verified: Mutex<Option<Verified>>,
    /// What an install left to do once the app has ended.
    pending: Mutex<Option<Pending>>,
    /// Held by an install while it runs: the end of the app waits for it, and then marks it
    /// true, so that an install asked after it does nothing ([`Self::finish_install`]).
    installing: Mutex<bool>,
    /// The folder of this run's own in `folder` that its fetches keep their file in, once one
    /// was made ([`Self::run_folder`]).
    run_folder: Mutex<Option<PathBuf>>,
    /// How the Windows installer is started, and the folder its copy is put in.
    launch: LaunchInstaller,
    temp: PathBuf,
}

/// How this process was started and from where, read first thing in `main`
/// ([`StartedFrom::now`]): what an install of this run replaces is what this run was started
/// from, not what another run put there before the app came this far.
#[derive(Debug, Clone)]
pub struct StartedFrom {
    install: InstallKind,
    place: InstallPlace,
}

impl StartedFrom {
    /// Reads it now. The tar.gz's is the program running, wherever it is later: what is in the
    /// folder when an install looks must be it. The AppImage's is the file as it is now, as
    /// nothing leads from the program running to the AppImage it was started from: the sooner
    /// this is read, the shorter the time in which another run can replace it unseen.
    ///
    /// A tar.gz started just before another run's update traded its folder away runs from
    /// where that update moved the old folder: its paths are read where the folder that took
    /// its place is (`put_back`), and what is there now is not the program running.
    pub fn now() -> Self {
        let executable = std::env::current_exe().ok().map(|path| put_back(&path));
        let appimage = std::env::var_os("APPIMAGE").filter(|path| !path.is_empty()).map(PathBuf::from);
        let install = match &executable {
            Some(executable) => detect_install(executable, appimage.as_deref(), cfg!(debug_assertions)),
            None => InstallKind::Unsupported,
        };
        let started_in = std::env::current_dir().ok().map(|path| put_back(&path));
        let mut place = InstallPlace { executable, appimage, started_in, ..InstallPlace::default() };
        place.identity = match install {
            InstallKind::LinuxArchive => Identity::of_running(),
            _ => place.replaced(&install).and_then(Identity::of),
        };
        Self { install, place }
    }

    /// The running executable, as read when the app started: what a restart starts too.
    pub fn executable(&self) -> Option<&Path> {
        self.place.executable.as_deref()
    }

    /// The folder the app was started in: the one a restart starts in.
    pub fn started_in(&self) -> Option<&Path> {
        self.place.started_in.as_deref()
    }
}

/// Where `path` belongs when it is in an app folder a tar.gz update moved aside: the same path
/// in the folder that took its place. The folder an update moved aside is in a folder it made
/// beside the app's, named after the app's folder and holding its mark ([`unpacking_prefix`],
/// [`FOLDER_MARK`]). Any other path is answered as it is.
fn put_back(path: &Path) -> PathBuf {
    for moved in path.ancestors() {
        let Some(staging) = moved.parent() else { continue };
        let (Some(staging_name), Some(parent)) = (staging.file_name(), staging.parent()) else { continue };
        let Some(name) = staging_name.to_str().and_then(|text| text.strip_prefix('.')).and_then(|text| text.rsplit_once(".update-")).map(|(name, _)| name) else { continue };
        let app = parent.join(name);
        if !name.is_empty() && made_by_an_update(staging_name, &unpacking_prefix(OsStr::new(name)), Versioned::No) && marked_by_an_update(staging) && app.is_dir() {
            let inside = path.strip_prefix(moved).unwrap_or(Path::new(""));
            return if inside.as_os_str().is_empty() { app } else { app.join(inside) };
        }
    }
    path.to_path_buf()
}

impl AppUpdater {
    /// The updater of this process: its version, how it was installed and where
    /// (`started`, read when the app started), and the network.
    pub fn for_this_process(version: &str, started: StartedFrom) -> Self {
        Self::new(version, started.install, Arc::new(fetch_over_https)).with_place(started.place)
    }

    /// An updater that reads its manifests through `fetch`. It fetches an update's file from
    /// the project's release downloads and checks it against the project's key.
    pub fn new(version: &str, install: InstallKind, fetch: FetchManifest) -> Self {
        Self {
            version: version.to_owned(),
            install,
            fetch,
            open: Arc::new(open_over_https),
            public_key: PUBLIC_KEY.to_owned(),
            folder: None,
            place: InstallPlace::default(),
            verified: Mutex::new(None),
            pending: Mutex::new(None),
            installing: Mutex::new(false),
            run_folder: Mutex::new(None),
            launch: Arc::new(launch_with_the_shell),
            temp: std::env::temp_dir(),
        }
    }

    /// Keeps fetched updates in `folder`, which becomes the updater's own: each run keeps its
    /// fetch in a folder of its own in it, which a fetch of the same run
    /// clears first and a later start removes ([`Self::clean_up`]). Without a folder nothing is
    /// fetched.
    pub fn with_folder(mut self, folder: PathBuf) -> Self {
        self.folder = Some(folder);
        self
    }

    /// Opens an update's file through `open` and checks it against `public_key`, for a test
    /// that brings its own file and key.
    pub fn with_download(mut self, open: OpenDownload, public_key: &str) -> Self {
        self.open = open;
        self.public_key = public_key.to_owned();
        self
    }

    /// Where this copy is: what an install replaces.
    pub fn with_place(mut self, place: InstallPlace) -> Self {
        self.place = place;
        self
    }

    /// The folders that hold the user's settings and data: an install never replaces a folder
    /// they are in.
    pub fn with_kept_folders(mut self, kept: Vec<PathBuf>) -> Self {
        self.place.kept = kept;
        self
    }

    /// Starts the Windows installer through `launch` and copies it into `temp` first, for a
    /// test.
    pub fn with_installer_launch(mut self, launch: LaunchInstaller, temp: PathBuf) -> Self {
        self.launch = launch;
        self.temp = temp;
        self
    }

    pub fn install_kind(&self) -> &InstallKind {
        &self.install
    }

    /// What the channel's manifest offers that is newer than the running version, or the fixed
    /// name of why nothing could be found out. `channel` is "stable" or "beta"; anything else
    /// means the running build's channel.
    fn offer(&self, channel: Option<&str>) -> Result<Option<Found>, &'static str> {
        find_offer(&self.fetch, &self.install, &self.version, channel, &Cancel::new(), Look::Check)
    }

    /// Looks for a version newer than the running one on `channel` ("stable" or "beta"; anything
    /// else means the running build's channel). A version is installable from here only on a
    /// copy that installs its updates, and only when the release carries this app's own file
    /// for it ([`InstallKind::own_target`]).
    pub fn check(&self, channel: Option<&str>) -> UpdateCheckResult {
        match self.offer(channel) {
            Ok(Some(Found { offer, installable })) => UpdateCheckResult::Available {
                notes_url: Some(format!("{RELEASE_PAGE}{}", offer.version)),
                version: offer.version.to_string(),
                installable: installable && self.can_self_update(),
            },
            Ok(None) => UpdateCheckResult::UpToDate,
            Err(reason) => UpdateCheckResult::Unavailable { reason: reason.to_owned() },
        }
    }

    /// Fetches the update of `channel` and verifies its signature. The file is kept in the
    /// updater's folder; nothing is run or replaced until [`Self::install_fetched`]. Only a copy that
    /// can replace itself fetches: for the others the user downloads the new version, and a
    /// tar.gz whose folder could not be replaced fetches nothing and says why. With `wanted`,
    /// only that version is fetched: when the channel offers another one now, nothing is
    /// fetched and that one is told.
    pub fn fetch(&self, channel: Option<&str>, wanted: Option<&str>, progress: &(dyn Fn(UpdateFetchProgress) + Sync), cancel: &AtomicBool) -> UpdateFetchResult {
        let failed = |reason: &str| UpdateFetchResult::Failed { reason: reason.to_owned() };
        if self.install.mode() != UpdateMode::Install {
            return failed("update_unsupported");
        }
        let Some(folder) = &self.folder else {
            return failed("update_unsupported");
        };
        // Said before anything is downloaded: the folder would refuse the install after it.
        if let Err(fault) = self.replaceable(cancel) {
            if cancel.load(Ordering::SeqCst) {
                return UpdateFetchResult::Cancelled;
            }
            startup_log::report("update_fetch_refused", &fault.cause());
            return failed(fault.error.code());
        }
        // The manifest is read again on a thread of its own, so that a stop is not kept waiting
        // for the network (the stable address too, when the beta one cannot be read). A read that
        // is given up ends at its own timeout, and what it found is dropped.
        let (send, found) = std::sync::mpsc::channel();
        // The stop reaches the manifest's connection too: given up, the read ends at once
        // rather than at its own timeout.
        let stop = Cancel::new();
        let (manifests, install, version, named, reading) = (Arc::clone(&self.fetch), self.install.clone(), self.version.clone(), channel.map(str::to_owned), stop.clone());
        let started = std::thread::Builder::new().name("astarot-update-manifest".to_owned()).spawn(move || {
            let _ = send.send(find_offer(&manifests, &install, &version, named.as_deref(), &reading, Look::Fetch));
        });
        if started.is_err() {
            return failed("update_check_failed");
        }
        let offer = loop {
            if cancel.load(Ordering::SeqCst) {
                stop.cancel();
                return UpdateFetchResult::Cancelled;
            }
            match found.recv_timeout(STOP_LOOK) {
                Ok(found) => break found,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return failed("update_check_failed"),
            }
        };
        let (offer, installable) = match offer {
            Ok(Some(Found { offer, installable })) => (offer, installable),
            Ok(None) => return UpdateFetchResult::UpToDate,
            Err(reason) => return failed(reason),
        };
        if wanted.is_some_and(|asked| asked != offer.version.to_string()) {
            return UpdateFetchResult::Changed { version: offer.version.to_string(), installable };
        }
        // Only this app's own file is fetched: the entry found is another app's.
        if !installable {
            return failed("update_not_installable");
        }
        // What an earlier fetch verified goes with its file, which this fetch removes.
        *lock(&self.verified) = None;
        let folder = match self.run_folder(folder) {
            Ok(folder) => folder,
            Err(fault) => {
                startup_log::report("update_fetch_failed", &fault.cause());
                return failed(FetchError::Download.code());
            }
        };
        match fetch_and_verify(&offer, &self.public_key, &self.open, &folder, progress, cancel) {
            Ok(path) => {
                *lock(&self.verified) = Some(Verified { version: offer.version.clone(), path: path.clone(), signature: offer.signature.clone() });
                UpdateFetchResult::Verified { version: offer.version.to_string(), path }
            }
            Err(FetchError::Cancelled) => UpdateFetchResult::Cancelled,
            Err(error) => failed(error.code()),
        }
    }
}

/// Whether a manifest is read to learn of a version, or to fetch the file an install takes: a
/// fetch of a release with no entry for this copy at all is `update_not_installable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Check,
    Fetch,
}

/// A newer version a manifest offers, and whether its entry is the file this copy installs.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    offer: Offer,
    installable: bool,
}

/// What the channel's manifest offers that is newer than `version`, or the fixed name of why
/// nothing could be found out. `channel` is "stable" or "beta"; anything else means the running
/// build's channel. Both a check and a fetch read the first entry they find of
/// [`InstallKind::check_targets`], so that a fetch tells the version that is out even when it has
/// no file this copy installs; the offer is installable only from this app's own entry. A
/// fetch of a release with neither entry is `update_not_installable`.
fn find_offer(fetch: &FetchManifest, install: &InstallKind, version: &str, channel: Option<&str>, stop: &Cancel, look: Look) -> Result<Option<Found>, &'static str> {
    if let Some(reason) = install.no_check_reason() {
        return Err(reason);
    }
    let own = install.own_target();
    let targets = install.check_targets();
    if targets.is_empty() {
        return Err("unsupported_install");
    }
    let current = semver::Version::parse(version).map_err(|_| "unreadable_version")?;
    let channel = update_channel(channel, &current);
    // The beta channel falls back to the stable address when its own cannot be read, as the
    // Tauri shell does: a beta tester still learns of the next stable release.
    let manifest = fetch(manifest_url(channel), stop).or_else(|error| if channel == "beta" { fetch(STABLE_MANIFEST, stop) } else { Err(error) });
    let found = manifest.and_then(|manifest| newer_offer_of(&manifest, &targets, &current));
    match found {
        Ok(found) => Ok(found.map(|(offer, target)| Found { offer, installable: Some(target) == own })),
        Err(CheckError::NoPlatform) if look == Look::Fetch => Err("update_not_installable"),
        Err(error) => Err(error.code()),
    }
}

// ---------------------------------------------------------------------- installing an update

/// The `platforms` keys of `latest.json` this app installs its updates from: its own Windows
/// installer, its own AppImage and its tar.gz, each signed as the Tauri shell's files are. The
/// Tauri shell reads `windows-x86_64` and `linux-x86_64`, and before them a key with its
/// installer's name (`-nsis`, `-appimage` and the like): these names are none of them.
pub const WINDOWS_INSTALLER_TARGET: &str = "windows-x86_64-cpui";
pub const APPIMAGE_TARGET: &str = "linux-x86_64-cpui";
pub const ARCHIVE_TARGET: &str = "linux-x86_64-cpui-archive";
/// The start of the folder in `%TEMP%` that a copy of the Windows installer runs from.
const INSTALLER_FOLDER_PREFIX: &str = "astarot-update-";
/// The start of the folder beside a tar.gz's folder in which two empty folders try trading
/// places ([`folders_trade_in_one_step`]).
const PROBE_PREFIX: &str = ".astarot-update-exchange-";
/// How many names are tried for a file or folder of an install before giving up.
const NAME_TRIES: u32 = 100;
/// The file an update puts in each folder it makes ([`new_folder_in`]). The clean-up at a later
/// start removes a folder only when it holds this file: a folder the user made stays, also under
/// a name an update gives.
const FOLDER_MARK: &str = ".made-by-astarot-update";
/// The start of the folder in the updater's folder that a run's fetches keep their file in.
const RUN_FOLDER_PREFIX: &str = "run-";
/// A tar.gz unpacks to a few hundred megabytes. More bytes or entries than the release's own
/// check of the tar.gz reads (`tools/check_voice_distribution.py`) are not the app.
const LARGEST_UNPACKED: u64 = 16 * 1024 * 1024 * 1024;
const MOST_ENTRIES: usize = 100_000;
/// Where an install's failure is said in the log.
const ORIGIN: &str = "app.update";

/// Where this copy of the app is: what an install replaces, and what it leaves alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstallPlace {
    /// The running executable, as it was when the app started: a tar.gz's folder is its folder.
    pub executable: Option<PathBuf>,
    /// The AppImage this copy runs from (`$APPIMAGE`).
    pub appimage: Option<PathBuf>,
    /// The folders that hold the user's settings and data: a folder they are in is never
    /// replaced.
    pub kept: Vec<PathBuf>,
    /// The folder this run started in, which the new run starts in too
    /// ([`crate::restart::Relaunch`]).
    pub started_in: Option<PathBuf>,
    /// What the file an install replaces (the AppImage, or the tar.gz's executable) was when this
    /// run started: for the tar.gz, the program running. None where the system does not tell,
    /// and then it is not looked at.
    pub identity: Option<Identity>,
}

impl InstallPlace {
    /// The folder a tar.gz unpacked to: the executable's.
    fn app_folder(&self) -> Option<&Path> {
        self.executable.as_deref()?.parent().filter(|folder| !folder.as_os_str().is_empty())
    }

    /// The file an install of `install` replaces: the AppImage, or the tar.gz's executable, which
    /// goes with its folder.
    fn replaced(&self, install: &InstallKind) -> Option<&Path> {
        match install {
            InstallKind::AppImage => self.appimage.as_deref(),
            InstallKind::LinuxArchive => self.executable.as_deref(),
            _ => None,
        }
    }
}

/// Which file or folder is at a path: the drive and the number the system gives it there. A
/// rename that puts another one in its place changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    device: u64,
    number: u64,
}

impl Identity {
    /// The program this process runs, wherever it is now: on Linux, the file `/proc/self/exe`
    /// leads to. A folder traded for another one since does not change it.
    pub fn of_running() -> Option<Self> {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            let found = std::fs::metadata("/proc/self/exe").ok()?;
            Some(Self { device: found.dev(), number: found.ino() })
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }

    /// What is at `path` itself, a link not followed. None where it is not there, or where the
    /// system does not tell.
    pub fn of(path: &Path) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let found = std::fs::symlink_metadata(path).ok()?;
            Some(Self { device: found.dev(), number: found.ino() })
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            None
        }
    }
}

/// The update the last fetch verified: its version, its file, and the signature it was checked
/// against, which an install checks the file against again.
#[derive(Debug, Clone)]
struct Verified {
    version: semver::Version,
    path: PathBuf,
    signature: String,
}

/// What an install left to do once the app has ended ([`AppUpdater::finish_install`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    /// The new AppImage is in place: the restart starts it.
    Restart,
    /// The new version is unpacked at `unpacked`, and takes the place of the app's `folder`.
    SwapFolder { unpacked: PathBuf, folder: PathBuf },
    /// The installer copied to `installer` runs and replaces the app. It is checked once more,
    /// right before it starts, against the release's `signature` and the `version` it named: the
    /// copy waits in `%TEMP%` until the app has ended.
    RunInstaller { installer: PathBuf, signature: String, version: semver::Version },
}

/// Starts an installer with its arguments, without waiting for it.
pub type LaunchInstaller = Arc<dyn Fn(&Path, &OsStr) -> std::io::Result<()> + Send + Sync>;

/// What finishing an install did, once the app had ended and its core had stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finish {
    /// No install waited: a restart starts the app as it is.
    Nothing,
    /// The new version is in place: the restart starts it.
    Restart,
    /// The installer runs. It replaces the app and starts it again when it is done, so the app
    /// ends without starting itself.
    InstallerStarted,
    /// The new version could not be put in place, and the app is as it was: it starts again as
    /// it is and says that the update was not installed. `step` names what failed, for the log.
    Failed { step: &'static str },
}

/// Why an update was not installed, as a fixed name for the log and the screen's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    /// This copy does not install its updates.
    Unsupported,
    /// No file of that version was fetched and verified.
    NotFetched,
    /// The file the fetch verified is gone from where it was kept: it is fetched again.
    Gone,
    /// The fetched file's signature does not hold any more: it was changed after the fetch.
    Signature,
    /// The place the new version goes cannot be written.
    NotWritable,
    /// The tar.gz's folder holds the user's settings or data, which a replacement would take.
    HoldsUserData,
    /// The tar.gz's folder holds, at its top, a name the new version does not have: something
    /// the user put there, which a replacement would take away with the old version.
    HoldsOtherFiles,
    /// The drive of the tar.gz's folder cannot trade two folders in one step: a replacement in
    /// two steps could leave no app where it was, if it stopped between them.
    NotReplaceable,
    /// This run started in a folder inside the tar.gz's folder that the new version does not
    /// have, and the new run would start in it.
    StartedInside,
    /// Another run of the app from the same place put a version there while this one ran.
    ReplacedMeanwhile,
    /// The file is not what this copy installs (an AppImage, the installer, the tar.gz of this
    /// app), or reading or writing it failed.
    Failed,
}

impl InstallError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "update_unsupported",
            Self::NotFetched => "update_not_checked",
            Self::Gone => "update_fetched_file_gone",
            Self::Signature => "update_signature_invalid",
            Self::NotWritable => "update_install_not_writable",
            Self::HoldsUserData => "update_install_holds_user_data",
            Self::HoldsOtherFiles => "update_install_holds_other_files",
            Self::NotReplaceable => "update_install_not_replaceable",
            Self::StartedInside => "update_install_started_inside",
            Self::ReplacedMeanwhile => "update_install_replaced_meanwhile",
            Self::Failed => "update_install_failed",
        }
    }
}

/// An install's failure, with the step that failed and the OS's error number, for the log.
#[derive(Debug)]
struct Fault {
    error: InstallError,
    step: &'static str,
    os_error: Option<i32>,
}

impl Fault {
    fn new(error: InstallError, step: &'static str) -> Self {
        Self { error, step, os_error: None }
    }

    /// A failure of the system at `step`: a folder that refuses a write is one that cannot be
    /// written; anything else failed.
    fn io(step: &'static str) -> impl FnOnce(std::io::Error) -> Self {
        move |error| {
            let read_only = cfg!(unix) && error.raw_os_error() == Some(READ_ONLY_FILE_SYSTEM);
            let kind = if error.kind() == std::io::ErrorKind::PermissionDenied || read_only { InstallError::NotWritable } else { InstallError::Failed };
            Self { error: kind, step, os_error: error.raw_os_error() }
        }
    }

    /// The same failure, told as one that failed: for a folder that is not the app's, whose
    /// words would name the wrong folder.
    fn not_of_the_app_folder(self) -> Self {
        let error = if self.error == InstallError::NotWritable { InstallError::Failed } else { self.error };
        Self { error, ..self }
    }

    fn cause(&self) -> DiagnosticCause {
        let cause = DiagnosticCause::new(ORIGIN, self.step);
        match self.os_error {
            Some(code) => cause.with(Detail::OsError(code)),
            None => cause,
        }
    }
}

/// `EROFS` on Linux: the folder is on a file system mounted read-only.
const READ_ONLY_FILE_SYSTEM: i32 = 30;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl AppUpdater {
    /// Installs `version`, the update the last fetch verified, checking its signature again over
    /// the bytes it puts in place. What it does depends on how this copy was installed:
    ///
    /// - The Windows installer: copied to a folder of its own in `%TEMP%`. It runs once the app
    ///   has ended ([`Self::finish_install`]).
    /// - A writable AppImage: replaced now, in one rename. The running app keeps the old file.
    /// - The tar.gz: unpacked beside the app's folder. It takes the folder's place once the app
    ///   has ended.
    ///
    /// When it answers `Ok`, the app restarts, and the restart finishes the install. A failure
    /// leaves the running version as it was, and is written to the log by its step.
    pub fn install_fetched(&self, version: &str) -> Result<(), InstallError> {
        self.install_inner(version).map_err(|fault| {
            startup_log::report("update_install_failed", &fault.cause());
            // A file that is gone (the user removed it from where the page showed it) is fetched
            // again: what was verified is no more.
            if fault.error == InstallError::Gone {
                *lock(&self.verified) = None;
            }
            fault.error
        })
    }

    fn install_inner(&self, version: &str) -> Result<(), Fault> {
        // The end of the app waits for an install under way: a restart asked from elsewhere
        // meanwhile finishes it, rather than overtaking it. One that begins after the end puts
        // nothing aside, as nothing would finish it.
        let ended = lock(&self.installing);
        if *ended {
            return Err(Fault::new(InstallError::Failed, "app_ended"));
        }
        if self.install.mode() != UpdateMode::Install || self.folder.is_none() {
            return Err(Fault::new(InstallError::Unsupported, "install_kind"));
        }
        self.replaceable(&AtomicBool::new(false))?;
        let verified = lock(&self.verified)
            .clone()
            .filter(|verified| verified.version.to_string() == version)
            .ok_or(Fault::new(InstallError::NotFetched, "nothing_verified"))?;
        let (key, signature) = self.signature_of(&verified.signature)?;
        // A fetch does not clear the folder under the file while it is installed.
        let _one_at_a_time = FETCHING.lock().unwrap_or_else(PoisonError::into_inner);
        // An install asked again takes the place of the one before.
        self.drop_pending();
        let check = Check { key: &key, signature: &signature, version: &verified.version };
        let pending = match &self.install {
            InstallKind::WindowsInstaller => Pending::RunInstaller {
                installer: stage_installer(&verified.path, &self.temp, &check)?,
                signature: verified.signature.clone(),
                version: verified.version.clone(),
            },
            InstallKind::AppImage => {
                let appimage = self.place.appimage.as_deref().ok_or(Fault::new(InstallError::Unsupported, "appimage_unknown"))?;
                replace_appimage(appimage, &verified.path, &check, || self.unchanged_since_start())?;
                Pending::Restart
            }
            InstallKind::LinuxArchive => {
                let folder = self.place.app_folder().ok_or(Fault::new(InstallError::Unsupported, "app_folder_unknown"))?;
                let executable = self.place.executable.as_deref().and_then(Path::file_name).ok_or(Fault::new(InstallError::Unsupported, "app_folder_unknown"))?;
                self.unchanged_since_start()?;
                let unpacked = unpack_archive(&verified.path, folder, executable, &check)?;
                holds_only_the_apps(folder, &unpacked)
                    .and_then(|()| self.keeps_the_start_folder(folder, &unpacked))
                    .inspect_err(|_| remove_staging_of(&unpacked))?;
                Pending::SwapFolder { unpacked, folder: folder.to_path_buf() }
            }
            _ => return Err(Fault::new(InstallError::Unsupported, "install_kind")),
        };
        *lock(&self.pending) = Some(pending);
        Ok(())
    }

    /// The folder of this run's own in `updates` that its fetches keep their file in, made at
    /// its first fetch with the mark of an update ([`new_folder_in`]). Another run given the same
    /// settings folder holds no single-instance lock: its fetch clears its own folder, and its
    /// start removes only the folders of runs that have ended ([`Self::clean_up`]).
    fn run_folder(&self, updates: &Path) -> Result<PathBuf, Fault> {
        let mut run = lock(&self.run_folder);
        if let Some(folder) = run.as_ref().filter(|folder| folder.is_dir()) {
            return Ok(folder.clone());
        }
        std::fs::create_dir_all(updates).map_err(Fault::io("updates_folder"))?;
        let folder = new_folder_in(updates, RUN_FOLDER_PREFIX, "updates_folder")?;
        *run = Some(folder.clone());
        Ok(folder)
    }

    /// Whether the place an install of this copy replaces can be replaced. A tar.gz's folder must
    /// not hold the user's settings or data, nor a way to them; the folder it is in must be one
    /// that can be written, on a drive that can trade two folders in one step. A fetch's stop
    /// (`cancel`) ends the wait for the clean-up at start.
    fn replaceable(&self, cancel: &AtomicBool) -> Result<(), Fault> {
        if self.install != InstallKind::LinuxArchive {
            return Ok(());
        }
        let folder = self.place.app_folder().ok_or(Fault::new(InstallError::Unsupported, "app_folder_unknown"))?;
        let app = self.reaches_no_kept_folder(folder)?;
        let parent = app.parent().ok_or(Fault::new(InstallError::Unsupported, "app_folder_parent"))?;
        if !directory_is_writable(parent) {
            return Err(Fault::new(InstallError::NotWritable, "app_folder_parent_not_writable"));
        }
        // The clean-up at start, beside the app, removes what such a check leaves: not while one
        // is under way.
        let Some(_one_at_a_time) = wait_for_fetching(cancel) else { return Err(Fault::new(InstallError::Failed, "stopped")) };
        folders_trade_in_one_step(parent)
    }

    /// Fails when the tar.gz's `folder` holds the user's settings or data, or a way to them
    /// ([`reached_through`]). Answers the folder, resolved.
    fn reaches_no_kept_folder(&self, folder: &Path) -> Result<PathBuf, Fault> {
        let app = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        if self.place.kept.iter().any(|kept| reached_through(&app, kept)) {
            return Err(Fault::new(InstallError::HoldsUserData, "app_folder_holds_user_data"));
        }
        Ok(app)
    }

    /// Fails when the file an install replaces (the AppImage, or the tar.gz's executable) is not
    /// what it was when this run started ([`InstallPlace::identity`]): another run of the app
    /// from the same place, given settings of its own and so no single-instance lock, put a
    /// version there meanwhile. An install of this run would put an older one back, or take away
    /// the folder that run runs from.
    fn unchanged_since_start(&self) -> Result<(), Fault> {
        let (Some(identity), Some(replaced)) = (self.place.identity, self.place.replaced(&self.install)) else { return Ok(()) };
        if Identity::of(replaced) == Some(identity) {
            Ok(())
        } else {
            Err(Fault::new(InstallError::ReplacedMeanwhile, "place_replaced_meanwhile"))
        }
    }

    /// Fails when this run started in a folder inside the tar.gz's `folder` that the new version
    /// at `unpacked` does not have. The new run starts in the same folder by its path, so that a
    /// relative path the user gave means the same: after the trade that folder would be gone.
    fn keeps_the_start_folder(&self, folder: &Path, unpacked: &Path) -> Result<(), Fault> {
        let Some(started) = &self.place.started_in else { return Ok(()) };
        let app = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let started = std::fs::canonicalize(started).unwrap_or_else(|_| started.clone());
        let Ok(inside) = started.strip_prefix(&app) else { return Ok(()) };
        if std::fs::metadata(unpacked.join(inside)).is_ok_and(|found| found.is_dir()) {
            Ok(())
        } else {
            Err(Fault::new(InstallError::StartedInside, "start_folder_not_in_new_version"))
        }
    }

    /// The project's key and the release's `signature` (as `latest.json` gives it), read.
    fn signature_of(&self, signature: &str) -> Result<(PublicKey, Signature), Fault> {
        let key = text_of_base64(&self.public_key).and_then(|text| PublicKey::decode(&text).ok());
        let signature = text_of_base64(signature).and_then(|text| Signature::decode(&text).ok());
        key.zip(signature).ok_or(Fault::new(InstallError::Signature, "signature_unreadable"))
    }

    /// Finishes the install the app restarts for, once the app has ended and its core has
    /// stopped. `arguments` are this run's, which the new run gets.
    ///
    /// - The tar.gz's new folder and the old one trade places in one step. What could change
    ///   while the app ran is looked at again first, under the lock other runs of the app take
    ///   on the folder around it: the old folder must hold no name at its top that the new one
    ///   does not have, nor the user's settings or data or a way to them, the folder this run
    ///   started in must be in the new one, and no other run may have put a version there. The
    ///   old folder, now where the new one was unpacked, goes at the next start.
    /// - The Windows installer is checked against its signature once more, and starts. It replaces
    ///   the app and starts it again itself. A copy changed or gone meanwhile does not start.
    ///
    /// An install still under way when the app ended (a restart asked from elsewhere meanwhile)
    /// is waited for, and then finished: the restart does not overtake it. One asked after this
    /// does nothing. A failure leaves the
    /// app as it was, and is written to the log by its step. Call it while this run still holds
    /// the single-instance lock: a copy started meanwhile would take what the install put aside
    /// for leftovers of an earlier run.
    pub fn finish_install(&self, arguments: &[OsString]) -> Finish {
        let mut ended = lock(&self.installing);
        *ended = true;
        let Some(pending) = lock(&self.pending).take() else { return Finish::Nothing };
        let finished = match pending {
            Pending::Restart => return Finish::Restart,
            Pending::SwapFolder { unpacked, folder } => folder
                .parent()
                .ok_or(Fault::new(InstallError::Failed, "app_folder_parent"))
                .and_then(lock_folder)
                .and_then(|_held| {
                    self.unchanged_since_start()?;
                    self.reaches_no_kept_folder(&folder)?;
                    holds_only_the_apps(&folder, &unpacked)?;
                    self.keeps_the_start_folder(&folder, &unpacked)?;
                    swap_folder(&unpacked, &folder)
                })
                .map(|()| Finish::Restart)
                .inspect_err(|_| remove_staging_of(&unpacked)),
            Pending::RunInstaller { installer, signature, version } => {
                let parameters = OsString::from(installer_parameters(arguments.iter().map(|argument| argument.to_string_lossy())));
                let checked = self.signature_of(&signature).and_then(|(key, signature)| {
                    verify_fetched(&installer, &Check { key: &key, signature: &signature, version: &version })
                        .map_err(|fault| Fault { step: "installer_changed", ..fault })
                });
                checked.and_then(|()| (self.launch)(&installer, &parameters).map(|()| Finish::InstallerStarted).map_err(Fault::io("installer_start"))).inspect_err(|_| {
                    if let Some(folder) = installer.parent() {
                        let _ = std::fs::remove_dir_all(folder);
                    }
                })
            }
        };
        finished.unwrap_or_else(|fault| {
            startup_log::report("update_install_failed", &fault.cause());
            Finish::Failed { step: fault.step }
        })
    }

    /// Drops an install that waited for the app to end, and what it had put aside for it. An
    /// AppImage was replaced already and stays so. Whether one was dropped. An install still
    /// under way is waited for, and dropped too; one asked after this does nothing.
    pub fn discard_pending(&self) -> bool {
        let mut ended = lock(&self.installing);
        *ended = true;
        self.drop_pending()
    }

    /// [`Self::discard_pending`], for an install that holds its lock.
    fn drop_pending(&self) -> bool {
        match lock(&self.pending).take() {
            Some(Pending::SwapFolder { unpacked, .. }) => {
                remove_staging_of(&unpacked);
                true
            }
            Some(Pending::RunInstaller { installer, .. }) => {
                if let Some(folder) = installer.parent() {
                    let _ = std::fs::remove_dir_all(folder);
                }
                true
            }
            Some(Pending::Restart) | None => false,
        }
    }

    /// At start: removes what updates of an earlier run left. The folder a run's fetches kept
    /// their file in (the state that led to it went with its run), the files an AppImage replacement wrote and did not
    /// rename, the folders a tar.gz install unpacked into (the new version that was not put in
    /// place, or the old one after it was), and the installers copied to `%TEMP%`. Only names
    /// this updater gives, whole, are touched (`made_by_an_update`), and of the folders only
    /// those that hold its mark (`FOLDER_MARK`): a name the user gave that starts as one of
    /// them, or a folder the user made under such a name, stays. What a run that still goes on
    /// made stays too (`left_by_an_ended_run`). Once this run has fetched an update or put one
    /// aside, nothing is: what is there is that update's. With the single-instance lock, another
    /// run's install is never under way meanwhile: the lock is held from its start until it has
    /// finished.
    pub fn clean_up(&self) {
        let _one_at_a_time = FETCHING.lock().unwrap_or_else(PoisonError::into_inner);
        if lock(&self.pending).is_some() || lock(&self.verified).is_some() {
            return;
        }
        if let Some(folder) = &self.folder {
            // This run's own folder stays: the clean-up runs beside the app, whose first fetch
            // may have made it meanwhile. It is made only while its lock is held.
            let own = lock(&self.run_folder);
            // Earlier versions left unmarked files here. Their ownership cannot be checked.
            remove_named(folder, RUN_FOLDER_PREFIX, Versioned::No, own.as_deref());
        }
        match &self.install {
            InstallKind::AppImage => {
                if let Some(appimage) = &self.place.appimage {
                    remove_appimage_leftovers(appimage);
                }
            }
            InstallKind::LinuxArchive => {
                if let Some(folder) = self.place.app_folder() {
                    remove_folder_leftovers(folder);
                }
            }
            InstallKind::WindowsInstaller => remove_named(&self.temp, INSTALLER_FOLDER_PREFIX, Versioned::Yes, None),
            _ => {}
        }
    }
}

/// Whether `kept`, a folder of the user's settings or data, is reached through the app's folder
/// `app` (resolved): it is in it, or a name looked up on the way to it is one of the app's
/// folder, such as a link in it that leads out of it. Either goes with the folder when it is
/// replaced. A `..` that only passes through the folder does not. Links are followed one at a
/// time, so a link outside the folder that leads through one in it is seen too.
fn reached_through(app: &Path, kept: &Path) -> bool {
    let Ok(kept) = std::path::absolute(kept) else { return true };
    // The parts still to look up, the next one first. A link's target takes its place.
    let mut ahead: std::collections::VecDeque<PathPart> = parts_of(&kept).into();
    let mut at = PathBuf::new();
    let mut links = 0;
    while let Some(part) = ahead.pop_front() {
        match part {
            PathPart::Root(root) => at.push(root),
            // `at` holds no link, so its parent is the one the system goes to.
            PathPart::Parent => {
                at.pop();
            }
            PathPart::Name(name) => {
                if at.starts_with(app) {
                    return true;
                }
                let next = at.join(&name);
                match std::fs::read_link(&next) {
                    Ok(target) => {
                        // A link of a link is looked up as the system does, one at a time; a
                        // chain the system would give up on is taken as one that reaches it.
                        links += 1;
                        if links > MAX_LINKS {
                            return true;
                        }
                        if target.is_absolute() {
                            at = PathBuf::new();
                        }
                        for part in parts_of(&target).into_iter().rev() {
                            ahead.push_front(part);
                        }
                    }
                    Err(_) => at = next,
                }
            }
        }
    }
    at.starts_with(app)
}

/// The most links one lookup goes through, as Linux allows (`MAXSYMLINKS`).
const MAX_LINKS: usize = 40;

/// A part of a path, owned, for [`reached_through`].
#[derive(Debug, Clone)]
enum PathPart {
    Root(OsString),
    Parent,
    Name(OsString),
}

fn parts_of(path: &Path) -> Vec<PathPart> {
    path.components()
        .filter_map(|component| match component {
            Component::Prefix(_) | Component::RootDir => Some(PathPart::Root(component.as_os_str().to_owned())),
            Component::CurDir => None,
            Component::ParentDir => Some(PathPart::Parent),
            Component::Normal(name) => Some(PathPart::Name(name.to_owned())),
        })
        .collect()
}

/// What an install checks a file against: the key, the file's signature, and the version the
/// signature must name.
struct Check<'a> {
    key: &'a PublicKey,
    signature: &'a Signature,
    version: &'a semver::Version,
}

impl Check<'_> {
    fn verifier(&self) -> Result<StreamVerifier<'_>, Fault> {
        self.key.verify_stream(self.signature).map_err(|_| Fault::new(InstallError::Signature, "signature_key"))
    }

    /// After every byte went through `verifier`: the signature holds, over the file and its
    /// trusted comment, and names the version.
    fn holds(&self, verifier: &mut StreamVerifier<'_>) -> Result<(), Fault> {
        verifier.finalize().map_err(|_| Fault::new(InstallError::Signature, "signature"))?;
        if signed_version(self.signature.trusted_comment()) != Some(self.version.to_string().as_str()) {
            return Err(Fault::new(InstallError::Signature, "signed_version"));
        }
        Ok(())
    }
}

/// Copies `source` into `target`, a file made for it, checking every byte against the signature
/// as it passes. Answers once the signature holds for what was written and the file starts with
/// `magic`: a file changed after its fetch is told by its signature, whatever else it broke. The
/// copy is not flushed to disk.
fn copy_verified(source: &Path, target: &mut std::fs::File, check: &Check<'_>, magic: &[u8]) -> Result<(), Fault> {
    let mut verifier = check.verifier()?;
    let mut from = open_fetched(source)?;
    let mut chunk = vec![0u8; CHUNK];
    let mut head = Vec::with_capacity(magic.len());
    loop {
        let read = from.read(&mut chunk).map_err(Fault::io("read_fetched"))?;
        if read == 0 {
            break;
        }
        if head.len() < magic.len() {
            head.extend_from_slice(&chunk[..(magic.len() - head.len()).min(read)]);
        }
        verifier.update(&chunk[..read]);
        target.write_all(&chunk[..read]).map_err(Fault::io("write_copy"))?;
    }
    check.holds(&mut verifier)?;
    if head != magic {
        return Err(Fault::new(InstallError::Failed, "not_the_kind_of_file"));
    }
    Ok(())
}

/// Opens the file a fetch verified. One that is gone is no file that was fetched: it is fetched
/// again, not installed again.
fn open_fetched(source: &Path) -> Result<std::fs::File, Fault> {
    std::fs::File::open(source).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Fault::new(InstallError::Gone, "fetched_file_gone")
        } else {
            Fault::io("open_fetched")(error)
        }
    })
}

/// Reads all of the file a fetch verified through the signature's verifier, and answers whether
/// the signature still holds for it.
fn verify_fetched(source: &Path, check: &Check<'_>) -> Result<(), Fault> {
    let mut verifier = check.verifier()?;
    let mut from = open_fetched(source)?;
    let mut chunk = vec![0u8; CHUNK];
    loop {
        let read = from.read(&mut chunk).map_err(Fault::io("read_fetched"))?;
        if read == 0 {
            break;
        }
        verifier.update(&chunk[..read]);
    }
    check.holds(&mut verifier)
}

/// Makes a new folder named `prefix` and a number in `folder`, with the mark of an update in it
/// ([`FOLDER_MARK`]), and answers its path.
fn new_folder_in(folder: &Path, prefix: &str, step: &'static str) -> Result<PathBuf, Fault> {
    for attempt in 0..NAME_TRIES {
        let candidate = folder.join(format!("{prefix}{}-{attempt}", std::process::id()));
        match std::fs::create_dir(&candidate) {
            Ok(()) => {
                return std::fs::write(candidate.join(FOLDER_MARK), b"Made by ASTAROT's updater. It is removed at a later start.\n").map(|()| candidate.clone()).map_err(|error| {
                    let _ = std::fs::remove_dir_all(&candidate);
                    Fault::io(step)(error)
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(Fault::io(step)(error)),
        }
    }
    Err(Fault::new(InstallError::Failed, step))
}

/// Writes a folder's entries to the disk. Only on Unix, where a folder can be opened for it.
fn sync_folder(folder: &Path) -> std::io::Result<()> {
    if cfg!(unix) { std::fs::File::open(folder)?.sync_all() } else { Ok(()) }
}

/// Writes all `folder` holds to the disk, every file and folder in it, and then the folder
/// itself. A link is written with the folder it is in.
fn sync_tree(folder: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            sync_tree(&entry.path())?;
        } else if kind.is_file() {
            std::fs::File::open(entry.path())?.sync_all()?;
        }
    }
    sync_folder(folder)
}

/// Writes `folder` to the disk after a change that has been made already: a failure is told in
/// the log, and the change stands.
fn sync_after(folder: &Path, step: &'static str) {
    if let Err(error) = sync_folder(folder) {
        startup_log::report("update_sync_failed", &Fault::io(step)(error).cause());
    }
}

/// Takes the lock that runs of the app take on `folder` before they replace something in it, and
/// holds it until the answer is dropped. Two runs from the same place, given settings of their
/// own and so no single-instance lock, never look at what is there and replace it at the same
/// time. Only on Linux, where an update replaces something itself.
fn lock_folder(folder: &Path) -> Result<Option<std::fs::File>, Fault> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let file = std::fs::File::open(folder).map_err(Fault::io("place_lock"))?;
        // SAFETY: the descriptor is the open file's, which outlives the call. The lock goes when
        // the file is closed.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(Fault::io("place_lock")(std::io::Error::last_os_error()));
        }
        Ok(Some(file))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = folder;
        Ok(None)
    }
}

// --- the Windows installer

/// Copies the verified installer into a folder of its own in `temp`, checking its signature
/// again as it is copied, and answers where the copy is. It runs from there once the app has
/// ended: the folder the app runs from is one the installer replaces, and the updater's folder
/// is inside it.
fn stage_installer(source: &Path, temp: &Path, check: &Check<'_>) -> Result<PathBuf, Fault> {
    let name = source.file_name().ok_or(Fault::new(InstallError::Failed, "installer_name"))?;
    let folder = new_folder_in(temp, &format!("{INSTALLER_FOLDER_PREFIX}{}-", check.version), "installer_folder").map_err(Fault::not_of_the_app_folder)?;
    let installer = folder.join(name);
    let staged = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&installer).map_err(Fault::io("installer_copy"))?;
        // A Windows program starts with "MZ".
        copy_verified(source, &mut file, check, b"MZ")?;
        file.sync_all().map_err(Fault::io("installer_copy"))
    })();
    match staged {
        Ok(()) => Ok(installer),
        Err(fault) => {
            let _ = std::fs::remove_dir_all(&folder);
            Err(fault.not_of_the_app_folder())
        }
    }
}

/// The installer's arguments for an update, as the shipping updater passes them
/// (`tauri-plugin-updater` with `installMode: passive` in `src-tauri/tauri.conf.json`): `/P`
/// shows only its progress, `/UPDATE` keeps what the user chose at installation, `/R` starts the
/// app again when it is done, and what follows `/ARGS` are this run's arguments, for the new run.
pub fn installer_parameters<I, S>(arguments: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut parameters = vec!["/P".to_owned(), "/UPDATE".to_owned(), "/R".to_owned(), "/ARGS".to_owned()];
    parameters.extend(arguments.into_iter().map(|argument| installer_argument(argument.as_ref())));
    parameters.join(" ")
}

/// One argument after `/ARGS`, quoted as the shipping updater quotes it
/// (`escape_nsis_current_exe_arg`): the Windows rules for a command line, and also quoted when it
/// holds a `/`, which the installer would take for the start of an option of its own.
fn installer_argument(argument: &str) -> String {
    let quote = argument.is_empty() || argument.contains([' ', '\t', '/']);
    let mut quoted = String::with_capacity(argument.len() + 2);
    if quote {
        quoted.push('"');
    }
    let mut backslashes = 0usize;
    for character in argument.chars() {
        if character == '\\' {
            backslashes += 1;
        } else {
            if character == '"' {
                // The backslashes before a quote are doubled, and the quote is escaped.
                quoted.extend(std::iter::repeat_n('\\', backslashes + 1));
            }
            backslashes = 0;
        }
        quoted.push(character);
    }
    if quote {
        // The backslashes before the closing quote are doubled.
        quoted.extend(std::iter::repeat_n('\\', backslashes));
        quoted.push('"');
    }
    quoted
}

/// Starts the installer as the shipping updater does: through the shell, with its window shown.
#[cfg(windows)]
fn launch_with_the_shell(installer: &Path, parameters: &OsStr) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;

    let wide = |text: &OsStr| -> Vec<u16> { text.encode_wide().chain(Some(0)).collect() };
    let (verb, file, parameters) = (wide(OsStr::new("open")), wide(installer.as_os_str()), wide(parameters));
    // SAFETY: the three strings are NUL-terminated and outlive the call; the window and the
    // folder are null, which the function accepts.
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), parameters.as_ptr(), std::ptr::null(), SW_SHOW) };
    // The shell answers with a number above 32 when it started the program. The numbers at or
    // below it that matter (no file, no access, out of memory, not a program) are the system's
    // own error numbers.
    let code = result as isize;
    if code > 32 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(code as i32)) }
}

/// Only Windows has the installer.
#[cfg(not(windows))]
fn launch_with_the_shell(_installer: &Path, _parameters: &OsStr) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Whether a name of the folder an update writes in carries a version before its numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Versioned {
    Yes,
    No,
}

/// Whether `name` is one [`new_folder_in`] gives an update directory:
/// `prefix`, then the version where it carries one, then the process's number and the try's,
/// each joined by `-`. A name the user gave that only starts the same way is not one.
fn made_by_an_update(name: &OsStr, prefix: &str, versioned: Versioned) -> bool {
    let Some(rest) = name.to_str().and_then(|name| name.strip_prefix(prefix)) else { return false };
    let number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let mut parts = rest.rsplitn(3, '-');
    let (Some(attempt), Some(process)) = (parts.next(), parts.next()) else { return false };
    if !number(attempt) || !number(process) {
        return false;
    }
    match (versioned, parts.next()) {
        (Versioned::No, None) => true,
        (Versioned::Yes, Some(version)) => semver::Version::parse(version).is_ok(),
        _ => false,
    }
}

/// Whether `name`, one an update gives ([`made_by_an_update`]), is of a run that has ended. A
/// run that still goes on may be in the middle of its install, also without the single-instance
/// lock: a run given a settings folder of its own has none. Linux and Windows tell
/// ([`process_runs`]); elsewhere every run is taken to have ended. This run's own number is taken
/// to have ended too: at the start nothing is this run's yet.
fn left_by_an_ended_run(name: &OsStr) -> bool {
    let process = name.to_str().and_then(|name| name.rsplit('-').nth(1)).and_then(|process| process.parse::<u32>().ok());
    match process {
        Some(process) if process != std::process::id() => !process_runs(process),
        _ => true,
    }
}

/// Whether a process numbered `process` runs, as far as this system tells: on Linux, whether it
/// is in `/proc`; on Windows, whether it can be opened and has not ended. A number another
/// process took since is taken to run: what is kept for it goes at a later start.
fn process_runs(process: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new("/proc").join(process.to_string()).exists()
    }
    #[cfg(windows)]
    {
        windows_process_runs(process)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = process;
        false
    }
}

#[cfg(windows)]
fn windows_process_runs(process: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: no pointer is passed; the handle it answers is closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process) };
    if handle.is_null() {
        // A process of another user, or of the system, is there all the same.
        return std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED as i32);
    }
    let mut code = 0u32;
    // SAFETY: the handle is open, and `code` outlives the call.
    let read = unsafe { GetExitCodeProcess(handle, &mut code) } != 0;
    // SAFETY: the handle is open, and is not used after.
    unsafe { CloseHandle(handle) };
    read && code == STILL_ACTIVE as u32
}

/// Removes the folders directly in `folder` that an update of this app made there: named
/// `prefix` and the rest of a name it gives ([`made_by_an_update`]), by a run that has ended
/// ([`left_by_an_ended_run`]), and holding the mark it puts in them ([`FOLDER_MARK`]). A file or
/// a link under such a name is not one, and stays; a link is never followed. `keep`, a folder of
/// this run's own, stays too.
fn remove_named(folder: &Path, prefix: &str, versioned: Versioned, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !made_by_an_update(&name, prefix, versioned) || !left_by_an_ended_run(&name) {
            continue;
        }
        let path = entry.path();
        if keep == Some(path.as_path()) {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) && marked_by_an_update(&path) {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Whether `folder` holds the mark an update puts in the folders it makes ([`FOLDER_MARK`]).
fn marked_by_an_update(folder: &Path) -> bool {
    std::fs::symlink_metadata(folder.join(FOLDER_MARK)).is_ok_and(|mark| mark.is_file())
}

// --- the AppImage

/// The start of the name of the file a replacement of the AppImage `name` writes beside it.
fn appimage_staged_prefix(name: &OsStr) -> String {
    format!(".{}.update-", name.to_string_lossy())
}

/// Puts the verified AppImage at `source` in place of `appimage` in one rename, as the Tauri
/// shell does (`replace_appimage`, #517): the new file is written beside it under a hidden name,
/// checked against the signature as it is written, given the current file's permissions, flushed
/// to disk and renamed over it. Right before the rename, `unchanged` says whether the AppImage
/// is still the one this run started from ([`AppUpdater::unchanged_since_start`]), under the lock
/// of its folder ([`lock_folder`]). A failure before the rename leaves the AppImage as it was.
/// The running copy keeps its old file open.
fn replace_appimage(appimage: &Path, source: &Path, check: &Check<'_>, unchanged: impl FnOnce() -> Result<(), Fault>) -> Result<(), Fault> {
    let folder = appimage.parent().ok_or(Fault::new(InstallError::Failed, "appimage_folder"))?;
    let name = appimage.file_name().ok_or(Fault::new(InstallError::Failed, "appimage_name"))?;
    let permissions = std::fs::metadata(appimage).map_err(Fault::io("appimage_read"))?.permissions();
    let staging = new_folder_in(folder, &appimage_staged_prefix(name), "appimage_write")?;
    let staged = staging.join("payload");
    let replaced = (|| {
        let mut file = std::fs::File::create_new(&staged).map_err(Fault::io("appimage_write"))?;
        // An AppImage is an ELF executable.
        copy_verified(source, &mut file, check, b"\x7fELF")?;
        file.set_permissions(permissions).map_err(Fault::io("appimage_write"))?;
        file.sync_all().map_err(Fault::io("appimage_write"))?;
        // Under the lock other runs of the app take to replace it: one that replaced it already
        // is seen, and none replaces it at the same time.
        let _held = lock_folder(folder)?;
        unchanged()?;
        std::fs::rename(&staged, appimage).map_err(Fault::io("appimage_rename"))
    })();
    let _ = std::fs::remove_dir_all(&staging);
    if replaced.is_ok() {
        sync_after(folder, "appimage_folder_sync");
    }
    replaced
}

fn remove_appimage_leftovers(appimage: &Path) {
    if let (Some(folder), Some(name)) = (appimage.parent(), appimage.file_name()) {
        remove_named(folder, &appimage_staged_prefix(name), Versioned::No, None);
    }
}

// --- the tar.gz

/// The start of the name of the folder a tar.gz install unpacks into beside the app's folder
/// `name`. Once the new version has traded places with the old one, the old one is in it.
fn unpacking_prefix(name: &OsStr) -> String {
    format!(".{}.update-", name.to_string_lossy())
}

/// Hands every byte read through it to the signature's verifier.
struct Verifying<'v, 'k, R> {
    inner: R,
    verifier: &'v mut StreamVerifier<'k>,
}

impl<R: Read> Read for Verifying<'_, '_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.verifier.update(&buffer[..read]);
        Ok(read)
    }
}

/// Unpacks the verified tar.gz at `source` into a new folder beside the app's `folder`, and
/// answers where its one top folder is. The signature is checked over the whole file before
/// anything of it is read as an archive, so that a file changed after its fetch never reaches
/// the reader; and again over the very bytes that were unpacked, to the end of the file, before
/// the answer, so that one changed meanwhile is told too, whatever step it broke. The archive
/// must keep the rules of [`Inventory`] and hold the app in its top folder under its running
/// name (`executable`). A failure removes what was unpacked.
fn unpack_archive(source: &Path, folder: &Path, executable: &OsStr, check: &Check<'_>) -> Result<PathBuf, Fault> {
    let parent = folder.parent().ok_or(Fault::new(InstallError::Failed, "app_folder_parent"))?;
    let name = folder.file_name().ok_or(Fault::new(InstallError::Failed, "app_folder_name"))?;
    verify_fetched(source, check)?;
    let staging = new_folder_in(parent, &unpacking_prefix(name), "archive_folder")?;
    let unpacked = (|| {
        let mut verifier = check.verifier()?;
        let file = open_fetched(source)?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(Verifying { inner: file, verifier: &mut verifier }));
        archive.set_preserve_permissions(true);
        archive.set_preserve_mtime(true);
        archive.set_overwrite(false);
        let mut inventory = Inventory::default();
        let unpacking = (|| {
            for entry in archive.entries().map_err(Fault::io("archive_read"))? {
                let mut entry = entry.map_err(Fault::io("archive_read"))?;
                inventory.take(&entry)?;
                if !entry.unpack_in(&staging).map_err(Fault::io("archive_unpack"))? {
                    return Err(Fault::new(InstallError::Failed, "archive_path"));
                }
            }
            let base = staging.canonicalize().map_err(Fault::io("archive_folder"))?;
            inventory.check_links_on_disk(&base)
        })();
        // The rest of the file goes through the verifier too, also after a step that broke: the
        // signature covers all of it, and says first whether the file is the one fetched.
        let mut rest = archive.into_inner().into_inner();
        let drained = std::io::copy(&mut rest, &mut std::io::sink());
        check.holds(&mut verifier)?;
        drained.map_err(Fault::io("archive_read"))?;
        unpacking?;
        let root = staging.join(inventory.root.ok_or(Fault::new(InstallError::Failed, "archive_empty"))?);
        // The new version of this app, under the name it runs by.
        let app = std::fs::symlink_metadata(root.join(executable)).ok();
        if !app.is_some_and(|app| app.is_file()) {
            return Err(Fault::new(InstallError::Failed, "archive_no_app"));
        }
        // On the disk before the trade: a trade that outlives a power cut finds all of it.
        sync_tree(&staging).map_err(Fault::io("archive_sync"))?;
        sync_folder(parent).map_err(Fault::io("archive_sync"))?;
        Ok(root)
    })();
    if unpacked.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    unpacked
}

/// What an entry of the tar.gz is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Folder,
    File,
    Link,
}

/// The entries of a tar.gz read so far, to check each one before it is unpacked and, once all
/// were read, the links against all of them. The rules are those of the release's own check of
/// the tar.gz (`inspect_tar` in `tools/linux_package.py`), so that what a release lets out is
/// installed, and nothing else:
///
/// - Only folders, files and links, none of them set to run as another user (setuid, setgid),
///   and each named once.
/// - One top folder, and every path under it, with no `..`, no backslash and no start at `/`.
/// - Nothing is written through a link or a file: what an entry is in is a folder.
/// - A link leads inside the top folder, through other links at most, to a file of the archive.
/// - At most [`MOST_ENTRIES`] entries and [`LARGEST_UNPACKED`] bytes.
#[derive(Debug, Default)]
struct Inventory {
    /// The archive's one top folder.
    root: Option<OsString>,
    /// Each entry by its path, and what it is.
    kinds: HashMap<PathBuf, EntryKind>,
    /// Each link by its path, and where it leads, from the archive's top.
    links: HashMap<PathBuf, PathBuf>,
    size: u64,
}

impl Inventory {
    /// Checks one entry before it is unpacked, against the entries before it.
    fn take<R: Read>(&mut self, entry: &tar::Entry<'_, R>) -> Result<(), Fault> {
        let refused = |step| Fault::new(InstallError::Failed, step);
        let header = entry.header();
        let kind = match header.entry_type() {
            kind if kind.is_dir() => EntryKind::Folder,
            kind if kind.is_file() => EntryKind::File,
            kind if kind.is_symlink() => EntryKind::Link,
            _ => return Err(refused("archive_entry_kind")),
        };
        if header.mode().map_err(|_| refused("archive_entry_mode"))? & 0o6000 != 0 {
            return Err(refused("archive_entry_mode"));
        }
        let path = entry.path().map_err(|_| refused("archive_path"))?;
        let parts = plain_parts(&path).ok_or(refused("archive_path"))?;
        let top = parts.first().ok_or(refused("archive_path"))?;
        match &self.root {
            Some(root) if root != top => return Err(refused("archive_roots")),
            Some(_) => {}
            None => self.root = Some(top.clone()),
        }
        for depth in 1..parts.len() {
            let within: PathBuf = parts[..depth].iter().collect();
            if self.kinds.get(&within).is_some_and(|kind| *kind != EntryKind::Folder) {
                return Err(refused("archive_parent"));
            }
        }
        let name: PathBuf = parts.iter().collect();
        if self.kinds.insert(name.clone(), kind).is_some() {
            return Err(refused("archive_duplicate"));
        }
        if self.kinds.len() > MOST_ENTRIES {
            return Err(refused("archive_too_large"));
        }
        if kind == EntryKind::Link {
            let target = entry.link_name().map_err(|_| refused("archive_link"))?.ok_or(refused("archive_link"))?;
            if target.as_os_str().as_encoded_bytes().contains(&b'\\') {
                return Err(refused("archive_link"));
            }
            // Resolve from the link’s folder without crossing the root that will be moved.
            let mut resolved: Vec<OsString> = parts[..parts.len() - 1].to_vec();
            for component in target.components() {
                match component {
                    Component::Normal(part) => resolved.push(part.to_os_string()),
                    Component::CurDir => {}
                    Component::ParentDir if resolved.len() > 1 => {
                        resolved.pop();
                    }
                    Component::ParentDir => return Err(refused("archive_link")),
                    Component::RootDir | Component::Prefix(_) => return Err(refused("archive_link")),
                }
            }
            // Under the top folder, not the top folder itself.
            if resolved.len() < 2 || resolved[0] != *top {
                return Err(refused("archive_link"));
            }
            self.links.insert(name, resolved.iter().collect());
        }
        // The size the entry is read by: a PAX `size` takes the header's place, and is the larger
        // one where they differ.
        let size = header.size().map_err(|_| refused("archive_entry_size"))?.max(entry.size());
        self.size = self.size.saturating_add(size);
        if self.size > LARGEST_UNPACKED {
            return Err(refused("archive_too_large"));
        }
        Ok(())
    }

    fn check_links_on_disk(&self, staging: &Path) -> Result<(), Fault> {
        self.check_links()?;
        for link in self.links.keys() {
            let resolved = staging.join(link).canonicalize().map_err(Fault::io("archive_link"))?;
            let target = resolved.strip_prefix(staging).ok();
            if target.and_then(|path| self.kinds.get(path)) != Some(&EntryKind::File) {
                return Err(Fault::new(InstallError::Failed, "archive_link"));
            }
        }
        Ok(())
    }

    /// Once every entry was read: each link leads, through other links at most, to a file of
    /// the archive.
    fn check_links(&self) -> Result<(), Fault> {
        for (link, first) in &self.links {
            let mut seen = HashSet::from([link]);
            let mut at = first;
            loop {
                match self.kinds.get(at) {
                    Some(EntryKind::File) => break,
                    Some(EntryKind::Link) if seen.len() < MAX_LINKS && seen.insert(at) => at = &self.links[at],
                    _ => return Err(Fault::new(InstallError::Failed, "archive_link")),
                }
            }
        }
        Ok(())
    }
}

/// The parts of a path in a tar.gz, when each is a plain name without a backslash: no `..`, no
/// `.` and no start at `/`.
fn plain_parts(path: &Path) -> Option<Vec<OsString>> {
    if path.as_os_str().as_encoded_bytes().contains(&b'\\') {
        return None;
    }
    path.components()
        .map(|component| match component {
            Component::Normal(part) => Some(part.to_os_string()),
            _ => None,
        })
        .collect()
}

/// Puts the unpacked new version in the place of the app's `folder`: the two trade places in one
/// step of the system, so that at every moment, a stop or a power cut included, the folder holds
/// one whole version, the old or the new. Afterwards the old version is where the new one was
/// unpacked, and goes at the next start. A failure leaves both where they were.
/// Fails when the app's `folder` holds, at its top, a name the new version at `unpacked` does not
/// have. The app's own files are the executable and the folders beside it, as the tar.gz has
/// them: something else there is the user's, and the trade would take it away with the old
/// version. Inside the folders both have, all is the app's, and the new version's replaces it.
fn holds_only_the_apps(folder: &Path, unpacked: &Path) -> Result<(), Fault> {
    for entry in std::fs::read_dir(folder).map_err(Fault::io("app_folder_read"))? {
        let name = entry.map_err(Fault::io("app_folder_read"))?.file_name();
        if std::fs::symlink_metadata(unpacked.join(&name)).is_err() {
            return Err(Fault::new(InstallError::HoldsOtherFiles, "app_folder_other_files"));
        }
    }
    Ok(())
}

fn swap_folder(unpacked: &Path, folder: &Path) -> Result<(), Fault> {
    let parent = folder.parent().ok_or(Fault::new(InstallError::Failed, "app_folder_parent"))?;
    exchange_folders(unpacked, folder).map_err(|error| {
        if trading_unsupported(&error) { Fault::new(InstallError::NotReplaceable, "app_folder_exchange") } else { Fault::io("app_folder_exchange")(error) }
    })?;
    // The new version was written to the disk before; this writes the trade. A failure here
    // leaves the trade made: the new version runs, and the log tells it.
    sync_after(parent, "app_folder_sync");
    if let Some(staging) = unpacked.parent() {
        sync_after(staging, "archive_folder_sync");
    }
    Ok(())
}

/// Trades the places of two folders in one step (`renameat2` with `RENAME_EXCHANGE`).
#[cfg(target_os = "linux")]
fn exchange_folders(one: &Path, other: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput));
    let (one, other) = (c_path(one)?, c_path(other)?);
    // The system call itself, not the C library's wrapper, which older C libraries lack.
    // SAFETY: both paths are NUL-terminated and outlive the call; the folders are named from
    // the current directory's descriptor, which `AT_FDCWD` stands for.
    let result = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, one.as_ptr(), libc::AT_FDCWD, other.as_ptr(), libc::RENAME_EXCHANGE) };
    if result == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

/// Only Linux has the tar.gz copy, and the step that trades two folders.
#[cfg(not(target_os = "linux"))]
fn exchange_folders(_one: &Path, _other: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Whether the system or the drive cannot trade two folders in one step: an old kernel, or a
/// file system that does not do it (a network share, some removable drives).
fn trading_unsupported(error: &std::io::Error) -> bool {
    #[cfg(target_os = "linux")]
    if matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)) {
        return true;
    }
    error.kind() == std::io::ErrorKind::Unsupported
}

/// Whether two folders can trade places in `folder`, tried on two empty ones made there for it:
/// said before an install is fetched or unpacked, rather than once the app has ended.
fn folders_trade_in_one_step(folder: &Path) -> Result<(), Fault> {
    let probe = new_folder_in(folder, PROBE_PREFIX, "app_folder_probe").map_err(Fault::not_of_the_app_folder)?;
    let tried = std::fs::create_dir(probe.join("a"))
        .and_then(|()| std::fs::create_dir(probe.join("b")))
        .map_err(Fault::io("app_folder_probe"))
        .and_then(|()| {
            exchange_folders(&probe.join("a"), &probe.join("b")).map_err(|error| {
                if trading_unsupported(&error) { Fault::new(InstallError::NotReplaceable, "app_folder_exchange") } else { Fault::io("app_folder_probe")(error) }
            })
        });
    let _ = std::fs::remove_dir_all(&probe);
    tried
}

/// Removes the folder a tar.gz was unpacked into, which holds `unpacked`: the new version that
/// was not put in place.
fn remove_staging_of(unpacked: &Path) {
    if let Some(staging) = unpacked.parent() {
        let _ = std::fs::remove_dir_all(staging);
    }
}

/// Removes what tar.gz installs left beside the app's `folder`: the folders unpacked into, which
/// hold the new version that was not put in place or the old one after it was, and the folders
/// a check that the folders can trade places left.
fn remove_folder_leftovers(folder: &Path) {
    let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) else { return };
    remove_named(parent, &unpacking_prefix(name), Versioned::No, None);
    remove_named(parent, PROBE_PREFIX, Versioned::No, None);
}

fn channel_name(channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Stable => "stable",
        UpdateChannel::Beta => "beta",
    }
}

impl UpdateService for AppUpdater {
    fn current_version(&self) -> &str {
        &self.version
    }

    /// A copy that installs its updates, with a folder to fetch them into.
    fn can_self_update(&self) -> bool {
        self.install.mode() == UpdateMode::Install && self.folder.is_some()
    }

    fn check_for_update(&self, channel: UpdateChannel) -> UpdateCheckResult {
        self.check(Some(channel_name(channel)))
    }

    fn mode(&self) -> PlatformUpdateMode {
        match self.install.mode() {
            UpdateMode::Install => PlatformUpdateMode::Install,
            UpdateMode::Manual => PlatformUpdateMode::Manual,
            UpdateMode::PackageManager => PlatformUpdateMode::PackageManager(match &self.install {
                InstallKind::PackageManager(kind) => kind.clone(),
                _ => "unknown".to_owned(),
            }),
            UpdateMode::Disabled => PlatformUpdateMode::Disabled,
        }
    }

    fn install_kind(&self) -> &str {
        self.install.name()
    }

    fn fetch_update(&self, channel: UpdateChannel, version: &str, progress: &(dyn Fn(UpdateFetchProgress) + Sync), cancel: &AtomicBool) -> UpdateFetchResult {
        self.fetch(Some(channel_name(channel)), Some(version), progress, cancel)
    }

    fn install_update(&self, version: &str) -> UpdateInstallResult {
        match self.install_fetched(version) {
            Ok(()) => UpdateInstallResult::Ready { version: version.to_owned() },
            Err(error) => UpdateInstallResult::Failed { reason: error.code().to_owned() },
        }
    }
}

impl SoftwareUpdates for AppUpdater {
    fn check(&self, channel: &str) -> Value {
        match AppUpdater::check(self, Some(channel)) {
            // The channel that was asked goes with it: a screen takes an offer only for the
            // channel it shows now.
            UpdateCheckResult::Available { version, installable, .. } => {
                let asked = semver::Version::parse(&self.version).map(|current| update_channel(Some(channel), &current)).unwrap_or("stable");
                json!({ "is_update_available": true, "new_version": version, "channel": asked, "installable": installable })
            }
            UpdateCheckResult::UpToDate | UpdateCheckResult::Unavailable { .. } => no_update(),
        }
    }

    /// The native Updater page offers the channel's update. It does not list releases for the core.
    fn releases(&self, _channel: &str) -> Vec<Value> {
        Vec::new()
    }

    /// Nothing is downloaded or started: the answer is the one for an installer that could not
    /// be fetched, and the app stays as it is.
    fn install(&self, _target_version: Option<&str>, _channel: &str) -> UpdateOutcome {
        UpdateOutcome::DownloadFailed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn version(text: &str) -> semver::Version {
        semver::Version::parse(text).unwrap()
    }

    fn manifest(announced: &str) -> Vec<u8> {
        json!({
            "version": announced,
            "pub_date": "2026-12-01T00:00:00Z",
            "platforms": {
                "windows-x86_64": { "signature": "c2lnbmF0dXJl", "url": "https://github.com/kein5/astarot/releases/download/v9/ASTAROT-setup.exe" },
                "linux-x86_64": { "signature": "c2lnbmF0dXJl", "url": "https://github.com/kein5/astarot/releases/download/v9/ASTAROT.AppImage" },
            },
        })
        .to_string()
        .into_bytes()
    }

    /// An updater whose network is `answer`, and the addresses it asked.
    fn updater(current: &str, install: InstallKind, answer: Result<Vec<u8>, CheckError>) -> (AppUpdater, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&asked);
        let fetch: FetchManifest = Arc::new(move |url, _| {
            record.lock().unwrap().push(url.to_owned());
            answer.clone()
        });
        (AppUpdater::new(current, install, fetch), asked)
    }

    #[test]
    fn a_newer_version_is_offered_with_its_release_page() {
        let (updater, asked) = updater("0.8.0", InstallKind::WindowsInstaller, Ok(manifest("0.9.0")));
        assert_eq!(
            updater.check(Some("stable")),
            UpdateCheckResult::Available {
                version: "0.9.0".into(),
                notes_url: Some("https://github.com/kein5/astarot/releases/tag/v0.9.0".into()),
                installable: false,
            }
        );
        assert_eq!(*asked.lock().unwrap(), [STABLE_MANIFEST]);
        assert_eq!(
            SoftwareUpdates::check(&updater, "stable"),
            json!({ "is_update_available": true, "new_version": "0.9.0", "channel": "stable", "installable": false })
        );
    }

    #[test]
    fn the_same_or_an_older_version_means_up_to_date() {
        for announced in ["0.8.0", "0.7.9", "v0.8.0"] {
            let (updater, _) = updater("0.8.0", InstallKind::LinuxArchive, Ok(manifest(announced)));
            assert_eq!(updater.check(Some("stable")), UpdateCheckResult::UpToDate, "{announced}");
        }
        // A beta newer than the latest stable release is not offered that release.
        let (updater, _) = updater("0.9.0-beta.2", InstallKind::AppImage, Ok(manifest("0.8.0")));
        assert_eq!(updater.check(Some("stable")), UpdateCheckResult::UpToDate);
        assert_eq!(SoftwareUpdates::check(&updater, "stable"), no_update());
    }

    #[test]
    fn the_channel_named_is_asked_and_otherwise_the_builds_own() {
        assert_eq!(channel_of(&version("0.8.0")), "stable");
        assert_eq!(channel_of(&version("0.9.0-beta.1")), "beta");
        assert_eq!(update_channel(None, &version("0.9.0-preview.1")), "beta");
        assert_eq!(update_channel(None, &version("0.9.0+build.1")), "stable");
        assert_eq!(update_channel(Some("beta"), &version("0.8.0")), "beta");
        assert_eq!(update_channel(Some("stable"), &version("0.9.0-beta.1")), "stable");
        assert_eq!(update_channel(Some("nightly"), &version("0.9.0-beta.1")), "beta");
        assert_eq!(update_channel(None, &version("0.8.0")), "stable");

        let (on_beta, asked) = updater("0.9.0-beta.1", InstallKind::WindowsPortable, Ok(manifest("0.9.0-beta.2")));
        assert!(matches!(on_beta.check(None), UpdateCheckResult::Available { .. }));
        assert!(matches!(on_beta.check_for_update(UpdateChannel::Stable), UpdateCheckResult::Available { .. }));
        assert_eq!(*asked.lock().unwrap(), [BETA_MANIFEST, STABLE_MANIFEST]);
    }

    #[test]
    fn the_beta_channel_reads_the_stable_address_when_its_own_cannot_be_read() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&asked);
        let fetch: FetchManifest = Arc::new(move |url, _| {
            record.lock().unwrap().push(url.to_owned());
            if url == BETA_MANIFEST { Err(CheckError::Network) } else { Ok(manifest("0.8.0")) }
        });
        let updater = AppUpdater::new("0.8.0-beta.1", InstallKind::WindowsInstaller, fetch);
        assert_eq!(
            updater.check(None),
            UpdateCheckResult::Available {
                version: "0.8.0".into(),
                notes_url: Some("https://github.com/kein5/astarot/releases/tag/v0.8.0".into()),
                installable: false,
            }
        );
        assert_eq!(*asked.lock().unwrap(), [BETA_MANIFEST, STABLE_MANIFEST]);

        // The stable release it falls back to is still never an older one.
        let fetch: FetchManifest =
            Arc::new(|url, _| if url == BETA_MANIFEST { Err(CheckError::Forwarded) } else { Ok(manifest("0.7.0")) });
        let updater = AppUpdater::new("0.8.0-beta.1", InstallKind::WindowsInstaller, fetch);
        assert_eq!(updater.check(None), UpdateCheckResult::UpToDate);

        // The stable channel has nothing to fall back to, and both failing is told as the last.
        let (stable, asked) = updater_asked("0.8.0", Err(CheckError::Network));
        assert_eq!(stable.check(Some("stable")), UpdateCheckResult::Unavailable { reason: "update_check_network".into() });
        assert_eq!(*asked.lock().unwrap(), [STABLE_MANIFEST]);
        let (beta, asked) = updater_asked("0.8.0-beta.1", Err(CheckError::Network));
        assert_eq!(beta.check(None), UpdateCheckResult::Unavailable { reason: "update_check_network".into() });
        assert_eq!(*asked.lock().unwrap(), [BETA_MANIFEST, STABLE_MANIFEST]);
    }

    fn updater_asked(current: &str, answer: Result<Vec<u8>, CheckError>) -> (AppUpdater, Arc<Mutex<Vec<String>>>) {
        updater(current, InstallKind::WindowsInstaller, answer)
    }

    #[test]
    fn copies_that_do_not_update_themselves_never_reach_the_network() {
        for (install, reason) in [
            (InstallKind::Development, "development_build"),
            (InstallKind::PackageManager("deb".into()), "package_manager"),
            (InstallKind::Unsupported, "unsupported_install"),
        ] {
            let (updater, asked) = updater("0.8.0", install, Ok(manifest("9.9.9")));
            assert_eq!(updater.check(Some("stable")), UpdateCheckResult::Unavailable { reason: reason.into() });
            assert!(asked.lock().unwrap().is_empty(), "{reason}: nothing was asked");
            assert_eq!(SoftwareUpdates::check(&updater, "stable"), no_update());
        }
    }

    #[test]
    fn a_failed_check_is_told_by_its_step_and_offers_nothing() {
        for (answer, code) in [
            (Err(CheckError::Network), "update_check_network"),
            (Err(CheckError::Forwarded), "update_check_forwarded"),
            (Ok(b"<html>not json</html>".to_vec()), "update_check_manifest"),
            (Ok(json!({ "version": "one", "platforms": {} }).to_string().into_bytes()), "update_check_manifest"),
            (Ok(json!({ "version": "9.0.0", "platforms": {} }).to_string().into_bytes()), "update_check_no_platform"),
            (
                Ok(json!({ "version": "9.0.0", "platforms": { "windows-x86_64": { "url": "https://github.com/x", "signature": "" } } })
                    .to_string()
                    .into_bytes()),
                "update_check_no_platform",
            ),
        ] {
            let (updater, _) = updater("0.8.0", InstallKind::WindowsInstaller, answer);
            assert_eq!(updater.check(Some("stable")), UpdateCheckResult::Unavailable { reason: code.into() });
        }
    }

    #[test]
    fn the_legacy_release_list_and_install_requests_do_not_fetch_anything() {
        let (updater, asked) = updater("0.8.0", InstallKind::WindowsInstaller, Ok(manifest("0.9.0")));
        // Without a folder to fetch into, the copy does not update itself.
        assert!(!updater.can_self_update());
        assert_eq!(updater.current_version(), "0.8.0");
        // The core's endpoints for them: the Updater page installs, not the core.
        assert!(updater.releases("stable").is_empty());
        assert_eq!(updater.install(None, "stable"), UpdateOutcome::DownloadFailed);
        assert_eq!(updater.install(Some("0.9.0"), "beta"), UpdateOutcome::DownloadFailed);
        assert!(asked.lock().unwrap().is_empty(), "no legacy request reaches the network");
    }

    // ------------------------------------------------------------------ fetching and verifying

    /// A payload, a key made for these tests and the signatures it gave
    /// (`tests/fixtures/update_signature.json`). The payload is not an installer.
    struct Signed {
        key: String,
        payload: Vec<u8>,
        /// Signatures over the payload that name version 9.9.9, version 9.9.8, and no version.
        for_9_9_9: String,
        for_9_9_8: String,
        without_version: String,
    }

    fn signed() -> Signed {
        use base64::Engine;
        let fixture: Value = serde_json::from_str(include_str!("../tests/fixtures/update_signature.json")).expect("the fixture is JSON");
        let text = |name: &str| fixture[name].as_str().expect("a text of the fixture").to_owned();
        Signed {
            key: text("public_key"),
            payload: base64::engine::general_purpose::STANDARD.decode(text("payload")).expect("base64"),
            for_9_9_9: text("signature_9_9_9"),
            for_9_9_8: text("signature_9_9_8"),
            without_version: text("signature_without_version"),
        }
    }

    fn offer_of(signature: &str) -> Offer {
        Offer {
            version: version("9.9.9"),
            url: "https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe".to_owned(),
            signature: signature.to_owned(),
        }
    }

    /// A download that answers with `bytes`, announcing `total`, and the addresses it was asked.
    fn download(bytes: Vec<u8>, total: Option<u64>) -> (OpenDownload, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&asked);
        let open: OpenDownload = Arc::new(move |url, _| {
            record.lock().unwrap().push(url.to_owned());
            let body: Box<dyn Read + Send> = Box::new(std::io::Cursor::new(bytes.clone()));
            Ok((body, total))
        });
        (open, asked)
    }

    /// A process number Linux never gives: above the largest it can (2^22).
    const ENDED: u32 = 4_194_305;

    fn files_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn quiet(_: UpdateFetchProgress) {}

    #[test]
    fn a_file_whose_signature_holds_is_kept_under_its_name_and_nothing_else_is() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        // What an earlier fetch left is removed: the folder holds one verified file at most.
        std::fs::write(folder.path().join("ASTAROT_setup.exe.part"), b"half").unwrap();
        std::fs::write(folder.path().join("older.exe"), b"older").unwrap();
        let total = signed.payload.len() as u64;
        let (open, asked) = download(signed.payload.clone(), Some(total));
        let told = Mutex::new(Vec::new());
        let progress = |progress: UpdateFetchProgress| told.lock().unwrap().push(progress);

        let path = fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &progress, &AtomicBool::new(false)).expect("verified");

        assert_eq!(path, folder.path().join("ASTAROT_setup.exe"));
        assert_eq!(std::fs::read(&path).unwrap(), signed.payload);
        assert_eq!(files_in(folder.path()), ["ASTAROT_setup.exe"]);
        assert_eq!(*asked.lock().unwrap(), ["https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe"]);
        // The progress ends at the whole file, with the size the server announced.
        assert_eq!(told.lock().unwrap().last(), Some(&UpdateFetchProgress { received: total, total: Some(total) }));
    }

    #[test]
    fn a_file_that_was_changed_or_signed_for_another_version_is_not_kept() {
        let signed = signed();
        let fails = |offer: &Offer, key: &str, bytes: Vec<u8>| {
            let folder = tempfile::tempdir().unwrap();
            let (open, _) = download(bytes, None);
            let outcome = fetch_and_verify(offer, key, &open, folder.path(), &quiet, &AtomicBool::new(false));
            assert!(files_in(folder.path()).is_empty(), "nothing is left: {:?}", files_in(folder.path()));
            outcome
        };
        // One byte of the file changed.
        let mut changed = signed.payload.clone();
        changed[3] ^= 1;
        assert_eq!(fails(&offer_of(&signed.for_9_9_9), &signed.key, changed), Err(FetchError::Signature));
        // A validly signed file of another version, announced as 9.9.9.
        assert_eq!(fails(&offer_of(&signed.for_9_9_8), &signed.key, signed.payload.clone()), Err(FetchError::Signature));
        // A signature that names no version.
        assert_eq!(fails(&offer_of(&signed.without_version), &signed.key, signed.payload.clone()), Err(FetchError::Signature));
        // Signed with a key that is not the one checked against: the project's own key here.
        assert_eq!(fails(&offer_of(&signed.for_9_9_9), PUBLIC_KEY, signed.payload.clone()), Err(FetchError::Signature));
        // A signature or a key that cannot be read.
        assert_eq!(fails(&offer_of("c2lnbmF0dXJl"), &signed.key, signed.payload.clone()), Err(FetchError::Signature));
        assert_eq!(fails(&offer_of(&signed.for_9_9_9), "not a key", signed.payload.clone()), Err(FetchError::Signature));
        assert_eq!(FetchError::Signature.code(), "update_signature_invalid");
    }

    #[test]
    fn only_the_projects_own_release_download_of_the_offered_version_is_fetched() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let (open, asked) = download(signed.payload.clone(), None);
        for url in [
            "https://example.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe",
            "https://github.com/someone/astarot/releases/download/v9.9.9/ASTAROT_setup.exe",
            "https://github.com/kein5/astarot/releases/download/v9.9.8/ASTAROT_setup.exe",
            "https://github.com/kein5/astarot/releases/download/v9.9.9/../../evil.exe",
            "https://github.com/kein5/astarot/releases/download/v9.9.9/",
            "https://github.com/kein5/astarot/releases/download/v9.9.9/.hidden",
            "http://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe",
        ] {
            let offer = Offer { url: url.to_owned(), ..offer_of(&signed.for_9_9_9) };
            assert_eq!(release_file_name(&offer), None, "{url}");
            assert_eq!(fetch_and_verify(&offer, &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(false)), Err(FetchError::Rejected), "{url}");
        }
        assert!(asked.lock().unwrap().is_empty(), "none of them is asked for");
        assert_eq!(release_file_name(&offer_of(&signed.for_9_9_9)), Some("ASTAROT_setup.exe"));
        let appimage = Offer { url: "https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT-9.9.9-linux-x64-release.AppImage".to_owned(), ..offer_of("") };
        assert_eq!(release_file_name(&appimage), Some("ASTAROT-9.9.9-linux-x64-release.AppImage"));
    }

    #[test]
    fn a_fetch_that_is_stopped_or_breaks_off_leaves_nothing() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        // Stopped before the first read.
        let (open, _) = download(signed.payload.clone(), None);
        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(true)), Err(FetchError::Cancelled));
        assert!(files_in(folder.path()).is_empty());
        // Shorter than the server announced: a broken download, not a file to verify.
        let (open, _) = download(signed.payload.clone(), Some(signed.payload.len() as u64 + 1));
        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(false)), Err(FetchError::Download));
        // Announced larger than any update is: not started.
        let (open, _) = download(signed.payload.clone(), Some(LARGEST_UPDATE + 1));
        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(false)), Err(FetchError::Download));
        // The address could not be opened.
        let refused: OpenDownload = Arc::new(|_, _| Err(FetchError::Download));
        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &refused, folder.path(), &quiet, &AtomicBool::new(false)), Err(FetchError::Download));
        assert!(files_in(folder.path()).is_empty());
        assert_eq!(FetchError::Download.code(), "update_download_failed");
        assert_eq!(FetchError::Rejected.code(), "update_download_failed");
    }

    /// Bytes that set `stop` once they have all been read: a stop that comes after the last read.
    struct StopsAtTheEnd {
        bytes: std::io::Cursor<Vec<u8>>,
        stop: Arc<AtomicBool>,
    }

    impl Read for StopsAtTheEnd {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let read = self.bytes.read(buffer)?;
            if read == 0 {
                self.stop.store(true, Ordering::SeqCst);
            }
            Ok(read)
        }
    }

    #[test]
    fn a_stop_after_the_last_read_still_leaves_nothing() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (bytes, at_the_end) = (signed.payload.clone(), Arc::clone(&stop));
        let open: OpenDownload = Arc::new(move |_, _| {
            let body: Box<dyn Read + Send> = Box::new(StopsAtTheEnd { bytes: std::io::Cursor::new(bytes.clone()), stop: Arc::clone(&at_the_end) });
            Ok((body, None))
        });

        assert_eq!(fetch_and_verify(&offer_of(&signed.for_9_9_9), &signed.key, &open, folder.path(), &quiet, &stop), Err(FetchError::Cancelled));
        assert!(files_in(folder.path()).is_empty(), "nothing is left: {:?}", files_in(folder.path()));
    }

    /// Bytes that never come: each read says that it waits, waits until the connection is told
    /// to stop, and then fails as the transport's reads do. A stop that never reaches it ends
    /// the read after ten seconds and is noted in `gave_up`.
    struct WaitsForTheStop {
        stop: Cancel,
        reading: std::sync::mpsc::Sender<()>,
        gave_up: Arc<AtomicBool>,
    }

    impl Read for WaitsForTheStop {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.reading.send(());
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !self.stop.is_cancelled() {
                if std::time::Instant::now() >= until {
                    self.gave_up.store(true, Ordering::SeqCst);
                    return Err(std::io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(std::io::ErrorKind::ConnectionAborted.into())
        }
    }

    #[test]
    fn a_stop_ends_a_read_that_waits_and_is_told_as_a_stop() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let (reading, is_reading) = std::sync::mpsc::channel();
        let reading = std::sync::Mutex::new(reading);
        let gave_up = Arc::new(AtomicBool::new(false));
        let noted = Arc::clone(&gave_up);
        let open: OpenDownload = Arc::new(move |_, stop| {
            let body: Box<dyn Read + Send> = Box::new(WaitsForTheStop { stop: stop.clone(), reading: reading.lock().unwrap().clone(), gave_up: Arc::clone(&noted) });
            Ok((body, None))
        });
        let offer = offer_of(&signed.for_9_9_9);
        let stop = AtomicBool::new(false);

        let outcome = std::thread::scope(|scope| {
            let fetch = scope.spawn(|| fetch_and_verify(&offer, &signed.key, &open, folder.path(), &quiet, &stop));
            is_reading.recv_timeout(Duration::from_secs(10)).expect("the fetch waits in a read");
            stop.store(true, Ordering::SeqCst);
            fetch.join().unwrap()
        });

        // The read that waited ended through the connection's stop, and it is a stop that is
        // told: not a download that broke, nor the read's own ten seconds.
        assert_eq!(outcome, Err(FetchError::Cancelled));
        assert!(!gave_up.load(Ordering::SeqCst), "the stop reached the read that waited");
        assert!(files_in(folder.path()).is_empty(), "nothing is left: {:?}", files_in(folder.path()));
        // An opening that the stop broke off is a stop too.
        let refused: OpenDownload = Arc::new(|_, _| Err(FetchError::Download));
        assert_eq!(fetch_and_verify(&offer, &signed.key, &refused, folder.path(), &quiet, &AtomicBool::new(true)), Err(FetchError::Cancelled));
    }

    /// Bytes whose first read waits until `go` is sent.
    struct WaitsToStart {
        bytes: std::io::Cursor<Vec<u8>>,
        go: Option<std::sync::mpsc::Receiver<()>>,
    }

    impl Read for WaitsToStart {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if let Some(go) = self.go.take() {
                let _ = go.recv();
            }
            self.bytes.read(buffer)
        }
    }

    #[test]
    fn a_second_fetch_into_the_folder_waits_for_the_first() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let (go, wait) = std::sync::mpsc::channel();
        let (opened, first_opened) = std::sync::mpsc::channel();
        let wait = Arc::new(Mutex::new(Some(wait)));
        let asked = Arc::new(Mutex::new(0));
        let (bytes, count) = (signed.payload.clone(), Arc::clone(&asked));
        // The first download waits to be let go; the ones after it answer at once.
        let open: OpenDownload = Arc::new(move |_, _| {
            *count.lock().unwrap() += 1;
            let _ = opened.send(());
            let body: Box<dyn Read + Send> = Box::new(WaitsToStart { bytes: std::io::Cursor::new(bytes.clone()), go: wait.lock().unwrap().take() });
            Ok((body, None))
        });
        let offer = offer_of(&signed.for_9_9_9);

        std::thread::scope(|scope| {
            let fetch = || fetch_and_verify(&offer, &signed.key, &open, folder.path(), &quiet, &AtomicBool::new(false));
            let first = scope.spawn(fetch);
            first_opened.recv_timeout(Duration::from_secs(10)).expect("the first fetch opens its download");
            let second = scope.spawn(fetch);
            // The second has not opened its download while the first reads.
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(*asked.lock().unwrap(), 1);
            go.send(()).unwrap();
            assert_eq!(first.join().unwrap(), Ok(folder.path().join("ASTAROT_setup.exe")));
            assert_eq!(second.join().unwrap(), Ok(folder.path().join("ASTAROT_setup.exe")));
        });
        assert_eq!(*asked.lock().unwrap(), 2);
        assert_eq!(files_in(folder.path()), ["ASTAROT_setup.exe"]);
        assert_eq!(std::fs::read(folder.path().join("ASTAROT_setup.exe")).unwrap(), signed.payload);
    }

    #[test]
    fn a_stop_while_the_manifest_is_read_again_is_told_as_a_stop() {
        let folder = tempfile::tempdir().unwrap();
        let (asked, is_asked) = std::sync::mpsc::channel();
        let asked = Mutex::new(asked);
        let (reached, was_reached) = std::sync::mpsc::channel();
        let reached = Mutex::new(reached);
        // A manifest that does not come: its read waits until its connection is told to stop,
        // as the transport's does, and says whether the stop reached it within ten seconds.
        let fetch: FetchManifest = Arc::new(move |_, stop| {
            let _ = asked.lock().unwrap().send(());
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !stop.is_cancelled() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = reached.lock().unwrap().send(stop.is_cancelled());
            Err(CheckError::Network)
        });
        let installer = if cfg!(windows) { InstallKind::WindowsInstaller } else { InstallKind::AppImage };
        let updater = AppUpdater::new("0.8.0", installer, fetch).with_folder(folder.path().join("updates"));
        let stop = AtomicBool::new(false);

        let outcome = std::thread::scope(|scope| {
            let fetching = scope.spawn(|| updater.fetch(Some("stable"), None, &quiet, &stop));
            is_asked.recv_timeout(Duration::from_secs(10)).expect("the manifest is asked for");
            stop.store(true, Ordering::SeqCst);
            fetching.join().unwrap()
        });

        // Told at once, as a stop: not as a check that failed once the network gave up.
        assert_eq!(outcome, UpdateFetchResult::Cancelled);
        // And the manifest's read was told to stop too: it does not go on behind the stop.
        assert_eq!(was_reached.recv_timeout(Duration::from_secs(15)), Ok(true));
    }

    /// A manifest that offers the fixture's file as version 9.9.9, as this app's own file and as
    /// the Tauri shell's.
    fn signed_manifest(signature: &str) -> Vec<u8> {
        let entry = json!({ "signature": signature, "url": "https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe" });
        json!({
            "version": "9.9.9",
            "platforms": { "windows-x86_64": entry, "linux-x86_64": entry, WINDOWS_INSTALLER_TARGET: entry, APPIMAGE_TARGET: entry },
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn a_release_without_this_apps_own_file_is_offered_to_get_by_hand_and_nothing_is_fetched() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("updates");
        // The Tauri shell's files only: the installer and the AppImage that start the other app.
        let entry = json!({ "signature": signed.for_9_9_9, "url": "https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT_setup.exe" });
        let tauri_only = json!({ "version": "9.9.9", "platforms": { "windows-x86_64": entry, "linux-x86_64": entry, "windows-x86_64-nsis": entry, "linux-x86_64-appimage": entry } })
            .to_string()
            .into_bytes();
        for install in [InstallKind::WindowsInstaller, InstallKind::AppImage, InstallKind::LinuxArchive] {
            let (updater, _) = updater("0.8.0", install.clone(), Ok(tauri_only.clone()));
            let (open, asked) = download(signed.payload.clone(), None);
            let updater = updater.with_download(open, &signed.key).with_folder(kept.clone());
            // Offered, with its release page, as one to get by hand.
            assert_eq!(
                updater.check(Some("stable")),
                UpdateCheckResult::Available { version: "9.9.9".into(), notes_url: Some("https://github.com/kein5/astarot/releases/tag/v9.9.9".into()), installable: false },
                "{install:?}"
            );
            // There is no file of this app's own to fetch: nothing is downloaded.
            if install == InstallKind::LinuxArchive && !updater.replaceable(&AtomicBool::new(false)).is_ok() {
                continue;
            }
            assert_eq!(
                updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false)),
                UpdateFetchResult::Failed { reason: "update_not_installable".to_owned() },
                "{install:?}"
            );
            // A fetch of the version before learns of the one out now, as one to get by hand.
            assert_eq!(
                updater.fetch_update(UpdateChannel::Stable, "9.9.8", &quiet, &AtomicBool::new(false)),
                UpdateFetchResult::Changed { version: "9.9.9".into(), installable: false },
                "{install:?}"
            );
            assert!(asked.lock().unwrap().is_empty(), "{install:?}");
        }

        // With this app's own file it is installable here; a copy updated by hand never is.
        let (updater, _) = updater("0.8.0", InstallKind::WindowsInstaller, Ok(signed_manifest(&signed.for_9_9_9)));
        let updater = updater.with_folder(kept.clone());
        assert!(matches!(updater.check(Some("stable")), UpdateCheckResult::Available { installable: true, .. }));
        let (updater, _) = self::updater("0.8.0", InstallKind::WindowsPortable, Ok(signed_manifest(&signed.for_9_9_9)));
        assert!(matches!(updater.with_folder(kept).check(Some("stable")), UpdateCheckResult::Available { installable: false, .. }));
        // A release with this app's own file only is still offered to a copy updated by hand.
        let own_only = json!({ "version": "9.9.9", "platforms": { WINDOWS_INSTALLER_TARGET: entry } }).to_string().into_bytes();
        let (updater, _) = self::updater("0.8.0", InstallKind::WindowsPortable, Ok(own_only));
        assert!(matches!(updater.check(Some("stable")), UpdateCheckResult::Available { installable: false, .. }));
    }

    #[test]
    fn the_updater_fetches_what_its_check_offers_and_only_where_it_can_replace_itself() {
        let signed = signed();
        let folder = tempfile::tempdir().unwrap();
        let kept = folder.path().join("updates");
        let installer = if cfg!(windows) { InstallKind::WindowsInstaller } else { InstallKind::AppImage };
        let with = |install: InstallKind, current: &str| {
            let (updater, _) = updater(current, install, Ok(signed_manifest(&signed.for_9_9_9)));
            let (open, asked) = download(signed.payload.clone(), None);
            (updater.with_download(open, &signed.key).with_folder(kept.clone()), asked)
        };

        let (updater, asked) = with(installer.clone(), "0.8.0");
        assert_eq!(updater.mode(), PlatformUpdateMode::Install);
        let fetched = updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false));
        assert!(kept_in(&fetched, &kept, "ASTAROT_setup.exe"), "{fetched:?}");
        assert_eq!(asked.lock().unwrap().len(), 1);
        // A copy with a folder to fetch into installs what it fetched.
        assert!(updater.can_self_update());

        // Another version is out than the one offered: nothing is fetched, and it is told.
        let (updater, asked) = with(installer.clone(), "0.8.0");
        assert_eq!(updater.fetch_update(UpdateChannel::Stable, "9.9.8", &quiet, &AtomicBool::new(false)), UpdateFetchResult::Changed { version: "9.9.9".to_owned(), installable: true });
        assert!(asked.lock().unwrap().is_empty());

        // Nothing newer: nothing is fetched.
        let (updater, asked) = with(installer.clone(), "9.9.9");
        assert_eq!(updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false)), UpdateFetchResult::UpToDate);
        assert!(asked.lock().unwrap().is_empty());

        // A stop is told as one, and is no failure.
        let (updater, _) = with(installer.clone(), "0.8.0");
        assert_eq!(updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(true)), UpdateFetchResult::Cancelled);

        // A copy the user updates by hand, or a package manager updates, fetches nothing.
        let by_hand = if cfg!(windows) { InstallKind::WindowsPortable } else { InstallKind::AppImageReadOnly };
        for (install, mode) in [
            (by_hand, PlatformUpdateMode::Manual),
            (InstallKind::PackageManager("deb".to_owned()), PlatformUpdateMode::PackageManager("deb".to_owned())),
            (InstallKind::Development, PlatformUpdateMode::Disabled),
        ] {
            let (updater, asked) = with(install, "0.8.0");
            assert_eq!(updater.mode(), mode);
            assert_eq!(updater.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false)), UpdateFetchResult::Failed { reason: "update_unsupported".to_owned() });
            assert!(asked.lock().unwrap().is_empty());
        }

        // Without a folder of its own the updater fetches nothing either.
        let (bare, _) = self::updater("0.8.0", installer, Ok(signed_manifest(&signed.for_9_9_9)));
        assert_eq!(bare.fetch_update(UpdateChannel::Stable, "9.9.9", &quiet, &AtomicBool::new(false)), UpdateFetchResult::Failed { reason: "update_unsupported".to_owned() });
    }

    #[test]
    fn the_release_key_reads_as_a_minisign_key() {
        let text = text_of_base64(PUBLIC_KEY).expect("base64 of a text");
        assert!(PublicKey::decode(&text).is_ok());
        // The file's hosts are among the ones a check may be forwarded through.
        for host in DOWNLOAD_HOSTS {
            assert!(MANIFEST_HOSTS.contains(&host));
        }
    }

    #[test]
    fn the_install_kind_follows_what_is_beside_the_binary() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("astarot-app");
        assert_eq!(detect_install(&exe, None, true), InstallKind::Development);
        assert_eq!(detect_install(Path::new(""), None, false), InstallKind::Unsupported);

        if cfg!(windows) {
            assert_eq!(detect_install(&exe, None, false), InstallKind::WindowsPortable);
            std::fs::write(dir.path().join("uninstall.exe"), b"").unwrap();
            assert_eq!(detect_install(&exe, None, false), InstallKind::WindowsInstaller);
        } else if cfg!(target_os = "linux") {
            assert_eq!(detect_install(&exe, None, false), InstallKind::LinuxArchive);
            let appimage = dir.path().join("ASTAROT.AppImage");
            std::fs::write(&appimage, b"").unwrap();
            assert_eq!(detect_install(&exe, Some(&appimage), false), InstallKind::AppImage);
            // An AppImage named by the variable that is not there is not one.
            assert_eq!(detect_install(&exe, Some(&dir.path().join("gone.AppImage")), false), InstallKind::LinuxArchive);
            std::fs::write(dir.path().join("package-manager"), b"deb\n").unwrap();
            assert_eq!(detect_install(&exe, Some(&appimage), false), InstallKind::PackageManager("deb".into()));
            std::fs::write(dir.path().join("package-manager"), b"something").unwrap();
            assert_eq!(detect_install(&exe, None, false), InstallKind::PackageManager("unknown".into()));
        }
    }

    #[test]
    fn each_install_kind_reads_its_platform_or_none() {
        assert_eq!(InstallKind::WindowsInstaller.target(), Some("windows-x86_64"));
        assert_eq!(InstallKind::WindowsPortable.target(), Some("windows-x86_64"));
        assert_eq!(InstallKind::AppImageReadOnly.target(), Some("linux-x86_64"));
        assert_eq!(InstallKind::AppImage.mode(), UpdateMode::Install);
        assert_eq!(InstallKind::PackageManager("rpm".into()).target(), None);
        assert_eq!(InstallKind::Development.target(), None);
        // The tar.gz installs its update too. It learns of a version as every Linux copy does.
        assert_eq!(InstallKind::LinuxArchive.mode(), UpdateMode::Install);
        assert_eq!(InstallKind::LinuxArchive.target(), Some("linux-x86_64"));
        assert_eq!(InstallKind::WindowsPortable.mode(), UpdateMode::Manual);
        assert_eq!(InstallKind::AppImageReadOnly.mode(), UpdateMode::Manual);
        // Each copy that installs its updates does so from a file only this app reads, never from
        // the Tauri shell's: neither the key the shell reads nor one with its installer's name.
        assert_eq!(InstallKind::WindowsInstaller.own_target(), Some(WINDOWS_INSTALLER_TARGET));
        assert_eq!(InstallKind::AppImage.own_target(), Some(APPIMAGE_TARGET));
        assert_eq!(InstallKind::LinuxArchive.own_target(), Some(ARCHIVE_TARGET));
        for kind in [InstallKind::WindowsPortable, InstallKind::AppImageReadOnly, InstallKind::PackageManager("deb".into()), InstallKind::Development, InstallKind::Unsupported] {
            assert_eq!(kind.own_target(), None, "{kind:?}");
        }
        let tauri_reads = |key: &str| {
            ["windows-x86_64", "linux-x86_64"].iter().any(|system| key == *system || ["nsis", "msi", "appimage", "deb", "rpm", "app"].iter().any(|installer| key == format!("{system}-{installer}")))
        };
        for own in [WINDOWS_INSTALLER_TARGET, APPIMAGE_TARGET, ARCHIVE_TARGET] {
            assert!(!tauri_reads(own), "{own}");
        }
    }

    // ------------------------------------------------------------------ installing

    /// A release file of the install fixture (`tests/fixtures/update_install.json`): its bytes,
    /// and its signature for version 9.9.9 by a key made for these tests.
    struct Release {
        key: String,
        payload: Vec<u8>,
        signature: String,
    }

    fn release(name: &str) -> Release {
        use base64::Engine;
        let fixture: Value = serde_json::from_str(include_str!("../tests/fixtures/update_install.json")).expect("the fixture is JSON");
        let entry = &fixture[name];
        Release {
            key: fixture["public_key"].as_str().expect("the key").to_owned(),
            payload: base64::engine::general_purpose::STANDARD.decode(entry["payload"].as_str().expect("a payload")).expect("base64"),
            signature: entry["signature"].as_str().expect("a signature").to_owned(),
        }
    }

    /// A manifest that offers `release` as version 9.9.9, published as `file` for every platform.
    fn release_manifest(release: &Release, file: &str) -> Vec<u8> {
        let entry = json!({ "signature": release.signature, "url": format!("https://github.com/kein5/astarot/releases/download/v9.9.9/{file}") });
        json!({ "version": "9.9.9", "platforms": { WINDOWS_INSTALLER_TARGET: entry, APPIMAGE_TARGET: entry, ARCHIVE_TARGET: entry } }).to_string().into_bytes()
    }

    /// An updater of `install`, placed at `place`, whose download answers with `release`, and the
    /// addresses its download was asked.
    fn installing(install: InstallKind, place: InstallPlace, release: &Release, manifest: Vec<u8>, updates: &Path) -> (AppUpdater, Arc<Mutex<Vec<String>>>) {
        let (updater, _) = updater("0.8.0", install, Ok(manifest));
        let (open, asked) = download(release.payload.clone(), None);
        (updater.with_download(open, &release.key).with_folder(updates.to_path_buf()).with_place(place), asked)
    }

    /// An updater of `install`, placed at `place`, that fetched and verified `release`, published
    /// as `file` of version 9.9.9, into `updates`.
    fn fetched(install: InstallKind, place: InstallPlace, release: &Release, file: &str, updates: &Path) -> AppUpdater {
        let (updater, _) = installing(install, place, release, release_manifest(release, file), updates);
        let outcome = updater.fetch(Some("stable"), Some("9.9.9"), &quiet, &AtomicBool::new(false));
        assert!(kept_in(&outcome, updates, file), "{outcome:?}");
        updater
    }

    /// Whether `outcome` is a verified fetch of 9.9.9, kept as `file` in a folder of its run's
    /// own in `updates`, with the mark of an update.
    fn kept_in(outcome: &UpdateFetchResult, updates: &Path, file: &str) -> bool {
        matches!(outcome, UpdateFetchResult::Verified { version, path }
            if version == "9.9.9"
                && path.file_name() == Some(OsStr::new(file))
                && path.parent().and_then(Path::parent) == Some(updates)
                && path.parent().is_some_and(marked_by_an_update))
    }

    /// The file `updater` fetched and verified last.
    fn fetched_file(updater: &AppUpdater) -> PathBuf {
        lock(&updater.verified).as_ref().expect("a verified fetch").path.clone()
    }

    /// The updater of the next start: the same copy, with nothing fetched in this run.
    fn next_start(install: InstallKind, place: InstallPlace, updates: &Path, temp: &Path) -> AppUpdater {
        let (open, _) = download(Vec::new(), None);
        let (fresh, _) = updater("9.9.9", install, Ok(Vec::new()));
        let (launch, _) = recording_launch();
        fresh.with_download(open, "").with_folder(updates.to_path_buf()).with_place(place).with_installer_launch(launch, temp.to_path_buf())
    }

    /// Changes one byte of the file a fetch kept.
    fn tamper_with(path: &Path) {
        let mut bytes = std::fs::read(path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        std::fs::write(path, bytes).unwrap();
    }

    /// Whether `folder` refused a write after it was made read-only. A test run with the right to
    /// write anywhere (root) cannot see the refusal.
    #[cfg(unix)]
    fn refuses_writes(folder: &Path) -> bool {
        !directory_is_writable(folder)
    }

    /// The installers started, with their contents and arguments.
    type Started = Arc<Mutex<Vec<(PathBuf, Vec<u8>, OsString)>>>;

    fn recording_launch() -> (LaunchInstaller, Started) {
        let started: Started = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&started);
        let launch: LaunchInstaller = Arc::new(move |installer, parameters| {
            record.lock().unwrap().push((installer.to_path_buf(), std::fs::read(installer).unwrap(), parameters.to_owned()));
            Ok(())
        });
        (launch, started)
    }

    /// The folders an install copied the installer into, in `temp`.
    fn installer_folders(temp: &Path) -> Vec<String> {
        files_in(temp).into_iter().filter(|name| made_by_an_update(OsStr::new(name), INSTALLER_FOLDER_PREFIX, Versioned::Yes)).collect()
    }

    #[test]
    fn the_installers_arguments_are_the_shipping_updaters() {
        // The cases of `tauri-plugin-updater`'s own test of the quoting (2.14.1), which the
        // shipping updater passes after `/ARGS`.
        for (argument, quoted) in [
            ("something", "something"),
            ("--flag", "--flag"),
            ("--empty=", "--empty="),
            ("--arg=value", "--arg=value"),
            ("some space", "\"some space\""),
            ("--arg value", "\"--arg value\""),
            ("--arg=unwrapped space", "\"--arg=unwrapped space\""),
            ("--arg=\"wrapped\"", "--arg=\\\"wrapped\\\""),
            ("--arg=\"wrapped space\"", "\"--arg=\\\"wrapped space\\\"\""),
            ("--arg=midword\"wrapped space\"", "\"--arg=midword\\\"wrapped space\\\"\""),
            ("", "\"\""),
            // A `/` would start an option of the installer's own.
            ("/flag", "\"/flag\""),
            // Backslashes stay as they are, except before a quote.
            (r"C:\Users\Some User\", r#""C:\Users\Some User\\""#),
            (r"a\b", r"a\b"),
        ] {
            assert_eq!(installer_argument(argument), quoted, "{argument}");
        }
        assert_eq!(installer_parameters(Vec::<String>::new()), "/P /UPDATE /R /ARGS");
        assert_eq!(installer_parameters(["--minimized", "some space"]), "/P /UPDATE /R /ARGS --minimized \"some space\"");
    }

    #[test]
    fn the_windows_installer_runs_from_a_copy_of_its_own_once_the_app_has_ended() {
        let release = release("installer");
        let folder = tempfile::tempdir().unwrap();
        let temp = folder.path().join("temp");
        std::fs::create_dir(&temp).unwrap();
        std::fs::write(temp.join("someone-elses"), b"kept").unwrap();
        // Named as the updater's start their names, but not by it.
        std::fs::create_dir(temp.join("astarot-update-notes")).unwrap();
        std::fs::create_dir(temp.join("astarot-update-9.9.9-backup")).unwrap();
        let (launch, started) = recording_launch();
        let updates = folder.path().join("updates");
        let updater = fetched(InstallKind::WindowsInstaller, InstallPlace::default(), &release, "ASTAROT_9.9.9_x64-setup.exe", &updates).with_installer_launch(launch, temp.clone());

        // Nothing runs while the app does: the installer waits in a folder of its own.
        assert_eq!(updater.install_fetched("9.9.9"), Ok(()));
        assert!(started.lock().unwrap().is_empty());
        let staged = installer_folders(&temp);
        assert_eq!(staged.len(), 1, "{staged:?}");
        assert!(staged[0].starts_with("astarot-update-9.9.9-"), "{staged:?}");
        let installer = temp.join(&staged[0]).join("ASTAROT_9.9.9_x64-setup.exe");
        assert_eq!(std::fs::read(&installer).unwrap(), release.payload);

        // Once the app has ended, it starts with the shipping updater's arguments, and this run's
        // for the new run.
        let arguments = [OsString::from("--minimized"), OsString::from(r"C:\Users\Some User\notes.txt")];
        assert_eq!(updater.finish_install(&arguments), Finish::InstallerStarted);
        let expected = OsString::from(r#"/P /UPDATE /R /ARGS --minimized "C:\Users\Some User\notes.txt""#);
        assert_eq!(*started.lock().unwrap(), [(installer, release.payload.clone(), expected)]);
        // It starts once.
        assert_eq!(updater.finish_install(&arguments), Finish::Nothing);
        assert_eq!(started.lock().unwrap().len(), 1);

        // While this run holds what it fetched, nothing of it is cleared.
        updater.clean_up();
        assert_eq!(installer_folders(&temp).len(), 1);
        // What it ran from goes at the next start, with the file the fetch kept, and nothing else
        // in the folder.
        next_start(InstallKind::WindowsInstaller, InstallPlace::default(), &updates, &temp).clean_up();
        assert_eq!(files_in(&temp), ["astarot-update-9.9.9-backup", "astarot-update-notes", "someone-elses"]);
        assert!(files_in(&updates).is_empty());
    }

    #[test]
    fn an_installer_that_does_not_start_or_is_dropped_leaves_nothing_behind() {
        let release = release("installer");
        let folder = tempfile::tempdir().unwrap();
        let temp = folder.path().join("temp");
        std::fs::create_dir(&temp).unwrap();
        let updates = folder.path().join("updates");

        // The shell could not start it: the app starts again as it was, and says so.
        let refused: LaunchInstaller = Arc::new(|_, _| Err(std::io::Error::from(std::io::ErrorKind::NotFound)));
        let updater = fetched(InstallKind::WindowsInstaller, InstallPlace::default(), &release, "ASTAROT_9.9.9_x64-setup.exe", &updates).with_installer_launch(refused, temp.clone());
        assert_eq!(updater.install_fetched("9.9.9"), Ok(()));
        assert_eq!(updater.finish_install(&[]), Finish::Failed { step: "installer_start" });
        assert!(installer_folders(&temp).is_empty());

        // The copy changed, or went, while the app was ending: it does not start.
        for change in [tamper_with as fn(&Path), |path: &Path| std::fs::remove_file(path).unwrap()] {
            let (launch, started) = recording_launch();
            let updater = fetched(InstallKind::WindowsInstaller, InstallPlace::default(), &release, "ASTAROT_9.9.9_x64-setup.exe", &updates).with_installer_launch(launch, temp.clone());
            assert_eq!(updater.install_fetched("9.9.9"), Ok(()));
            let staged = installer_folders(&temp);
            assert_eq!(staged.len(), 1, "{staged:?}");
            change(&temp.join(&staged[0]).join("ASTAROT_9.9.9_x64-setup.exe"));
            assert_eq!(updater.finish_install(&[]), Finish::Failed { step: "installer_changed" });
            assert!(started.lock().unwrap().is_empty());
            assert!(installer_folders(&temp).is_empty());
        }

        // The restart did not come: what was put aside for it is dropped.
        let (launch, started) = recording_launch();
        let updater = fetched(InstallKind::WindowsInstaller, InstallPlace::default(), &release, "ASTAROT_9.9.9_x64-setup.exe", &updates).with_installer_launch(launch, temp.clone());
        assert_eq!(updater.install_fetched("9.9.9"), Ok(()));
        // An install asked again takes the place of the one before, and leaves one copy.
        assert_eq!(updater.install_fetched("9.9.9"), Ok(()));
        assert_eq!(installer_folders(&temp).len(), 1);
        assert!(updater.discard_pending());
        assert!(installer_folders(&temp).is_empty());
        assert_eq!(updater.finish_install(&[]), Finish::Nothing);
        assert!(started.lock().unwrap().is_empty());
        assert!(!updater.discard_pending());
    }

    #[test]
    fn only_the_file_the_fetch_verified_is_installed() {
        let folder = tempfile::tempdir().unwrap();
        let temp = folder.path().join("temp");
        std::fs::create_dir(&temp).unwrap();
        let updates = folder.path().join("updates");
        let installer = release("installer");

        // Nothing was fetched, or another version was.
        let (launch, started) = recording_launch();
        let (updater, _) = installing(InstallKind::WindowsInstaller, InstallPlace::default(), &installer, release_manifest(&installer, "setup.exe"), &updates);
        let updater = updater.with_installer_launch(launch.clone(), temp.clone());
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::NotFetched));
        let updater = fetched(InstallKind::WindowsInstaller, InstallPlace::default(), &installer, "setup.exe", &updates).with_installer_launch(launch.clone(), temp.clone());
        assert_eq!(updater.install_fetched("9.9.8"), Err(InstallError::NotFetched));

        // The file was changed after its fetch: its signature says so, and nothing is copied.
        tamper_with(&fetched_file(&updater));
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::Signature));
        assert!(installer_folders(&temp).is_empty());

        // The file is gone from where the page showed it: it is fetched again, not installed
        // again, and what the fetch verified is forgotten.
        let updater = fetched(InstallKind::WindowsInstaller, InstallPlace::default(), &installer, "setup.exe", &updates).with_installer_launch(launch.clone(), temp.clone());
        std::fs::remove_file(fetched_file(&updater)).unwrap();
        assert_eq!(updater.install_update("9.9.9"), UpdateInstallResult::Failed { reason: "update_fetched_file_gone".to_owned() });
        assert!(lock(&updater.verified).is_none());
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::NotFetched));
        assert!(installer_folders(&temp).is_empty());

        // A file signed for the release that is not an installer is not run.
        let appimage = release("appimage");
        let updater = fetched(InstallKind::WindowsInstaller, InstallPlace::default(), &appimage, "setup.exe", &updates).with_installer_launch(launch, temp.clone());
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::Failed));
        assert!(installer_folders(&temp).is_empty());
        assert_eq!(updater.finish_install(&[]), Finish::Nothing);
        assert!(started.lock().unwrap().is_empty());

        // A copy that does not install its updates installs nothing.
        let (updater, _) = installing(InstallKind::WindowsPortable, InstallPlace::default(), &installer, release_manifest(&installer, "setup.exe"), &updates);
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::Unsupported));
        assert_eq!(updater.install_update("9.9.9"), UpdateInstallResult::Failed { reason: "update_unsupported".to_owned() });
    }

    #[cfg(unix)]
    #[test]
    fn an_appimage_is_replaced_in_one_rename_and_keeps_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let release = release("appimage");
        let folder = tempfile::tempdir().unwrap();
        let apps = folder.path().join("Applications");
        std::fs::create_dir(&apps).unwrap();
        let appimage = apps.join("ASTAROT.AppImage");
        std::fs::write(&appimage, b"\x7fELF old").unwrap();
        std::fs::set_permissions(&appimage, std::fs::Permissions::from_mode(0o750)).unwrap();
        // Only the marked staging directory belongs to the updater.
        leftover(&apps.join(format!(".ASTAROT.AppImage.update-{ENDED}-1")));
        std::fs::write(apps.join(format!(".ASTAROT.AppImage.update-{ENDED}-0")), b"half").unwrap();
        let place = InstallPlace { appimage: Some(appimage.clone()), identity: Identity::of(&appimage), ..InstallPlace::default() };
        let updates = folder.path().join("updates");
        let updater = fetched(InstallKind::AppImage, place, &release, "ASTAROT_9.9.9_amd64.AppImage", &updates);

        assert_eq!(updater.install_update("9.9.9"), UpdateInstallResult::Ready { version: "9.9.9".to_owned() });
        assert_eq!(std::fs::read(&appimage).unwrap(), release.payload);
        assert_eq!(std::fs::metadata(&appimage).unwrap().permissions().mode() & 0o7777, 0o750);
        // The restart starts it: nothing is left to do once the app has ended.
        assert_eq!(updater.finish_install(&[]), Finish::Restart);
        next_start(InstallKind::AppImage, InstallPlace { appimage: Some(appimage.clone()), ..InstallPlace::default() }, &updates, folder.path()).clean_up();
        assert_eq!(files_in(&apps), [format!(".ASTAROT.AppImage.update-{ENDED}-0"), "ASTAROT.AppImage".to_owned()]);
        assert!(files_in(&updates).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn an_appimage_that_cannot_be_replaced_stays_as_it_was() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let apps = folder.path().join("Applications");
        std::fs::create_dir(&apps).unwrap();
        let appimage = apps.join("ASTAROT.AppImage");
        std::fs::write(&appimage, b"\x7fELF old").unwrap();
        let place = InstallPlace { appimage: Some(appimage.clone()), ..InstallPlace::default() };
        let updates = folder.path().join("updates");
        let unchanged = || {
            assert_eq!(std::fs::read(&appimage).unwrap(), b"\x7fELF old");
            assert_eq!(files_in(&apps), ["ASTAROT.AppImage"]);
        };

        // Signed for the release, but not an AppImage.
        let updater = fetched(InstallKind::AppImage, place.clone(), &release("installer"), "ASTAROT.AppImage", &updates);
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::Failed));
        unchanged();

        // Changed after its fetch.
        let updater = fetched(InstallKind::AppImage, place.clone(), &release("appimage"), "ASTAROT.AppImage", &updates);
        tamper_with(&fetched_file(&updater));
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::Signature));
        unchanged();

        // Its folder cannot be written: told as such, not as a success.
        let updater = fetched(InstallKind::AppImage, place, &release("appimage"), "ASTAROT.AppImage", &updates);
        std::fs::set_permissions(&apps, std::fs::Permissions::from_mode(0o555)).unwrap();
        if refuses_writes(&apps) {
            assert_eq!(updater.install_update("9.9.9"), UpdateInstallResult::Failed { reason: "update_install_not_writable".to_owned() });
            unchanged();
        }
        std::fs::set_permissions(&apps, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(updater.finish_install(&[]), Finish::Nothing);
    }

    /// A copy unpacked from the tar.gz at `<root>/apps/ASTAROT`, its settings and data elsewhere.
    #[cfg(unix)]
    fn archive_copy(root: &Path) -> (PathBuf, InstallPlace) {
        let app = root.join("apps").join("ASTAROT");
        std::fs::create_dir_all(app.join("_internal")).unwrap();
        std::fs::write(app.join("astarot-app"), b"\x7fELF old app\n").unwrap();
        std::fs::write(app.join("_internal").join("old-only"), b"old").unwrap();
        // As the app found it when it started.
        let place = InstallPlace { executable: Some(app.join("astarot-app")), kept: vec![root.join("config"), root.join("data")], identity: Identity::of(&app.join("astarot-app")), ..InstallPlace::default() };
        (app, place)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_tar_gz_is_unpacked_beside_its_folder_and_takes_its_place_once_the_app_has_ended() {
        use std::os::unix::fs::PermissionsExt;
        let release = release("archive");
        let root = tempfile::tempdir().unwrap();
        let (app, place) = archive_copy(root.path());
        let apps = root.path().join("apps");
        // What installs of an earlier run left: a folder unpacked into, and the folders of a
        // check that two folders can trade places.
        leftover(&apps.join(format!(".ASTAROT.update-{ENDED}-0")));
        leftover(&apps.join(format!(".astarot-update-exchange-{ENDED}-0")));
        // The user's own, named as the updater's start their names: they stay. So does one named
        // as an update names its folders, as it lacks the mark an update puts in them.
        std::fs::create_dir(apps.join(".ASTAROT.update-manual")).unwrap();
        std::fs::create_dir(apps.join(".ASTAROT.old-1-0")).unwrap();
        let exact = format!(".ASTAROT.update-{ENDED}-1");
        std::fs::create_dir(apps.join(&exact)).unwrap();
        std::fs::write(apps.join(&exact).join("notes.txt"), b"mine").unwrap();
        // One of a run that still goes on (the first process never ends): it may be in the middle
        // of its own install, and stays.
        leftover(&apps.join(".ASTAROT.update-1-0"));
        let users = [".ASTAROT.old-1-0", exact.as_str(), ".ASTAROT.update-manual"];
        let updates = root.path().join("updates");
        let updater = fetched(InstallKind::LinuxArchive, place.clone(), &release, "ASTAROT-9.9.9-linux-x86_64.tar.gz", &updates);

        // The running copy stays as it is while the app runs. The new version waits in a folder
        // of its own beside it.
        assert_eq!(updater.install_update("9.9.9"), UpdateInstallResult::Ready { version: "9.9.9".to_owned() });
        assert_eq!(std::fs::read(app.join("astarot-app")).unwrap(), b"\x7fELF old app\n");
        let ours = format!(".ASTAROT.update-{}-", std::process::id());
        let staging: Vec<String> = files_in(&apps).into_iter().filter(|name| name.starts_with(&ours)).collect();
        assert_eq!(staging.len(), 1, "{:?}", files_in(&apps));
        let staging = apps.join(&staging[0]);
        assert!(marked_by_an_update(&staging));

        // Once it has ended, the new version takes the folder's place, with its permissions and
        // links, and without what only the old one had.
        assert_eq!(updater.finish_install(&[]), Finish::Restart);
        assert_eq!(std::fs::read(app.join("astarot-app")).unwrap(), b"\x7fELF new app\n");
        assert_eq!(std::fs::metadata(app.join("astarot-app")).unwrap().permissions().mode() & 0o7777, 0o755);
        assert_eq!(std::fs::read_link(app.join("_internal/libfixture.so")).unwrap(), Path::new("libfixture.so.1"));
        assert_eq!(std::fs::read(app.join("_internal/libfixture.so")).unwrap(), b"new library\n");
        assert!(!app.join("_internal/old-only").exists());
        // The old version traded places with it: it is where the new one was unpacked, whole,
        // until the next start, and goes then with the leftovers.
        assert_eq!(std::fs::read(staging.join("ASTAROT").join("astarot-app")).unwrap(), b"\x7fELF old app\n");
        assert_eq!(std::fs::read(staging.join("ASTAROT").join("_internal/old-only")).unwrap(), b"old");
        next_start(InstallKind::LinuxArchive, place, &updates, root.path()).clean_up();
        assert_eq!(files_in(&apps), [users[0], ".ASTAROT.update-1-0", users[1], users[2], "ASTAROT"]);
        assert_eq!(std::fs::read(apps.join(&exact).join("notes.txt")).unwrap(), b"mine");
        assert!(files_in(&updates).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_of_the_users_at_the_top_of_the_folder_stops_the_trade() {
        let release = release("archive");
        let root = tempfile::tempdir().unwrap();
        let (app, place) = archive_copy(root.path());
        let apps = root.path().join("apps");
        let updates = root.path().join("updates");
        let updater = fetched(InstallKind::LinuxArchive, place, &release, "ASTAROT-9.9.9-linux-x86_64.tar.gz", &updates);
        // Put there before the install: it is said at once, and nothing waits for the end.
        std::fs::write(app.join("notes.txt"), b"mine").unwrap();
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::HoldsOtherFiles));
        assert!(lock(&updater.pending).is_none());
        assert_eq!(files_in(&apps), ["ASTAROT"]);
        // Put there while the app ran: there is no trade, and the folder is as it was.
        std::fs::remove_file(app.join("notes.txt")).unwrap();
        assert_eq!(updater.install_fetched("9.9.9"), Ok(()));
        std::fs::create_dir(app.join("my-models")).unwrap();
        assert_eq!(updater.finish_install(&[]), Finish::Failed { step: "app_folder_other_files" });
        assert_eq!(std::fs::read(app.join("astarot-app")).unwrap(), b"\x7fELF old app\n");
        assert!(app.join("my-models").is_dir());
        assert_eq!(files_in(&apps), ["ASTAROT"]);
    }

    #[test]
    fn an_entry_is_counted_by_the_size_it_is_read_by() {
        // A PAX `size` larger than the header's: the reader reads by the PAX one.
        let mut builder = tar::Builder::new(Vec::new());
        builder.append_pax_extensions([("size", b"5".as_slice())]).unwrap();
        let mut header = tar::Header::new_ustar();
        header.set_path("ASTAROT/file").unwrap();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(0o644);
        header.set_size(0);
        header.set_cksum();
        builder.append(&header, b"12345".as_slice()).unwrap();
        let bytes = builder.into_inner().unwrap();
        let mut archive = tar::Archive::new(bytes.as_slice());
        let mut inventory = Inventory::default();
        for entry in archive.entries().unwrap() {
            let entry = entry.unwrap();
            assert_eq!((entry.header().size().unwrap(), entry.size()), (0, 5));
            inventory.take(&entry).unwrap();
        }
        assert_eq!(inventory.size, 5);
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn what_a_run_was_started_from_is_where_it_runs_now() {
        let started = StartedFrom::now();
        assert_eq!(started.place.executable, std::env::current_exe().ok());
        assert_eq!(started.place.started_in, std::env::current_dir().ok());
        // A test's program built for debugging is no copy an update replaces.
        if cfg!(debug_assertions) {
            assert_eq!(started.install, InstallKind::Development);
        }
    }

    #[test]
    fn a_run_that_goes_on_is_told_from_one_that_ended() {
        assert!(process_runs(std::process::id()));
        assert!(!process_runs(ENDED));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_keeps_what_it_fetched_in_a_folder_of_its_own() {
        let release = release("appimage");
        let folder = tempfile::tempdir().unwrap();
        let apps = folder.path().join("Applications");
        std::fs::create_dir(&apps).unwrap();
        let appimage = apps.join("ASTAROT.AppImage");
        std::fs::write(&appimage, b"\x7fELF old").unwrap();
        let place = InstallPlace { appimage: Some(appimage.clone()), ..InstallPlace::default() };
        let updates = folder.path().join("updates");
        // A run given the same settings folder, which goes on (the first process never ends):
        // what it fetched is in a folder of its own.
        let other = fetched(InstallKind::AppImage, place.clone(), &release, "ASTAROT.AppImage", &updates);
        let going_on = updates.join("run-1-0");
        std::fs::rename(fetched_file(&other).parent().unwrap(), &going_on).unwrap();
        // The folder of a run that has ended, and a file an earlier version kept at the top.
        leftover(&updates.join(format!("run-{ENDED}-0")));
        std::fs::write(updates.join("ASTAROT_0.8.0_amd64.AppImage"), b"an earlier fetch").unwrap();

        // A start leaves the live run and the unmarked file alone.
        next_start(InstallKind::AppImage, place.clone(), &updates, folder.path()).clean_up();
        assert_eq!(files_in(&updates), ["ASTAROT_0.8.0_amd64.AppImage", "run-1-0"]);
        // A fetch keeps its file in a folder of its own run, and clears only that one, also
        // when it fetches again.
        let this = fetched(InstallKind::AppImage, place, &release, "ASTAROT.AppImage", &updates);
        let again = this.fetch(Some("stable"), Some("9.9.9"), &quiet, &AtomicBool::new(false));
        assert!(kept_in(&again, &updates, "ASTAROT.AppImage"), "{again:?}");
        let own = fetched_file(&this).parent().unwrap().to_path_buf();
        assert_ne!(own, going_on);
        assert_eq!(files_in(&own), [FOLDER_MARK, "ASTAROT.AppImage"]);
        assert_eq!(std::fs::read(going_on.join("ASTAROT.AppImage")).unwrap(), release.payload);
    }

    #[test]
    fn the_end_of_the_app_waits_for_an_install_under_way() {
        let (updater, _) = updater("0.8.0", InstallKind::AppImage, Ok(Vec::new()));
        let updater = Arc::new(updater);
        // An install runs: a restart asked from elsewhere ended the app meanwhile.
        let under_way = lock(&updater.installing);
        let (send, ended) = std::sync::mpsc::channel();
        let ending = Arc::clone(&updater);
        let waiting = std::thread::spawn(move || send.send(ending.finish_install(&[])).unwrap());
        assert!(ended.recv_timeout(Duration::from_millis(200)).is_err(), "it ended while the install ran");
        // Once the install has put the new version in place, the end finishes it.
        *lock(&updater.pending) = Some(Pending::Restart);
        drop(under_way);
        assert_eq!(ended.recv().unwrap(), Finish::Restart);
        waiting.join().unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_way_to_the_users_data_made_while_the_app_ran_stops_the_trade() {
        use std::os::unix::fs::symlink;
        let release = release("archive");
        let root = tempfile::tempdir().unwrap();
        let (app, place) = archive_copy(root.path());
        // The data folder is named by a link outside the app's folder, which leads outside it.
        let data = root.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let profile = root.path().join("profile");
        symlink(&data, &profile).unwrap();
        let place = InstallPlace { kept: vec![profile.clone()], ..place };
        let updates = root.path().join("updates");
        let updater = fetched(InstallKind::LinuxArchive, place, &release, "ASTAROT-9.9.9-linux-x86_64.tar.gz", &updates);
        assert_eq!(updater.install_update("9.9.9"), UpdateInstallResult::Ready { version: "9.9.9".to_owned() });
        // While the app runs, the link is turned to a folder in the app's folder.
        std::fs::create_dir(app.join("_internal").join("profile")).unwrap();
        std::fs::remove_file(&profile).unwrap();
        symlink(app.join("_internal").join("profile"), &profile).unwrap();
        assert_eq!(updater.finish_install(&[]), Finish::Failed { step: "app_folder_holds_user_data" });
        assert_eq!(std::fs::read(app.join("astarot-app")).unwrap(), b"\x7fELF old app\n");
        assert_eq!(files_in(&root.path().join("apps")), ["ASTAROT"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_place_another_run_put_a_version_in_meanwhile_is_left_to_it() {
        let root = tempfile::tempdir().unwrap();
        let (app, place) = archive_copy(root.path());
        let apps = root.path().join("apps");
        let updates = root.path().join("updates");
        let archive = release("archive");
        let updater = fetched(InstallKind::LinuxArchive, place.clone(), &archive, "ASTAROT-9.9.9-linux-x86_64.tar.gz", &updates);
        assert_eq!(updater.install_update("9.9.9"), UpdateInstallResult::Ready { version: "9.9.9".to_owned() });
        // Another run from the same place, given settings of its own and so no single-instance
        // lock, puts its version there before this one ends.
        let theirs = apps.join("theirs");
        std::fs::create_dir(&theirs).unwrap();
        std::fs::write(theirs.join("astarot-app"), b"\x7fELF their app\n").unwrap();
        exchange_folders(&theirs, &app).unwrap();
        assert_eq!(updater.finish_install(&[]), Finish::Failed { step: "place_replaced_meanwhile" });
        assert_eq!(std::fs::read(app.join("astarot-app")).unwrap(), b"\x7fELF their app\n");
        assert_eq!(files_in(&apps), ["ASTAROT", "theirs"]);
        // An install asked after it is refused at once, before anything is unpacked.
        let later = fetched(InstallKind::LinuxArchive, place, &archive, "ASTAROT-9.9.9-linux-x86_64.tar.gz", &updates);
        assert_eq!(later.install_fetched("9.9.9"), Err(InstallError::ReplacedMeanwhile));
        assert_eq!(files_in(&apps), ["ASTAROT", "theirs"]);

        // An AppImage another run replaced in one rename is not replaced again.
        let appimage = apps.join("ASTAROT.AppImage");
        std::fs::write(&appimage, b"\x7fELF old").unwrap();
        let place = InstallPlace { appimage: Some(appimage.clone()), identity: Identity::of(&appimage), ..InstallPlace::default() };
        let updater = fetched(InstallKind::AppImage, place, &release("appimage"), "ASTAROT.AppImage", &updates);
        std::fs::write(apps.join("their.AppImage"), b"\x7fELF theirs").unwrap();
        std::fs::rename(apps.join("their.AppImage"), &appimage).unwrap();
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::ReplacedMeanwhile));
        assert_eq!(std::fs::read(&appimage).unwrap(), b"\x7fELF theirs");
        assert_eq!(files_in(&apps), ["ASTAROT", "ASTAROT.AppImage", "theirs"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_started_in_a_folder_the_new_version_lacks_is_not_updated() {
        let release = release("archive");
        let root = tempfile::tempdir().unwrap();
        let (app, place) = archive_copy(root.path());
        let apps = root.path().join("apps");
        let updates = root.path().join("updates");
        // Started in a folder only the old version has: the restart would start it there.
        let only_old = app.join("_internal").join("runtime-old");
        std::fs::create_dir(&only_old).unwrap();
        let started = InstallPlace { started_in: Some(only_old), ..place.clone() };
        let updater = fetched(InstallKind::LinuxArchive, started, &release, "ASTAROT-9.9.9-linux-x86_64.tar.gz", &updates);
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::StartedInside));
        assert_eq!(updater.finish_install(&[]), Finish::Nothing);
        assert_eq!(files_in(&apps), ["ASTAROT"]);
        // Started in a folder both versions have: the trade goes on.
        let started = InstallPlace { started_in: Some(app.join("_internal")), ..place };
        let updater = fetched(InstallKind::LinuxArchive, started, &release, "ASTAROT-9.9.9-linux-x86_64.tar.gz", &updates);
        assert_eq!(updater.install_update("9.9.9"), UpdateInstallResult::Ready { version: "9.9.9".to_owned() });
        assert_eq!(updater.finish_install(&[]), Finish::Restart);
        assert_eq!(std::fs::read(app.join("astarot-app")).unwrap(), b"\x7fELF new app\n");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_clean_up_leaves_the_folder_this_run_fetches_into() {
        let release = release("appimage");
        let folder = tempfile::tempdir().unwrap();
        let appimage = folder.path().join("ASTAROT.AppImage");
        std::fs::write(&appimage, b"\x7fELF old").unwrap();
        let place = InstallPlace { appimage: Some(appimage), ..InstallPlace::default() };
        let updates = folder.path().join("updates");
        let updater = fetched(InstallKind::AppImage, place, &release, "ASTAROT.AppImage", &updates);
        let file = fetched_file(&updater);
        // The clean-up at start runs beside the app: the first fetch has made its folder, and
        // has verified nothing yet.
        *lock(&updater.verified) = None;
        updater.clean_up();
        assert_eq!(std::fs::read(&file).unwrap(), release.payload, "the run's own folder went");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_look_at_the_drive_waits_for_the_clean_up() {
        let root = tempfile::tempdir().unwrap();
        let (_, place) = archive_copy(root.path());
        let (updater, _) = updater("0.8.0", InstallKind::LinuxArchive, Ok(Vec::new()));
        let updater = Arc::new(updater.with_place(place));
        // The clean-up at start, beside the app, removes what such a look leaves.
        let cleaning = FETCHING.lock().unwrap_or_else(PoisonError::into_inner);
        let (send, looked) = std::sync::mpsc::channel();
        let looking = Arc::clone(&updater);
        let waiting = std::thread::spawn(move || send.send(looking.replaceable(&AtomicBool::new(false)).is_ok()).unwrap());
        assert!(looked.recv_timeout(Duration::from_millis(200)).is_err(), "it looked while the clean-up ran");
        drop(cleaning);
        assert!(looked.recv().unwrap());
        waiting.join().unwrap();
    }

    #[test]
    fn a_path_in_a_folder_an_update_moved_aside_is_put_back() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("ASTAROT");
        std::fs::create_dir_all(app.join("_internal")).unwrap();
        // The old folder, which another run's update traded away: in a folder that update made,
        // under the tar.gz's own top name.
        let staging = new_folder_in(root.path(), &unpacking_prefix(OsStr::new("ASTAROT")), "test").unwrap();
        let moved = staging.join("ASTAROT-0.8.0-linux-x86_64");
        std::fs::create_dir_all(moved.join("_internal")).unwrap();
        assert_eq!(put_back(&moved.join("astarot-app")), app.join("astarot-app"));
        assert_eq!(put_back(&moved.join("_internal")), app.join("_internal"));
        assert_eq!(put_back(&moved), app);
        // A folder of the same name without the mark is the user's, and paths elsewhere stay.
        let users = root.path().join(format!(".ASTAROT.update-{ENDED}-7"));
        std::fs::create_dir_all(users.join("ASTAROT")).unwrap();
        assert_eq!(put_back(&users.join("ASTAROT").join("astarot-app")), users.join("ASTAROT").join("astarot-app"));
        assert_eq!(put_back(&app.join("astarot-app")), app.join("astarot-app"));
        // With no folder that took its place, nothing is put back.
        let lone = new_folder_in(root.path(), &unpacking_prefix(OsStr::new("Other")), "test").unwrap();
        assert_eq!(put_back(&lone.join("Other").join("astarot-app")), lone.join("Other").join("astarot-app"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_fetch_waiting_for_the_clean_up_can_be_stopped() {
        let root = tempfile::tempdir().unwrap();
        let (_, archive) = archive_copy(root.path());
        let appimage = root.path().join("ASTAROT.AppImage");
        std::fs::write(&appimage, b"\x7fELF old").unwrap();
        let appimage = InstallPlace { appimage: Some(appimage), ..InstallPlace::default() };
        // The tar.gz waits before it looks at the drive; the AppImage, before it downloads.
        for (install, place, name, file) in [
            (InstallKind::LinuxArchive, archive, "archive", "ASTAROT-9.9.9-linux-x86_64.tar.gz"),
            (InstallKind::AppImage, appimage, "appimage", "ASTAROT.AppImage"),
        ] {
            let release = release(name);
            let (updater, _) = installing(install.clone(), place, &release, release_manifest(&release, file), &root.path().join("updates"));
            let updater = Arc::new(updater);
            let cleaning = FETCHING.lock().unwrap_or_else(PoisonError::into_inner);
            let cancel = Arc::new(AtomicBool::new(false));
            let (send, fetched) = std::sync::mpsc::channel();
            let (fetching, stop) = (Arc::clone(&updater), Arc::clone(&cancel));
            let waiting = std::thread::spawn(move || send.send(fetching.fetch(Some("stable"), Some("9.9.9"), &quiet, &stop)).unwrap());
            assert!(fetched.recv_timeout(Duration::from_millis(200)).is_err(), "{install:?}: it went on while the clean-up ran");
            // The stop ends the wait while the clean-up still runs.
            cancel.store(true, Ordering::SeqCst);
            assert_eq!(fetched.recv_timeout(Duration::from_secs(5)).expect("the stop ends the wait"), UpdateFetchResult::Cancelled, "{install:?}");
            drop(cleaning);
            waiting.join().unwrap();
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_install_asked_after_the_app_ended_puts_nothing_aside() {
        let release = release("archive");
        let root = tempfile::tempdir().unwrap();
        let (app, place) = archive_copy(root.path());
        let apps = root.path().join("apps");
        let updates = root.path().join("updates");
        for end in [Ending::Discard, Ending::Finish] {
            let updater = fetched(InstallKind::LinuxArchive, place.clone(), &release, "ASTAROT-9.9.9-linux-x86_64.tar.gz", &updates);
            // The app ended (its window closed, or a restart asked from elsewhere) before the
            // install it was asked for began.
            match end {
                Ending::Discard => assert!(!updater.discard_pending()),
                Ending::Finish => assert_eq!(updater.finish_install(&[]), Finish::Nothing),
            }
            assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::Failed), "{end:?}");
            assert_eq!(updater.finish_install(&[]), Finish::Nothing, "{end:?}");
            assert_eq!(files_in(&apps), ["ASTAROT"], "{end:?}: nothing was unpacked");
            assert_eq!(std::fs::read(app.join("astarot-app")).unwrap(), b"\x7fELF old app\n");
        }
    }

    /// How the app ended, in [`an_install_asked_after_the_app_ended_puts_nothing_aside`].
    #[cfg(target_os = "linux")]
    #[derive(Debug, Clone, Copy)]
    enum Ending {
        Discard,
        Finish,
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_program_running_is_told_by_what_it_is_not_by_its_name() {
        let running = Identity::of_running().expect("the system tells");
        assert_eq!(Identity::of(&std::env::current_exe().unwrap()), Some(running));
        assert_ne!(Identity::of(Path::new("/proc/self/exe")), Some(running), "the link itself is another thing");
    }

    /// Makes `folder` as an update of a run that has ended left it: with the mark in it.
    fn leftover(folder: &Path) {
        std::fs::create_dir(folder).unwrap();
        std::fs::write(folder.join(FOLDER_MARK), b"").unwrap();
    }

    #[test]
    fn only_a_folder_an_update_made_goes_at_a_later_start() {
        let folder = tempfile::tempdir().unwrap();
        let prefix = ".ASTAROT.update-";
        // One an update made: it holds the mark, and goes with all in it.
        let made = new_folder_in(folder.path(), prefix, "test").unwrap();
        assert!(marked_by_an_update(&made));
        std::fs::write(made.join("old-app"), b"old").unwrap();
        // The user's, under names an update gives: a folder without the mark, a file, and a
        // folder whose mark is only a folder of that name.
        let users_folder = format!("{prefix}{ENDED}-0");
        std::fs::create_dir(folder.path().join(&users_folder)).unwrap();
        std::fs::write(folder.path().join(&users_folder).join("notes.txt"), b"mine").unwrap();
        let users_file = format!("{prefix}{ENDED}-1");
        std::fs::write(folder.path().join(&users_file), b"mine").unwrap();
        let not_a_mark = format!("{prefix}{ENDED}-2");
        std::fs::create_dir_all(folder.path().join(&not_a_mark).join(FOLDER_MARK)).unwrap();
        let mut kept = vec![users_folder.clone(), users_file, not_a_mark];
        // A link under such a name, to a folder an update made: the link stays, and the folder
        // it leads to is not followed.
        #[cfg(unix)]
        {
            let elsewhere = tempfile::tempdir().unwrap();
            let target = new_folder_in(elsewhere.path(), prefix, "test").unwrap();
            let link = format!("{prefix}{ENDED}-3");
            std::os::unix::fs::symlink(&target, folder.path().join(&link)).unwrap();
            remove_named(folder.path(), prefix, Versioned::No, None);
            assert!(marked_by_an_update(&target));
            kept.push(link);
        }
        #[cfg(not(unix))]
        remove_named(folder.path(), prefix, Versioned::No, None);
        kept.sort();
        assert_eq!(files_in(folder.path()), kept);
        assert_eq!(std::fs::read(folder.path().join(&users_folder).join("notes.txt")).unwrap(), b"mine");
    }

    #[cfg(unix)]
    #[test]
    fn archive_link_requires_every_directory_in_its_target_to_exist() {
        let staging = tempfile::tempdir().unwrap();
        let base = staging.path().canonicalize().unwrap();
        std::fs::write(base.join("file"), b"payload").unwrap();
        std::os::unix::fs::symlink("lib/../file", base.join("link")).unwrap();
        let mut inventory = Inventory::default();
        inventory.kinds.insert("file".into(), EntryKind::File);
        inventory.links.insert("link".into(), "file".into());
        assert!(inventory.check_links_on_disk(&base).is_err());
        std::fs::create_dir(base.join("lib")).unwrap();
        assert!(inventory.check_links_on_disk(&base).is_ok());
    }

    #[test]
    fn archive_links_stay_within_the_root_at_every_step() {
        for (target, accepted) in [("../payload", true), ("../../bundle/payload", false)] {
            let mut archive = tar::Builder::new(Vec::new());
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            archive.append_link(&mut header, "bundle/lib/link", target).unwrap();
            let bytes = archive.into_inner().unwrap();
            let mut archive = tar::Archive::new(bytes.as_slice());
            let entry = archive.entries().unwrap().next().unwrap().unwrap();
            assert_eq!(Inventory::default().take(&entry).is_ok(), accepted);
        }
    }

    #[test]
    fn archive_links_allow_exactly_the_linux_limit() {
        let mut inventory = Inventory::default();
        let mut target = PathBuf::from("payload");
        inventory.kinds.insert(target.clone(), EntryKind::File);
        for index in 0..=MAX_LINKS {
            let link = PathBuf::from(index.to_string());
            inventory.kinds.insert(link.clone(), EntryKind::Link);
            inventory.links.insert(link.clone(), target);
            target = link;
            assert_eq!(inventory.check_links().is_ok(), index < MAX_LINKS);
        }
    }

    #[test]
    fn only_the_names_an_update_gives_are_its_leftovers() {
        let ours = |name: &str, prefix: &str, versioned| made_by_an_update(OsStr::new(name), prefix, versioned);
        assert!(ours(".ASTAROT.update-1234-0", ".ASTAROT.update-", Versioned::No));
        assert!(ours(".ASTAROT.update-1-99", ".ASTAROT.update-", Versioned::No));
        assert!(ours("astarot-update-9.9.9-1234-0", INSTALLER_FOLDER_PREFIX, Versioned::Yes));
        assert!(ours("astarot-update-0.9.0-beta.1-1234-0", INSTALLER_FOLDER_PREFIX, Versioned::Yes));
        for (name, prefix, versioned) in [
            (".ASTAROT.update-manual", ".ASTAROT.update-", Versioned::No),
            (".ASTAROT.update-1234", ".ASTAROT.update-", Versioned::No),
            (".ASTAROT.update-1234-0-copy", ".ASTAROT.update-", Versioned::No),
            (".ASTAROT.update--0", ".ASTAROT.update-", Versioned::No),
            (".ASTAROT.update-a-1234-0", ".ASTAROT.update-", Versioned::No),
            (".ASTAROT.old-1-0", ".ASTAROT.update-", Versioned::No),
            ("astarot-update-notes", INSTALLER_FOLDER_PREFIX, Versioned::Yes),
            ("astarot-update-9.9.9-backup", INSTALLER_FOLDER_PREFIX, Versioned::Yes),
            ("astarot-update-1234-0", INSTALLER_FOLDER_PREFIX, Versioned::Yes),
        ] {
            assert!(!ours(name, prefix, versioned), "{name}");
        }
    }

    #[test]
    fn a_drive_that_cannot_trade_two_folders_in_one_step_is_told_as_such() {
        #[cfg(target_os = "linux")]
        for code in [libc::EINVAL, libc::ENOSYS, libc::EOPNOTSUPP] {
            assert!(trading_unsupported(&std::io::Error::from_raw_os_error(code)), "{code}");
        }
        assert!(trading_unsupported(&std::io::ErrorKind::Unsupported.into()));
        assert!(!trading_unsupported(&std::io::ErrorKind::PermissionDenied.into()));
        // Where they can (the drive of the tests), the check leaves nothing behind.
        let folder = tempfile::tempdir().unwrap();
        if cfg!(target_os = "linux") {
            assert!(folders_trade_in_one_step(folder.path()).is_ok());
        } else {
            assert_eq!(folders_trade_in_one_step(folder.path()).unwrap_err().error, InstallError::NotReplaceable);
        }
        assert!(files_in(folder.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_of_the_users_reached_through_the_apps_folder_is_in_it() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let app = root.join("apps").join("ASTAROT");
        std::fs::create_dir_all(app.join("config")).unwrap();
        let data = root.join("data");
        std::fs::create_dir(&data).unwrap();
        // In it, also where it is not made yet.
        assert!(reached_through(&app, &app.join("config")));
        assert!(reached_through(&app, &app.join("not-yet").join("data")));
        assert!(reached_through(&app, &app));
        // A link in it that leads out of it goes with the folder.
        symlink(&data, app.join("data-link")).unwrap();
        assert!(reached_through(&app, &app.join("data-link")));
        assert!(reached_through(&app, &app.join("data-link").join("more")));
        // A link out of it that leads into it.
        symlink(app.join("config"), root.join("config-link")).unwrap();
        assert!(reached_through(&app, &root.join("config-link")));
        // A link outside it that leads through one in it, and out again.
        symlink(app.join("data-link"), root.join("profile-link")).unwrap();
        assert!(reached_through(&app, &root.join("profile-link")));
        assert!(reached_through(&app, &root.join("profile-link").join("more")));
        // A chain of links the system would give up on.
        symlink(root.join("loop-b"), root.join("loop-a")).unwrap();
        symlink(root.join("loop-a"), root.join("loop-b")).unwrap();
        assert!(reached_through(&app, &root.join("loop-a")));
        // Links that stay outside it, one of them relative.
        symlink(&data, root.join("data-outside")).unwrap();
        symlink(root.join("data-outside"), root.join("data-outside-again")).unwrap();
        assert!(!reached_through(&app, &root.join("data-outside-again")));
        symlink("../data", root.join("apps").join("data-beside")).unwrap();
        assert!(!reached_through(&app, &root.join("apps").join("data-beside")));
        // Outside it, and through it only by `..`.
        assert!(!reached_through(&app, &data));
        assert!(!reached_through(&app, &app.join("..").join("..").join("data")));
        assert!(!reached_through(&app, &root.join("apps")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_tar_gz_that_breaks_a_rule_leaves_the_folder_as_it_was() {
        for (name, step) in [
            ("archive_without_app", "archive_no_app"),
            ("archive_two_roots", "archive_roots"),
            ("archive_escape", "archive_path"),
            ("archive_absolute", "archive_path"),
            ("archive_link_outside", "archive_link"),
            ("archive_link_absolute", "archive_link"),
            ("archive_setuid", "archive_entry_mode"),
            ("archive_hardlink", "archive_entry_kind"),
            ("archive_duplicate", "archive_duplicate"),
            ("archive_link_folder", "archive_link"),
            ("archive_link_broken", "archive_link"),
            ("archive_link_loop", "archive_link"),
            ("archive_through_link", "archive_parent"),
        ] {
            let root = tempfile::tempdir().unwrap();
            let (app, place) = archive_copy(root.path());
            let updater = fetched(InstallKind::LinuxArchive, place, &release(name), "ASTAROT-9.9.9-linux-x86_64.tar.gz", &root.path().join("updates"));
            let fault = updater.install_inner("9.9.9").expect_err(name);
            assert_eq!((fault.error, fault.step), (InstallError::Failed, step), "{name}");
            // Nothing was unpacked beside the folder or out of it, and the folder is as it was.
            assert_eq!(files_in(root.path()), ["apps", "updates"], "{name}");
            assert_eq!(files_in(&root.path().join("apps")), ["ASTAROT"], "{name}");
            assert_eq!(std::fs::read(app.join("astarot-app")).unwrap(), b"\x7fELF old app\n", "{name}");
            assert_eq!(updater.finish_install(&[]), Finish::Nothing, "{name}");
        }

        // Changed after its fetch: told by its signature, whatever else it broke.
        let root = tempfile::tempdir().unwrap();
        let (_, place) = archive_copy(root.path());
        let updates = root.path().join("updates");
        let updater = fetched(InstallKind::LinuxArchive, place, &release("archive"), "ASTAROT.tar.gz", &updates);
        tamper_with(&fetched_file(&updater));
        assert_eq!(updater.install_fetched("9.9.9"), Err(InstallError::Signature));
        assert_eq!(files_in(&root.path().join("apps")), ["ASTAROT"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_tar_gz_fetches_its_own_file_and_only_where_its_folder_can_be_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let release = release("archive");
        let entry = |file: &str| json!({ "signature": release.signature, "url": format!("https://github.com/kein5/astarot/releases/download/v9.9.9/{file}") });
        let manifest = json!({ "version": "9.9.9", "platforms": { "linux-x86_64": entry("ASTAROT.AppImage"), APPIMAGE_TARGET: entry("ASTAROT.AppImage"), ARCHIVE_TARGET: entry("ASTAROT.tar.gz") } }).to_string().into_bytes();
        let fetch = |place: InstallPlace, manifest: Vec<u8>, updates: &Path| {
            let (updater, asked) = installing(InstallKind::LinuxArchive, place, &release, manifest, updates);
            let outcome = updater.fetch(Some("stable"), Some("9.9.9"), &quiet, &AtomicBool::new(false));
            let asked = asked.lock().unwrap().clone();
            (outcome, asked)
        };

        // The tar.gz, not the AppImage the check reads its version from.
        let root = tempfile::tempdir().unwrap();
        let (_, place) = archive_copy(root.path());
        let updates = root.path().join("updates");
        let (outcome, asked) = fetch(place.clone(), manifest.clone(), &updates);
        assert!(kept_in(&outcome, &updates, "ASTAROT.tar.gz"), "{outcome:?}");
        assert_eq!(asked, ["https://github.com/kein5/astarot/releases/download/v9.9.9/ASTAROT.tar.gz"]);

        // A release that does not list it has nothing this copy installs.
        let without = json!({ "version": "9.9.9", "platforms": { "linux-x86_64": entry("ASTAROT.AppImage"), APPIMAGE_TARGET: entry("ASTAROT.AppImage") } }).to_string().into_bytes();
        let (outcome, asked) = fetch(place.clone(), without, &updates);
        assert_eq!(outcome, UpdateFetchResult::Failed { reason: "update_not_installable".to_owned() });
        assert!(asked.is_empty());

        // Settings or data kept in the folder would go with it: nothing is fetched, and that is said.
        let other = tempfile::tempdir().unwrap();
        let (app, mut holding) = archive_copy(other.path());
        holding.kept.push(app.join("config"));
        std::fs::create_dir(app.join("config")).unwrap();
        let (outcome, asked) = fetch(holding, manifest.clone(), &updates);
        assert_eq!(outcome, UpdateFetchResult::Failed { reason: "update_install_holds_user_data".to_owned() });
        assert!(asked.is_empty());
        // So would a link in it that the data is reached through, though the data is elsewhere.
        let (app, mut linked) = archive_copy(other.path());
        let elsewhere = other.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, app.join("data-link")).unwrap();
        linked.kept = vec![app.join("data-link")];
        let (outcome, asked) = fetch(linked, manifest.clone(), &updates);
        assert_eq!(outcome, UpdateFetchResult::Failed { reason: "update_install_holds_user_data".to_owned() });
        assert!(asked.is_empty());

        // The folder it is in cannot be written: nothing is fetched, and that is said.
        let apps = root.path().join("apps");
        std::fs::set_permissions(&apps, std::fs::Permissions::from_mode(0o555)).unwrap();
        if refuses_writes(&apps) {
            let (outcome, asked) = fetch(place, manifest, &updates);
            assert_eq!(outcome, UpdateFetchResult::Failed { reason: "update_install_not_writable".to_owned() });
            assert!(asked.is_empty());
        }
        std::fs::set_permissions(&apps, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Reaches the project's update address: run by hand (`cargo test -- --ignored`).
    #[test]
    #[ignore = "reaches the network"]
    fn the_published_manifests_are_read_through_their_redirects() {
        for url in [STABLE_MANIFEST, BETA_MANIFEST] {
            let manifest = fetch_over_https(url, &Cancel::new()).expect("the manifest is fetched");
            for target in ["windows-x86_64", "linux-x86_64"] {
                let newer = newer_version(&manifest, target, &version("0.0.1")).expect("a manifest with this platform");
                assert!(newer.is_some(), "{url} {target}: some release is newer than 0.0.1");
            }
        }
    }

    #[test]
    fn the_addresses_stay_on_the_hosts_a_check_may_be_forwarded_through() {
        for url in [STABLE_MANIFEST, BETA_MANIFEST] {
            assert!(astarot_ops::downloads::transport::validate_url(url, &MANIFEST_HOSTS).is_ok(), "{url}");
        }
        assert!(astarot_ops::downloads::transport::validate_url("https://example.com/latest.json", &MANIFEST_HOSTS).is_err());
    }
}
