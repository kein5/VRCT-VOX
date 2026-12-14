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

pub(super) fn verify(file: &File, path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.is_file() || id(file)? != id(&File::open(path)?)? {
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
