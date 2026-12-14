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
    let mut options = File::options();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE};
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(file)
}

pub(super) struct Folder {
    path: PathBuf,
    identity: Id,
    // Prevent inode reuse before the first packet arrives.
    #[cfg(unix)]
    _selected: File,
}

impl Folder {
    pub(super) fn select(path: &Path) -> io::Result<Self> {
        let path = path.canonicalize()?;
        let selected = directory(&path)?;
        Ok(Self {
            path,
            identity: id(&selected)?,
            #[cfg(unix)]
            _selected: selected,
        })
    }

    pub(super) fn open(&self) -> io::Result<File> {
        let handle = directory(&self.path)?;
        if id(&handle)? != self.identity {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(handle)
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

pub(super) fn unfinished(folder: &Path) -> io::Result<Vec<String>> {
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
        match private_parts(&parent, false) {
            Ok((handle, name)) => scan(&mut names, &selected.path(&handle), Path::new(&name))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if names.len() == 64 {
            return Ok(names);
        }
        // Older versions put temporary files alongside finished files.
        if let Err(error) = scan(&mut names, &parent, Path::new(""))
            && (error.kind() != io::ErrorKind::PermissionDenied || names.is_empty())
        {
            return Err(error);
        }
    }
    #[cfg(not(target_os = "linux"))]
    scan(&mut names, folder, Path::new(""))?;
    Ok(names)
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

pub(super) fn link(file: &File, source: &Path, target: &Path) -> io::Result<()> {
    verify(file, source)?;
    #[cfg(target_os = "linux")]
    {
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
    }
    #[cfg(not(target_os = "linux"))]
    fs::hard_link(source, target)?;
    verify(file, target)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(unfinished(path).unwrap().len(), 1);
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(path.join("astarot-old.txt.part"), b"old").unwrap();
        assert_eq!(unfinished(path).unwrap().len(), 2);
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
}
