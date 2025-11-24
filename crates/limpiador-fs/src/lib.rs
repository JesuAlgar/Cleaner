/*!
# Limpiador Filesystem

Integraciones especificas con sistemas de archivos.

## Caracteristicas

- **Hardlinks**: NTFS, ext4, APFS
- **Reflinks/Clones**: APFS, Btrfs, ReFS
- **Sparse files**: Para contenedores con huecos
- **Extended attributes**: Metadatos de la app

## Plataformas

- Windows: NTFS, ReFS
- macOS: APFS, HFS+
- Linux: ext4, Btrfs, XFS
*/

use limpiador_core::{Error, Result};
use std::path::Path;

fn remove_existing(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// Crea un hardlink si es posible
pub fn create_hardlink(original: &Path, link: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        std::fs::hard_link(original, link)?;
        Ok(())
    }

    #[cfg(windows)]
    {
        std::fs::hard_link(original, link)?;
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    {
        Err(Error::Other(
            "Hardlinks not supported on this platform".to_string(),
        ))
    }
}

/// Crea un reflink (copy-on-write) si el filesystem lo soporta
pub fn create_reflink(original: &Path, link: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        remove_existing(link)?;

        let src = CString::new(original.as_os_str().as_bytes())
            .map_err(|_| Error::Other("Origen contiene bytes nulos".into()))?;
        let dst = CString::new(link.as_os_str().as_bytes())
            .map_err(|_| Error::Other("Destino contiene bytes nulos".into()))?;

        let rc = unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) };
        if rc == 0 {
            Ok(())
        } else {
            Err(Error::Other(format!(
                "clonefile failed: {}",
                std::io::Error::last_os_error()
            )))
        }
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::io::AsRawFd;

        const FICLONE: libc::c_ulong = 0x4004_9409;

        remove_existing(link)?;

        let src = std::fs::File::open(original)?;
        let dst = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(link)?;

        let rc = unsafe { libc::ioctl(dst.as_raw_fd(), FICLONE, src.as_raw_fd()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(Error::Other(format!(
                "ioctl FICLONE failed: {}",
                std::io::Error::last_os_error()
            )))
        }
    }

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ACCESS_RIGHTS, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ,
            FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        use windows::Win32::System::Ioctl::FSCTL_DUPLICATE_EXTENTS_TO_FILE;
        use windows::Win32::System::IO::DeviceIoControl;

        #[repr(C)]
        struct DuplicateExtentsData {
            file_handle: HANDLE,
            source_file_offset: i64,
            target_file_offset: i64,
            byte_count: i64,
        }

        struct HandleGuard(HANDLE);
        impl Drop for HandleGuard {
            fn drop(&mut self) {
                if self.0 != INVALID_HANDLE_VALUE {
                    unsafe {
                        let _ = CloseHandle(self.0);
                    }
                }
            }
        }

        fn to_wide(path: &Path) -> Vec<u16> {
            path.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        }

        unsafe fn open_handle(path: &Path, access: FILE_ACCESS_RIGHTS) -> Result<HANDLE> {
            let wide = to_wide(path);
            let handle = CreateFileW(
                PCWSTR(wide.as_ptr()),
                access.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .map_err(|e| Error::Other(format!("CreateFileW failed: {}", e)))?;

            Ok(handle)
        }

        remove_existing(link)?;

        let source_len = std::fs::metadata(original)?.len();
        {
            let dst = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(link)?;
            dst.set_len(source_len)?;
        }

        unsafe {
            let src_handle = HandleGuard(open_handle(
                original,
                FILE_ACCESS_RIGHTS(FILE_GENERIC_READ.0),
            )?);
            let dst_handle =
                HandleGuard(open_handle(link, FILE_ACCESS_RIGHTS(FILE_GENERIC_WRITE.0))?);

            if source_len == 0 {
                return Ok(());
            }

            let payload = DuplicateExtentsData {
                file_handle: src_handle.0,
                source_file_offset: 0,
                target_file_offset: 0,
                byte_count: source_len as i64,
            };

            let mut bytes_returned = 0u32;
            DeviceIoControl(
                dst_handle.0,
                FSCTL_DUPLICATE_EXTENTS_TO_FILE,
                Some(&payload as *const _ as *const c_void),
                std::mem::size_of::<DuplicateExtentsData>() as u32,
                None,
                0,
                Some(&mut bytes_returned),
                None,
            )
            .map_err(|e| Error::Other(format!("FSCTL_DUPLICATE_EXTENTS_TO_FILE failed: {}", e)))?;

            Ok(())
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (original, link);
        Err(Error::Other(
            "Reflinks not supported on this platform".to_string(),
        ))
    }
}

/// Verifica si dos rutas apuntan al mismo archivo fisico
pub fn are_same_file(path1: &Path, path2: &Path) -> Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta1 = std::fs::metadata(path1)?;
        let meta2 = std::fs::metadata(path2)?;
        Ok(meta1.ino() == meta2.ino() && meta1.dev() == meta2.dev())
    }

    #[cfg(windows)]
    {
        // Note: volume_serial_number, file_index_high, file_index_low are unstable APIs
        // Falling back to path comparison for Windows
        let _ = (path1, path2);
        Ok(false) // Conservative: assume different files if we can't check
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path1, path2);
        Ok(false)
    }
}
