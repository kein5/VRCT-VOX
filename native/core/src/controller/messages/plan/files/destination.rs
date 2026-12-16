//! Pin a recording to the selected directory and check the file behind each
//! name while the synced handle is still open.
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

type Id = (u64, u64);

#[cfg(unix)]
fn id(file: &File) -> io::Result<Id> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    Ok((meta.dev(), meta.ino()))
}

#[cfg(windows)]
fn id(file: &File) -> io::Result<Id> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle belongs to the borrowed file and info is writable for the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    if index == 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok((u64::from(info.dwVolumeSerialNumber), index))
}

fn directory(path: &Path) -> io::Result<File> {
    directory_handle(path, false)
}

fn directory_handle(path: &Path, _preview: bool) -> io::Result<File> {
    let mut options = File::options();
    #[cfg(not(windows))]
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE};
        // Query identity without asking for FILE_LIST_DIRECTORY.
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | if _preview { FILE_SHARE_DELETE } else { 0 };
        options.access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).share_mode(share);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(file)
}

/// The desktop shows this resolved path before the user authorizes a write.
/// Keep the handle alive so a removed directory cannot reuse the same ID.
pub struct Destination {
    requested: PathBuf,
    resolved: PathBuf,
    pinned: File,
}

impl Destination {
    pub fn prepare(parent: &Path) -> io::Result<Self> {
        let resolved = parent.canonicalize()?;
        let pinned = directory_handle(&resolved, true)?;
        Ok(Self { requested: parent.into(), resolved, pinned })
    }

    pub fn resolved(&self) -> &Path {
        &self.resolved
    }

    pub(super) fn confirm(&self, parent: &Path) -> io::Result<Folder> {
        let selected = Folder::select(parent)?;
        if parent != self.requested || selected.identity != id(&self.pinned)? {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(selected)
    }
}

pub fn export_parent(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

pub(super) struct Folder {
    path: PathBuf,
    #[cfg(windows)]
    requested: PathBuf,
    identity: Id,
    // Prevent inode reuse before the first packet arrives.
    #[cfg(unix)]
    _selected: File,
}

impl Folder {
    pub(super) fn select(path: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        let requested = path.to_owned();
        let resolved = path.canonicalize()?;
        let selected = directory(&resolved)?;
        #[cfg(target_os = "linux")]
        let path = path.to_owned();
        #[cfg(not(target_os = "linux"))]
        let path = resolved;
        Ok(Self {
            path,
            #[cfg(windows)]
            requested,
            identity: id(&selected)?,
            #[cfg(unix)]
            _selected: selected,
        })
    }

    pub(super) fn open(&self) -> io::Result<File> {
        #[cfg(target_os = "linux")]
        let handle = directory(&self.path.canonicalize()?)?;
        #[cfg(not(target_os = "linux"))]
        let handle = directory(&self.path)?;
        if id(&handle)? != self.identity {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(handle)
    }

    /// Take a snapshot while the worker still holds the published file.
    /// A later external move cannot be predicted or tracked by this check.
    pub(super) fn check_location(&self, file: &File, target: &Path) -> Option<PathBuf> {
        let name = target.file_name()?;
        #[cfg(windows)]
        {
            // The resolved directory is pinned for writing. The junction the
            // user selected may now point elsewhere.
            if matches!(directory(&self.requested).and_then(|dir| id(&dir)), Ok(found) if found == self.identity)
                && verify(file, &self.requested.join(name)).is_ok()
            {
                return None;
            }
            if verify(file, target).is_ok() {
                return Some(target.to_owned());
            }
        }
        #[cfg(not(windows))]
        if self.open().and_then(|dir| verify(file, &self.path(&dir).join(name))).is_ok() {
            return None;
        }
        #[cfg(target_os = "linux")]
        if let Ok(dir) = fs::read_link(self.path(&self._selected)) {
            let location = dir.join(name);
            if verify(file, &location).is_ok() {
                return Some(location);
            }
        }
        Some(name.into())
    }

    pub(super) fn path(&self, handle: &File) -> PathBuf {
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd()))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = handle;
            self.path.clone()
        }
    }
}

// A writer in the destination can rename this whole directory, but cannot
// replace an entry inside the pinned, owner-only directory during unlink.
#[cfg(target_os = "linux")]
fn private_parts(parent: &Path, create: bool) -> io::Result<(File, String)> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let name = format!(".astarot-parts-{uid}");
    let path = parent.join(&name);
    if create
        && let Err(err) = fs::DirBuilder::new().mode(0o700).create(&path)
        && err.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(err);
    }
    let handle = directory(&path)?;
    let meta = handle.metadata()?;
    if meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok((handle, name))
}

