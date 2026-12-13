//! Opens links in the user's browser, and only the links the app is meant to show.
//!
//! The app never hands the system a URL it has not checked: every link goes through
//! [`UrlScope`], the same allow and deny lists as the Tauri shell's
//! `src-tauri/capabilities/vrct_capability.json` (second security audit SEC-02), matched the same
//! way (`glob::Pattern::matches`, denials first). Only `https` links pass; nothing here starts a
//! program, opens a file or follows another scheme.

use std::sync::Mutex;

/// The lists, kept as data so that they can be compared with the Tauri shell's.
const SCOPE_JSON: &str = include_str!("../data/url_scope.json");

/// Why a link was not opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenUrlError {
    /// The link is not one the app may open.
    NotAllowed,
    /// The system has no way to open links here.
    Unavailable,
    /// The system refused. Carries the OS's number when there is one, never the link.
    Failed(Option<i32>),
}

impl std::fmt::Display for OpenUrlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAllowed => f.write_str("the link is not on the list of links the app opens"),
            Self::Unavailable => f.write_str("links cannot be opened on this system"),
            Self::Failed(Some(code)) => write!(f, "the system could not open the link (OS error {code})"),
            Self::Failed(None) => f.write_str("the system could not open the link"),
        }
    }
}

impl std::error::Error for OpenUrlError {}

/// The links the app may open: an allow list and a deny list of glob patterns.
#[derive(Debug, Clone)]
pub struct UrlScope {
    allow: Vec<glob::Pattern>,
    deny: Vec<glob::Pattern>,
}

impl UrlScope {
    /// The app's scope: the lists in `native/platform/data/url_scope.json`.
    pub fn app() -> Self {
        Self::from_json(SCOPE_JSON).expect("the bundled URL scope is valid (covered by the tests)")
    }

    /// Reads `{"allow": [...], "deny": [...]}`. `None` when the text is not that, or a pattern
    /// is not a glob.
    pub fn from_json(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let patterns = |key: &str| -> Option<Vec<glob::Pattern>> {
            value.get(key)?.as_array()?.iter().map(|item| glob::Pattern::new(item.as_str()?).ok()).collect()
        };
        Some(Self { allow: patterns("allow")?, deny: patterns("deny")? })
    }

    /// Whether `url` may be opened: an `https` link with no control character or space, that no
    /// deny pattern matches and an allow pattern does.
    pub fn allows(&self, url: &str) -> bool {
        url.starts_with("https://")
            && !url.chars().any(|c| c.is_control() || c.is_whitespace())
            && !self.deny.iter().any(|pattern| pattern.matches(url))
            && self.allow.iter().any(|pattern| pattern.matches(url))
    }
}

/// Opens links in the user's browser.
pub trait UrlOpener: Send + Sync {
    /// Opens `url` if the app may open it. Returns once the system has taken the request, not
    /// once a browser shows the page.
    fn open(&self, url: &str) -> Result<(), OpenUrlError>;
}

/// Checks every link against a [`UrlScope`] before `launch` hands it to the system.
pub struct ScopedUrlOpener<L> {
    scope: UrlScope,
    launch: L,
}

impl<L: Fn(&str) -> Result<(), OpenUrlError> + Send + Sync> ScopedUrlOpener<L> {
    pub fn new(scope: UrlScope, launch: L) -> Self {
        Self { scope, launch }
    }
}

impl<L: Fn(&str) -> Result<(), OpenUrlError> + Send + Sync> UrlOpener for ScopedUrlOpener<L> {
    fn open(&self, url: &str) -> Result<(), OpenUrlError> {
        if !self.scope.allows(url) {
            return Err(OpenUrlError::NotAllowed);
        }
        (self.launch)(url)
    }
}

/// The opener for this OS, limited to the app's scope.
pub fn system_url_opener() -> ScopedUrlOpener<fn(&str) -> Result<(), OpenUrlError>> {
    ScopedUrlOpener::new(UrlScope::app(), launch_in_browser)
}

/// Hands a checked `https` link to the system's default browser.
#[cfg(windows)]
fn launch_in_browser(url: &str) -> Result<(), OpenUrlError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |text: &str| -> Vec<u16> { std::ffi::OsStr::new(text).encode_wide().chain(Some(0)).collect() };
    let (verb, target) = (wide("open"), wide(url));
    // SAFETY: both strings are NUL-terminated and outlive the call; the other pointers are null,
    // which the function accepts.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // The shell answers with a number above 32 when it took the request.
    let code = result as isize;
    if code > 32 { Ok(()) } else { Err(OpenUrlError::Failed(Some(code as i32))) }
}

