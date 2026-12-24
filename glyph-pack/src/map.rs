//! Read-only file contents: mapped where possible, so the kernel shares the pages with its
//! file cache, loads only what is read and can drop them under memory pressure.
use std::{fs::File, io::Read, ops::Deref, path::Path};

pub enum Bytes {
    Owned(Vec<u8>),
    #[cfg(unix)]
    Mapped {
        address: std::ptr::NonNull<u8>,
        length: usize,
    },
}

// SAFETY: a mapping is private, read-only and owned by this value until drop.
unsafe impl Send for Bytes {}
unsafe impl Sync for Bytes {}

impl Bytes {
    /// Maps a file, or reads it where mapping is unavailable. Meant for files replaced by
    /// rename, never rewritten in place: truncating a mapped file faults its readers.
    pub fn map(path: &Path) -> std::io::Result<Self> {
        let mut file = File::open(path)?;
        #[cfg(unix)]
        if let Some(mapped) = Self::map_file(&file)? {
            return Ok(mapped);
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(Self::Owned(bytes))
    }

    #[cfg(unix)]
    fn map_file(file: &File) -> std::io::Result<Option<Self>> {
        use std::os::fd::AsRawFd;
        let Ok(length) = usize::try_from(file.metadata()?.len()) else {
            return Ok(None);
        };
        if length == 0 {
            return Ok(None);
        }
        // SAFETY: a fresh read-only private mapping of an open file; the result is checked.
        let address = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                length,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Ok(None);
        }
        Ok(std::ptr::NonNull::new(address.cast()).map(|address| Self::Mapped { address, length }))
    }
}

impl Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            // SAFETY: the mapping covers `length` readable bytes for as long as `self` lives.
            #[cfg(unix)]
            Self::Mapped { address, length } => unsafe {
                std::slice::from_raw_parts(address.as_ptr(), *length)
            },
        }
    }
}

#[cfg(unix)]
impl Drop for Bytes {
    fn drop(&mut self) {
        if let Self::Mapped { address, length } = self {
            // SAFETY: unmaps exactly what `map_file` mapped, once.
            unsafe { libc::munmap(address.as_ptr().cast(), *length) };
        }
    }
}