impl Folder {
    pub(super) fn parts(&self, parent: &File) -> io::Result<File> {
        #[cfg(target_os = "linux")]
        return Ok(private_parts(&self.path(parent), true)?.0);
        #[cfg(not(target_os = "linux"))]
        parent.try_clone()
    }
}

pub struct Recovery {
    pub names: Vec<String>,
    pub incomplete: bool,
}

pub fn unfinished(folder: &Path) -> io::Result<Recovery> {
    let mut names = Vec::new();
    fn scan(names: &mut Vec<String>, path: &Path, prefix: &Path) -> io::Result<()> {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("astarot-") && name.ends_with(".part") && entry.file_type()?.is_file() {
                names.push(prefix.join(name).to_string_lossy().into_owned());
                if names.len() == 64 {
                    break;
                }
            }
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let selected = Folder::select(folder)?;
        let parent = selected.path(&selected._selected);
        let private = match private_parts(&parent, false) {
            Ok((handle, name)) => scan(&mut names, &selected.path(&handle), Path::new(&name)).map(|_| true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        };
        // A rejected private directory must not hide readable legacy files.
        // With a successful private scan the old layout is optional, even if
        // there were no unfinished files.
        let legacy = if names.len() < 64 { scan(&mut names, &parent, Path::new("")) } else { Ok(()) };
        let result = private.and_then(|scanned| match legacy {
            Err(error) if scanned && error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
            other => other,
        });
        if names.is_empty() {
            result?;
            return Ok(Recovery { names, incomplete: false });
        }
        Ok(Recovery { names, incomplete: result.is_err() })
    }
    #[cfg(not(target_os = "linux"))]
    {
        scan(&mut names, folder, Path::new(""))?;
        Ok(Recovery { names, incomplete: false })
    }
}

pub(super) fn verify(file: &File, path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    // Inspect the directory entry without reopening a possibly substituted FIFO.
    #[cfg(unix)]
    let entry = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let entry = id(&File::open(path)?)?;
    if id(file)? != entry {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn link_handle(file: &File, target: &Path) -> io::Result<()> {
    use std::{
        ffi::CString,
        os::{fd::AsRawFd, unix::ffi::OsStrExt},
    };
    let from = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    let to = CString::new(target.as_os_str().as_bytes())?;
    // SAFETY: both terminated paths and the source handle outlive linkat.
    // Follow our descriptor, never a replacement for the temporary name.
    if unsafe { libc::linkat(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::AT_SYMLINK_FOLLOW) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn link(file: &File, source: &Path, target: &Path) -> io::Result<()> {
    verify(file, source)?;
    #[cfg(target_os = "linux")]
    link_handle(file, target)?;
    #[cfg(not(target_os = "linux"))]
    fs::hard_link(source, target)?;
    verify(file, target)
}

pub(super) fn create_part(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{
            Foundation::{GENERIC_READ, GENERIC_WRITE},
            Storage::FileSystem::{DELETE, FILE_SHARE_READ},
        };
        options.access_mode(GENERIC_READ | GENERIC_WRITE | DELETE).share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

#[cfg(windows)]
fn delete_on_close(file: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle};
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the borrowed handle and its disposition buffer remain valid during the call.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            std::ptr::from_ref(&info).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

pub(super) fn cleanup(file: &File, path: &Path) -> io::Result<()> {
    verify(file, path)?;
    #[cfg(windows)]
    return delete_on_close(file);
    #[cfg(not(windows))]
    fs::remove_file(path)
}

/// Create only the final component, relative to the directory already opened.
/// Re-resolving a path here could write to a replacement junction.
#[cfg(windows)]
fn create_relative(parent: &File, name: &std::ffi::OsStr) -> io::Result<File> {
    use std::os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle},
    };
    use windows_sys::{
        Wdk::{
            Foundation::OBJECT_ATTRIBUTES,
            Storage::FileSystem::{
                FILE_CREATE, FILE_NON_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
            },
        },
        Win32::{
            Foundation::{OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, UNICODE_STRING},
            Storage::FileSystem::{DELETE, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ},
            System::IO::IO_STATUS_BLOCK,
        },
    };
    let mut units: Vec<_> = name.encode_wide().collect();
    if units.is_empty() || units.iter().any(|c| matches!(*c, 0 | 47 | 58 | 92)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let bytes = u16::try_from(units.len() * 2).map_err(|_| io::ErrorKind::InvalidInput)?;
    let component = UNICODE_STRING { Length: bytes, MaximumLength: bytes, Buffer: units.as_mut_ptr() };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &component,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut handle = std::ptr::null_mut();
    let mut result = IO_STATUS_BLOCK::default();
    // SAFETY: all buffers and the directory handle live through this synchronous
    // call. FILE_CREATE rejects an existing name, including a reparse point.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE,
            &attributes,
            &mut result,
            std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ,
            FILE_CREATE,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    if status < 0 {
        // SAFETY: the returned NTSTATUS is the only input to the conversion.
        return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32));
    }
    // SAFETY: successful creation transfers one owned file handle.
    Ok(unsafe { File::from_raw_handle(handle) })
}

#[cfg(test)]
fn export(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    export_to(path, &Destination::prepare(export_parent(path))?, write).map(|_| ())
}

/// Named fallback for filesystems without anonymous files or hard links.
/// Both names are relative to the same pinned directory.
#[cfg(target_os = "linux")]
fn rename_preset(parent: &File, part: &Path, target: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::{fd::AsRawFd, unix::ffi::OsStrExt}};
    let name = |path: &Path| -> io::Result<CString> {
        Ok(CString::new(path.file_name().ok_or(io::ErrorKind::InvalidInput)?.as_bytes())?)
    };
    let from = name(part)?;
    let to = name(target)?;
    let fd = parent.as_raw_fd();
    // SAFETY: the directory handle and both NUL-terminated names outlive the syscall.
    let result = unsafe {
        libc::syscall(libc::SYS_renameat2, fd, from.as_ptr(), fd, to.as_ptr(), libc::RENAME_NOREPLACE)
    };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[derive(Debug, PartialEq)]
pub enum PresetLocation {
    Requested,
    Changed(Option<PathBuf>),
}

#[cfg(target_os = "linux")]
fn published_location(selected: &Folder, file: &File, target: &Path) -> PresetLocation {
    // check_location returns only the basename when it cannot verify a path.
    match selected.check_location(file, target) {
        None => PresetLocation::Requested,
        Some(path) => PresetLocation::Changed(path.is_absolute().then_some(path)),
    }
}

#[cfg(target_os = "linux")]
fn publish_linux(
    selected: &Folder,
    target: &Path,
    anonymous: io::Result<File>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<PresetLocation> {
    let (mut file, part) = match anonymous {
        Ok(file) => (file, None),
        Err(err) if matches!(err.raw_os_error(), Some(libc::EOPNOTSUPP | libc::EINVAL | libc::EISDIR)) => {
            let part = target.with_file_name(format!(".astarot-{}.part", crate::config::random_suffix()));
            (create_part(&part)?, Some(part))
        }
        Err(err) => return Err(err),
    };
    // Publish only after sync. A competing export
    // can claim the target, but we never overwrite or unlink that name.
    let result = (|| {
        write(&mut file)?;
        file.sync_all()?;
        selected.open()?;
        if let Some(part) = &part {
            verify(&file, part)?;
            rename_preset(&selected._selected, part, target)?;
        } else {
            link_handle(&file, target)?;
        }
        Ok(published_location(selected, &file, target))
    })();
    if result.is_err() && let Some(part) = part {
        let _ = cleanup(&file, &part);
    }
    result
}

pub(super) fn export_to(
    path: &Path,
    destination: &Destination,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<PresetLocation> {
    let parent = export_parent(path);
    let selected = destination.confirm(parent)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let directory = selected.path(&selected._selected);
        // Both creation and publication use the same directory handle. The
        // name check reports a move, but is never used to choose where to link.
        let target = directory.join(name);
        let anonymous = File::options().write(true).mode(0o600).custom_flags(libc::O_TMPFILE).open(&directory);
        publish_linux(&selected, &target, anonymous, write)
    }
    #[cfg(windows)]
    {
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let pinned = selected.open()?;
        let identity = id(&pinned)?;
        let mut file = create_relative(&pinned, name)?;
        let confirm = |file: &File| {
            if id(&directory(parent)?)? != identity {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            verify(file, path)
        };
        let result = confirm(&file).and_then(|_| write(&mut file)).and_then(|_| file.sync_all()).and_then(|_| confirm(&file));
        if result.is_err() {
            let _ = delete_on_close(&file);
        }
        result.map(|_| PresetLocation::Requested)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let mut file = create_part(path)?;
        write(&mut file)?;
        file.sync_all().map(|_| PresetLocation::Requested)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    fn junction(root: &Path, target: &str) {
        let status = std::process::Command::new("cmd.exe")
            .current_dir(root)
            .args(["/D", "/C", "mklink", "/J", "selected", target])
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[cfg(windows)]
    #[test]
    fn export_does_not_require_directory_listing() {
        use std::{io::Write, process::Command};
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("drop");
        fs::create_dir(&folder).unwrap();
        // Deny list on this directory only. Child files inherit the normal ACL.
        let acl = |args: &[&str]| Command::new("icacls.exe").arg(&folder).args(args).status().unwrap().success();
        assert!(acl(&["/deny", "*S-1-1-0:(RD)"]));
        let listing = fs::read_dir(&folder);
        let path = folder.join("example.json");
        let result = export(&path, |out| out.write_all(b"{}"));
        assert!(acl(&["/remove:d", "*S-1-1-0"]));
        assert_eq!(listing.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        result.unwrap();
        assert_eq!(fs::read(path).unwrap(), b"{}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn selecting_the_renamed_private_folder_recovers_its_parts_without_scanning_siblings() {
        let root = tempfile::tempdir().unwrap();
        let (_, name) = private_parts(root.path(), true).unwrap();
        let moved = root.path().join("moved");
        fs::rename(root.path().join(name), &moved).unwrap();
        fs::write(moved.join("astarot-test.txt.part"), b"text").unwrap();
        assert!(unfinished(root.path()).unwrap().names.is_empty());
        assert_eq!(unfinished(&moved).unwrap().names, ["astarot-test.txt.part"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_retargeted_junction_cannot_redirect_export_or_hide_a_recording_move() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        let selected = path.join("selected");
        let first = path.join("first");
        let other = path.join("other");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&other).unwrap();
        junction(path, "first");
        let folder = Folder::select(&selected).unwrap();
        let prepared = Destination::prepare(&selected).unwrap();
        let pinned = folder.open().unwrap();
        let recording = folder.path(&pinned).join("speech.txt");
        let file = create_part(&recording).unwrap();
        assert!(folder.check_location(&file, &recording).is_none());
        let result = export(&selected.join("plan.json"), |out| {
            out.write_all(b"settings")?;
            fs::remove_dir(&selected)?;
            junction(path, "other");
            Ok(())
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(!first.join("plan.json").exists());
        assert!(!other.join("plan.json").exists());
        assert!(prepared.confirm(&selected).is_err());
        assert_eq!(folder.check_location(&file, &recording), Some(recording));
        let relative = create_relative(&pinned, "another.json".as_ref()).unwrap();
        assert!(first.join("another.json").is_file());
        assert!(!other.join("another.json").exists());
        drop(relative);
        fs::remove_dir(selected).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_replacement_before_confirmation_receives_no_data() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("selected");
        fs::create_dir(&parent).unwrap();
        let prepared = Destination::prepare(&parent).unwrap();
        fs::rename(&parent, root.path().join("old")).unwrap();
        fs::create_dir(&parent).unwrap();
        assert!(prepared.confirm(&parent).is_err());
        assert!(export_to(&parent.join("plan.json"), &prepared, |_| panic!("unexpected write")).is_err());
        assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn replacing_the_export_parent_cannot_redirect_the_shared_plan() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("selected");
        let moved = root.path().join("moved");
        fs::create_dir(&parent).unwrap();
        let path = parent.join("plan.json");
        let result = export(&path, |file| {
            file.write_all(b"private settings")?;
            fs::rename(&parent, &moved)?;
            fs::create_dir(&parent)
        });
        assert!(!path.exists(), "the replacement directory must stay empty");
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn named_fallback_renames_only_after_sync_without_overwriting() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let selected = Folder::select(root.path()).unwrap();
        let target = selected.path(&selected._selected).join("plan.json");
        let unavailable = || Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP));
        let error = publish_linux(&selected, &target, unavailable(), |file| {
            file.write_all(b"partial")?;
            assert!(!target.exists());
            Err(io::ErrorKind::StorageFull.into())
        }).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        // A competing creator can take the final name while we are writing.
        let raced = publish_linux(&selected, &target, unavailable(), |file| {
            file.write_all(b"ours")?;
            fs::write(&target, b"theirs")
        });
        assert_eq!(raced.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
        fs::remove_file(&target).unwrap();
        publish_linux(&selected, &target, unavailable(), |file| file.write_all(b"complete")).unwrap();
        let conflict = publish_linux(&selected, &target, unavailable(), |file| file.write_all(b"other"));
        assert_eq!(conflict.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target).unwrap(), b"complete");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_export_does_not_delete_a_replacement() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("plan.json");
        let error = export(&path, |file| {
            file.write_all(b"partial")?;
            #[cfg(unix)]
            {
                if path.exists() {
                    fs::rename(&path, root.path().join("original"))?;
                }
                fs::write(&path, b"other")?;
            }
            #[cfg(windows)]
            assert!(fs::rename(&path, root.path().join("original")).is_err());
            Err(io::ErrorKind::StorageFull.into())
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        #[cfg(unix)]
        assert_eq!(fs::read(path).unwrap(), b"other");
        #[cfg(windows)]
        assert!(!path.exists());
    }

    #[test]
    fn removing_the_temporary_link_keeps_the_finished_recording() {
        let root = tempfile::tempdir().unwrap();
        let part = root.path().join("file.part");
        let target = root.path().join("file");
        let file = create_part(&part).unwrap();
        file.sync_all().unwrap();
        link(&file, &part, &target).unwrap();
        cleanup(&file, &part).unwrap();
        drop(file);
        assert!(!part.exists());
        assert!(target.is_file());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_searchable_write_only_folder_allows_publication_without_overwrite() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::set_permissions(path, fs::Permissions::from_mode(0o300)).unwrap();
        let folder = Folder::select(path).unwrap();
        let parent = folder.open().unwrap();
        let parts = folder.parts(&parent).unwrap();
        let part = folder.path(&parts).join("astarot-test.txt.part");
        let file = File::create_new(&part).unwrap();
        file.sync_all().unwrap();
        let target = folder.path(&parent).join("astarot-test.txt");
        link(&file, &part, &target).unwrap();
        assert_eq!(link(&file, &part, &target).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(unfinished(path).unwrap().names.len(), 1);
        fs::remove_file(&part).unwrap();
        let empty = unfinished(path).unwrap();
        assert!(empty.names.is_empty() && !empty.incomplete);
        fs::write(&part, b"new").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(path.join("astarot-old.txt.part"), b"old").unwrap();
        assert_eq!(unfinished(path).unwrap().names.len(), 2);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn cleanup_stays_inside_the_pinned_private_directory() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        let parent = root.path();
        let (handle, name) = private_parts(parent, true).unwrap();
        assert_eq!(handle.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        let folder = Folder::select(parent).unwrap();
        let part = folder.path(&handle).join("astarot-test.txt.part");
        fs::write(&part, b"original").unwrap();
        let original = parent.join("moved");
        fs::rename(parent.join(&name), &original).unwrap();
        let other = parent.join("astarot-test.txt.part");
        fs::write(&other, b"other").unwrap();
        symlink(parent, parent.join(&name)).unwrap();
        assert!(private_parts(parent, true).is_err());
        let recovery = unfinished(parent).unwrap();
        assert!(recovery.incomplete);
        assert_eq!(recovery.names, ["astarot-test.txt.part"]);
        fs::remove_file(&part).unwrap();
        assert_eq!(fs::read(other).unwrap(), b"other");
        assert!(!original.join("astarot-test.txt.part").exists());
        fs::remove_file(parent.join(&name)).unwrap();
        fs::create_dir(parent.join(&name)).unwrap();
        fs::set_permissions(parent.join(&name), fs::Permissions::from_mode(0o770)).unwrap();
        assert!(private_parts(parent, true).is_err());
    }

    #[test]
    fn a_replacement_directory_or_file_cannot_be_reported_as_saved() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("folder");
        fs::create_dir(&path).unwrap();
        let folder = Folder::select(&path).unwrap();
        fs::rename(&path, root.path().join("old")).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(folder.open().is_err());
        let part = path.join("recording.part");
        let file = File::create_new(&part).unwrap();
        file.sync_all().unwrap();
        fs::rename(&part, path.join("original")).unwrap();
        fs::write(&part, b"different").unwrap();
        let target = path.join("recording");
        assert!(link(&file, &part, &target).is_err());
        assert!(!target.exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn published_preset_reports_the_moved_directory() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("selected");
        let moved = root.path().join("moved");
        fs::create_dir(&parent).unwrap();
        let selected = Folder::select(&parent).unwrap();
        let target = selected.path(&selected._selected).join("plan.json");
        let part = parent.join("temp");
        fs::write(&part, b"{}").unwrap();
        let file = File::open(&part).unwrap();
        rename_preset(&selected._selected, &part, &target).unwrap();
        fs::rename(&parent, &moved).unwrap();
        fs::create_dir(&parent).unwrap();
        assert_eq!(published_location(&selected, &file, &target), PresetLocation::Changed(Some(moved.join("plan.json"))));
        assert_eq!(fs::read(moved.join("plan.json")).unwrap(), b"{}");
        assert!(!parent.join("plan.json").exists());
        fs::remove_file(moved.join("plan.json")).unwrap();
        fs::write(moved.join("plan.json"), b"other").unwrap();
        assert_eq!(published_location(&selected, &file, &target), PresetLocation::Changed(None));
    }
}
