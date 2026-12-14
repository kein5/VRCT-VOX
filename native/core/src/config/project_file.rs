//! Read saved plans and presets with the same limits before and during a locked save.
use serde_json::Value;
use std::{
    fs,
    io::{self, ErrorKind::InvalidData, Read},
    path::Path,
};

pub(crate) const LIMIT: u64 = 65536;

/// Check the handle we will read, even if another writer replaces the directory entry.
pub(crate) fn open_plan(path: &Path) -> io::Result<fs::File> {
    open_regular(path, LIMIT)
}

pub(crate) fn open_regular(path: &Path, limit: u64) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Never wait for a FIFO writer or follow a substituted final symlink.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_NOCTTY);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err(InvalidData.into());
    }
    Ok(file)
}

fn fields(value: &Value) -> usize {
    match value {
        Value::Object(map) => map.len() + map.values().map(fields).sum::<usize>(),
        Value::Array(list) => list.iter().map(fields).sum(),
        _ => 0,
    }
}

fn member_count(bytes: &[u8]) -> usize {
    let mut quoted = false;
    let mut count = 0;
    let mut iter = bytes.iter();
    while let Some(byte) = iter.next() {
        match *byte {
            b'"' => quoted = !quoted,
            b'\\' if quoted => {
                iter.next();
            }
            b':' if !quoted => count += 1,
            _ => {}
        }
    }
    count
}

pub(crate) fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    // The file can grow after the handle's metadata was checked.
    open_plan(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(InvalidData.into());
    }
    Ok(bytes)
}

pub(crate) fn read(path: &Path) -> io::Result<Value> {
    parse_json(&read_bytes(path)?)
}

pub(crate) fn parse_json(bytes: &[u8]) -> io::Result<Value> {
    let data: Value = serde_json::from_slice(bytes)?;
    // A fixed document cannot have two definitions for the same edge.
    // Every colon outside strings belongs to exactly one object member.
    if member_count(bytes) != fields(&data) {
        return Err(InvalidData.into());
    }
    Ok(data)
}