/// Hands a checked `https` link to the desktop's default browser.
#[cfg(all(unix, not(target_os = "macos")))]
fn launch_in_browser(url: &str) -> Result<(), OpenUrlError> {
    use std::process::{Command, Stdio};

    let mut last = OpenUrlError::Unavailable;
    for (program, arguments) in [("xdg-open", &[][..]), ("gio", &["open"][..])] {
        let mut command = Command::new(program);
        command.args(arguments).arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // The browser is not part of the app: under the AppImage it gets the host's libraries
        // and paths back, not the AppImage's own.
        astarot_app_identity::appimage::restore_host_environment(&mut command);
        match command.spawn() {
            Ok(mut child) => {
                // Reaped on a thread of its own: the helper may stay until the browser is up.
                let _ = std::thread::Builder::new().name("astarot-url-open".into()).spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => last = OpenUrlError::Failed(error.raw_os_error()),
        }
    }
    Err(last)
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
fn launch_in_browser(_url: &str) -> Result<(), OpenUrlError> {
    Err(OpenUrlError::Unavailable)
}

/// Opens nothing and remembers what it was asked, for headless runs and tests. It checks the
/// app's scope as the real opener does, so a test sees the same refusals.
#[derive(Debug)]
pub struct RecordingUrlOpener {
    scope: UrlScope,
    opened: Mutex<Vec<String>>,
}

impl Default for RecordingUrlOpener {
    fn default() -> Self {
        Self { scope: UrlScope::app(), opened: Mutex::new(Vec::new()) }
    }
}

impl RecordingUrlOpener {
    /// The links that passed the scope, in order.
    pub fn opened(&self) -> Vec<String> {
        self.opened.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

impl UrlOpener for RecordingUrlOpener {
    fn open(&self, url: &str) -> Result<(), OpenUrlError> {
        if !self.scope.allows(url) {
            return Err(OpenUrlError::NotAllowed);
        }
        self.opened.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(url.to_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn the_links_the_app_shows_can_be_opened() {
        let scope = UrlScope::app();
        for url in [
            "https://kein5.github.io/astarot/en/guide/first-setup",
            "https://kein5.github.io/astarot/ja/guide/custom-models#seed-vc",
            "https://github.com/kein5/astarot",
            "https://github.com/kein5/astarot/releases",
            "https://discord.gg/2kd3MSTnbE",
            "https://misyaguziya.github.io/VRCT-Docs/ja",
            "https://www.deepl.com/ja/your-account/keys",
            "https://huggingface.co/Plachta/Seed-VC/tree/main?x=1",
            "https://www.apache.org/licenses/LICENSE-2.0",
            "https://amehau.com/?page_id=225",
            "https://ついなちゃん.com/voicevox_terms/",
            "https://www.virvoxproject.com/voicevoxの利用規約",
            "https://vb-audio.com/Cable/",
            // The licenses of the DirectML runtime's two packages, as its setup's review lists them.
            "https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.DirectML/1.24.4/License",
            "https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4/License",
            "https://github.com/kein5/astarot/issues/new?template=gpu_report.yml&title=GPU%20report%3A%20AMD%20Radeon",
        ] {
            assert!(scope.allows(url), "{url} should open");
        }
    }

    #[test]
    fn other_urls_and_other_schemes_are_refused() {
        let scope = UrlScope::app();
        for url in [
            "https://example.com/",
            "http://github.com/kein5/astarot",
            "https://github.com/someone/else",
            "https://github.com/kein5/other-repository",
            "https://github.com/kein5/astarot/../../someone/else",
            "https://github.com/kein5/astarot/%2e%2e/%2E%2E/someone/else",
            "https://github.com/kein5/astarot\\..\\..\\someone",
            "https://github.com/kein5/astarot/%5c..",
            "https://huggingface.co.example.com/",
            "https://huggingface.co@example.com/",
            "https://vb-audio.com/Voicemeeter/",
            "https://discord.gg/other-invite",
            "file:///C:/Windows/System32/calc.exe",
            "mailto:someone@example.com",
            "ms-settings:privacy",
            "javascript:alert(1)",
            // Never part of a link the app shows: a line break or a space would let a second
            // argument or a second line reach whatever opens it.
            "https://github.com/kein5/astarot/\nfile:///etc/passwd",
            "https://github.com/kein5/astarot/ --flag",
            "",
        ] {
            assert!(!scope.allows(url), "{url:?} should be refused");
        }
    }

    #[test]
    fn a_refused_link_never_reaches_the_system() {
        let launched = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&launched);
        let opener = ScopedUrlOpener::new(UrlScope::app(), move |_url: &str| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        assert_eq!(opener.open("https://example.com/"), Err(OpenUrlError::NotAllowed));
        assert_eq!(opener.open("file:///C:/Windows/System32/calc.exe"), Err(OpenUrlError::NotAllowed));
        assert_eq!(launched.load(Ordering::SeqCst), 0);
        assert_eq!(opener.open("https://github.com/kein5/astarot/releases"), Ok(()));
        assert_eq!(launched.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_failure_of_the_system_comes_back_without_the_link() {
        let opener = ScopedUrlOpener::new(UrlScope::app(), |_url: &str| Err(OpenUrlError::Failed(Some(2))));
        let error = opener.open("https://github.com/kein5/astarot").unwrap_err();
        assert_eq!(error, OpenUrlError::Failed(Some(2)));
        assert!(!error.to_string().contains("github.com"));
    }

    #[test]
    fn the_recording_opener_applies_the_same_scope() {
        let opener = RecordingUrlOpener::default();
        assert_eq!(opener.open("https://example.com/"), Err(OpenUrlError::NotAllowed));
        assert_eq!(opener.open("https://vb-audio.com/Cable/"), Ok(()));
        assert_eq!(opener.opened(), ["https://vb-audio.com/Cable/"]);
    }

    #[test]
    fn a_scope_that_is_not_two_lists_of_globs_is_refused() {
        assert!(UrlScope::from_json("{}").is_none());
        assert!(UrlScope::from_json(r#"{"allow": ["https://a/"], "deny": [3]}"#).is_none());
        assert!(UrlScope::from_json(r#"{"allow": ["[", "x"], "deny": []}"#).is_none());
    }
}
