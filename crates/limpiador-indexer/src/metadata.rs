/*!
# Metadata Extraction

Recupera metadatos extendidos especificos de cada plataforma.
*/

use std::path::Path;

#[derive(Debug, Clone)]
pub struct ExtendedMetadata {
    pub attributes: Vec<(String, String)>,
}

/// Extrae metadatos extendidos segun el sistema operativo.
pub fn extract_extended_metadata(path: &Path) -> Option<ExtendedMetadata> {
    #[cfg(target_os = "windows")]
    {
        return extract_windows_metadata(path);
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "android",
        target_os = "freebsd"
    ))]
    {
        return extract_unix_metadata(path);
    }

    #[cfg(not(any(
        target_os = "windows",
        target_os = "linux",
        target_os = "macos",
        target_os = "android",
        target_os = "freebsd"
    )))]
    {
        let _ = path;
        None
    }
}

#[cfg(target_os = "windows")]
fn extract_windows_metadata(path: &Path) -> Option<ExtendedMetadata> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard,
        FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_ENCRYPTED,
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
        FILE_ATTRIBUTE_TEMPORARY, WIN32_FIND_STREAM_DATA,
    };

    let metadata = std::fs::metadata(path).ok()?;
    let attributes_mask = metadata.file_attributes();

    let mut attributes = Vec::new();

    let flag_map: &[(u32, &str)] = &[
        (FILE_ATTRIBUTE_READONLY.0, "readonly"),
        (FILE_ATTRIBUTE_HIDDEN.0, "hidden"),
        (FILE_ATTRIBUTE_SYSTEM.0, "system"),
        (FILE_ATTRIBUTE_ARCHIVE.0, "archive"),
        (FILE_ATTRIBUTE_COMPRESSED.0, "compressed"),
        (FILE_ATTRIBUTE_ENCRYPTED.0, "encrypted"),
        (FILE_ATTRIBUTE_TEMPORARY.0, "temporary"),
        (FILE_ATTRIBUTE_OFFLINE.0, "offline"),
        (FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0, "not_content_indexed"),
        (FILE_ATTRIBUTE_REPARSE_POINT.0, "reparse_point"),
    ];

    for (bit, label) in flag_map {
        if attributes_mask & bit != 0 {
            attributes.push(("windows.flag".to_string(), label.to_string()));
        }
    }

    // Note: file_index and volume_serial_number are unstable APIs
    // Commenting out until stable or using winapi directly
    // attributes.push((
    //     "windows.file_index".to_string(),
    //     format!("{:08x}{:08x}", metadata.file_index_high(), metadata.file_index_low()),
    // ));
    // attributes.push((
    //     "windows.volume_serial".to_string(),
    //     format!("{:08x}", metadata.volume_serial_number()),
    // ));

    let path_wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut find_data = WIN32_FIND_STREAM_DATA::default();
        let handle = FindFirstStreamW(
            PCWSTR(path_wide.as_ptr()),
            FindStreamInfoStandard,
            &mut find_data as *mut _ as *mut _,
            0,
        );

        if let Ok(h) = handle {
            if h != INVALID_HANDLE_VALUE {
                struct StreamHandle(HANDLE);
                impl Drop for StreamHandle {
                    fn drop(&mut self) {
                        if self.0 != INVALID_HANDLE_VALUE {
                            unsafe {
                                let _ = FindClose(self.0);
                            }
                        }
                    }
                }

                let handle_guard = StreamHandle(h);

                loop {
                    let name = {
                        let raw = &find_data.cStreamName;
                        let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
                        String::from_utf16_lossy(&raw[..len])
                    };

                    if !name.is_empty() && name != "::$DATA" {
                        attributes.push((
                            "windows.stream".to_string(),
                            format!("{} ({} bytes)", name, find_data.StreamSize),
                        ));
                    }

                    let mut find_data_next = WIN32_FIND_STREAM_DATA::default();
                    match FindNextStreamW(handle_guard.0, &mut find_data_next as *mut _ as *mut _) {
                        Ok(_) => {
                            find_data = find_data_next;
                        }
                        Err(_) => {
                            // End of stream or error - break
                            break;
                        }
                    }
                }
            }
        }
    }

    if attributes.is_empty() {
        None
    } else {
        Some(ExtendedMetadata { attributes })
    }
}

#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "android",
    target_os = "freebsd"
))]
fn extract_unix_metadata(path: &Path) -> Option<ExtendedMetadata> {
    use std::os::unix::fs::MetadataExt;

    let metadata = std::fs::metadata(path).ok()?;
    let mut attributes = Vec::new();

    attributes.push(("unix.mode".to_string(), format!("{:o}", metadata.mode())));
    attributes.push(("unix.uid".to_string(), metadata.uid().to_string()));
    attributes.push(("unix.gid".to_string(), metadata.gid().to_string()));
    attributes.push(("unix.device_id".to_string(), metadata.dev().to_string()));
    attributes.push(("unix.inode".to_string(), metadata.ino().to_string()));
    attributes.push(("unix.hard_links".to_string(), metadata.nlink().to_string()));

    if let Ok(xattrs) = xattr::list(path) {
        for name in xattrs {
            let name_str = name.to_string_lossy();
            if let Ok(Some(value)) = xattr::get(path, &name) {
                let key = format!("xattr.{}", name_str);
                let display = if value.is_empty() {
                    "empty".to_string()
                } else if let Ok(as_utf8) = std::str::from_utf8(&value) {
                    format!("\"{}\"", as_utf8.replace('\0', "\\0"))
                } else {
                    format!("{} bytes", value.len())
                };
                attributes.push((key, display));
            } else {
                attributes.push((format!("xattr.{}", name_str), "unavailable".to_string()));
            }
        }
    }

    if attributes.is_empty() {
        None
    } else {
        Some(ExtendedMetadata { attributes })
    }
}
