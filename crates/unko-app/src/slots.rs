//! Save-state slot naming, metadata and pruning.
//!
//! A game's states already live at `<stem>.<core>.slotN.state` with a
//! `64x60` RGBA `.thumb` sidecar. This module adds a `.meta` sidecar with a
//! user-visible name, the emulated frame and the save time, and keeps the
//! three files of a slot in sync.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "linux")]
mod linux_acl {
    use std::ffi::{c_char, c_void, CString};
    use std::io;
    #[cfg(test)]
    use std::os::unix::ffi::OsStrExt;
    #[cfg(test)]
    use std::path::Path;

    const ACL_XATTR_NAME: &[u8] = b"system.posix_acl_access\0";
    const ENODATA: i32 = 61;
    const EOPNOTSUPP: i32 = 95;
    const ERANGE: i32 = 34;

    extern "C" {
        fn getxattr(
            path: *const c_char,
            name: *const c_char,
            value: *mut c_void,
            size: usize,
        ) -> isize;
        fn fgetxattr(fd: i32, name: *const c_char, value: *mut c_void, size: usize) -> isize;
        fn fsetxattr(
            fd: i32,
            name: *const c_char,
            value: *const c_void,
            size: usize,
            flags: i32,
        ) -> i32;
        fn fremovexattr(fd: i32, name: *const c_char) -> i32;
    }

    #[cfg(test)]
    fn c_path(path: &Path) -> io::Result<CString> {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains interior NUL"))
    }

    enum AclTarget<'a> {
        #[cfg_attr(not(test), allow(dead_code))]
        Path(&'a CString),
        Fd(i32),
    }

    impl AclTarget<'_> {
        fn getxattr(&self, value: *mut c_void, size: usize) -> isize {
            // SAFETY: path is NUL-terminated or fd is a live descriptor for
            // the call, ACL_XATTR_NAME is NUL-terminated, and value is valid
            // for size bytes (or null when size is 0).
            #[allow(unsafe_code)]
            unsafe {
                match self {
                    Self::Path(path) => {
                        getxattr(path.as_ptr(), ACL_XATTR_NAME.as_ptr().cast(), value, size)
                    }
                    Self::Fd(fd) => fgetxattr(*fd, ACL_XATTR_NAME.as_ptr().cast(), value, size),
                }
            }
        }
    }

    fn read_access_acl_target(target: AclTarget<'_>) -> io::Result<Option<Vec<u8>>> {
        loop {
            // SAFETY: a null value pointer with size 0 queries the required
            // size through a live path or descriptor.
            #[allow(unsafe_code)]
            let size = target.getxattr(std::ptr::null_mut(), 0);
            if size < 0 {
                let err = io::Error::last_os_error();
                if matches!(err.raw_os_error(), Some(ENODATA | EOPNOTSUPP)) {
                    return Ok(None);
                }
                return Err(err);
            }
            if size == 0 {
                return Ok(None);
            }
            let mut buffer = vec![0u8; size as usize];
            let got = target.getxattr(buffer.as_mut_ptr().cast(), buffer.len());
            if got >= 0 {
                buffer.truncate(got as usize);
                return Ok(Some(buffer));
            }
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERANGE) {
                continue;
            }
            return Err(err);
        }
    }

    #[cfg(test)]
    pub(super) fn read_access_acl(path: &Path) -> io::Result<Option<Vec<u8>>> {
        let c_path = c_path(path)?;
        read_access_acl_target(AclTarget::Path(&c_path))
    }

    pub(super) fn read_access_acl_fd(file: &std::fs::File) -> io::Result<Option<Vec<u8>>> {
        use std::os::unix::io::AsRawFd;
        read_access_acl_target(AclTarget::Fd(file.as_raw_fd()))
    }

    pub(super) fn write_access_acl_fd(file: &std::fs::File, acl: &[u8]) -> io::Result<()> {
        use std::os::unix::io::AsRawFd;
        // SAFETY: file is a live descriptor for the call, ACL_XATTR_NAME is
        // NUL-terminated, and acl is readable for its length.
        #[allow(unsafe_code)]
        let rc = unsafe {
            fsetxattr(
                file.as_raw_fd(),
                ACL_XATTR_NAME.as_ptr().cast(),
                acl.as_ptr().cast(),
                acl.len(),
                0,
            )
        };
        if rc == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn remove_access_acl_fd(file: &std::fs::File) -> io::Result<()> {
        use std::os::unix::io::AsRawFd;
        // SAFETY: file is a live descriptor for the call and ACL_XATTR_NAME is
        // NUL-terminated.
        #[allow(unsafe_code)]
        let rc = unsafe { fremovexattr(file.as_raw_fd(), ACL_XATTR_NAME.as_ptr().cast()) };
        if rc == -1 {
            let err = io::Error::last_os_error();
            if matches!(err.raw_os_error(), Some(ENODATA | EOPNOTSUPP)) {
                return Ok(());
            }
            return Err(err);
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn read_linux_access_acl_fd(file: &fs::File) -> io::Result<Option<Vec<u8>>> {
    linux_acl::read_access_acl_fd(file)
}

#[cfg(target_os = "linux")]
pub(crate) fn write_linux_access_acl_fd(file: &fs::File, acl: &[u8]) -> io::Result<()> {
    linux_acl::write_access_acl_fd(file, acl)
}

#[cfg(target_os = "linux")]
pub(crate) fn remove_linux_access_acl_fd(file: &fs::File) -> io::Result<()> {
    linux_acl::remove_access_acl_fd(file)
}

#[cfg(target_os = "macos")]
pub(crate) mod macos_acl {
    use std::ffi::{c_char, c_int, c_uint, c_void, CString};
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::{AsRawFd, FromRawFd};
    use std::path::Path;

    const ACL_TYPE_EXTENDED: c_int = 0x0000_0100;
    const ACL_FIRST_ENTRY: c_int = 0;
    const ACL_NEXT_ENTRY: c_int = -1;
    const ACL_EXTENDED_ALLOW: c_int = 1;
    /// Darwin `sys/acl.h`: the ACL is not inherited by child entries.
    const ACL_FLAG_NO_INHERIT: c_uint = 1 << 17;
    const ENOENT: i32 = 2;
    const EINVAL: i32 = 22;
    const ENOTSUP: i32 = 45;
    const EOPNOTSUPP: i32 = 102;
    /// Darwin `fcntl.h` open flags for exclusive owner-only creation.
    const O_WRONLY: c_int = 0x0001;
    const O_CREAT: c_int = 0x0200;
    const O_EXCL: c_int = 0x0800;
    const O_CLOEXEC: c_int = 0x0100_0000;
    /// Darwin `sys/filesec.h` filesec property selectors.
    const FILESEC_MODE: c_int = 4;
    const FILESEC_ACL: c_int = 5;
    /// Darwin `sys/acl.h` write-class permissions: write data, delete,
    /// append data, delete child, write attributes, write extended
    /// attributes, write security, and change owner.
    const WRITE_PERM_MASK: u64 =
        (1 << 2) | (1 << 4) | (1 << 5) | (1 << 6) | (1 << 8) | (1 << 10) | (1 << 12) | (1 << 13);

    extern "C" {
        fn acl_get_file(path: *const c_char, acl_type: c_int) -> *mut c_void;
        fn acl_get_fd_np(fd: c_int, acl_type: c_int) -> *mut c_void;
        fn acl_set_fd_np(fd: c_int, acl: *mut c_void, acl_type: c_int) -> c_int;
        fn acl_from_text(text: *const c_char) -> *mut c_void;
        fn acl_to_text(acl: *mut c_void, len_p: *mut isize) -> *mut c_char;
        fn acl_init(count: c_int) -> *mut c_void;
        fn acl_get_entry(acl: *mut c_void, entry_id: c_int, entry_p: *mut *mut c_void) -> c_int;
        fn acl_get_tag_type(entry: *mut c_void, tag_type_p: *mut c_int) -> c_int;
        fn acl_get_permset_mask_np(entry: *mut c_void, mask_p: *mut u64) -> c_int;
        fn acl_get_flagset_np(obj: *mut c_void, flagset: *mut *mut c_void) -> c_int;
        fn acl_add_flag_np(flagset: *mut c_void, flag: c_uint) -> c_int;
        fn acl_free(obj: *mut c_void) -> c_int;
        fn filesec_init() -> *mut c_void;
        fn filesec_free(security: *mut c_void);
        fn filesec_set_property(
            security: *mut c_void,
            property: c_int,
            value: *const c_void,
        ) -> c_int;
        fn openx_np(path: *const c_char, oflags: c_int, sec: *mut c_void) -> c_int;
        fn mkdirx_np(path: *const c_char, sec: *mut c_void) -> c_int;
    }

    fn c_path(path: &Path) -> io::Result<CString> {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains interior NUL"))
    }

    /// Builds a Darwin filesec with `mode` and an empty extended ACL carrying
    /// `ACL_FLAG_NO_INHERIT`, runs `action` with it, then frees it.
    fn with_restricted_filesec<T>(
        mode: u16,
        action: impl FnOnce(*mut c_void) -> io::Result<T>,
    ) -> io::Result<T> {
        // SAFETY: acl_init returns either null or an empty acl_t owned by us.
        #[allow(unsafe_code)]
        let acl = unsafe { acl_init(0) };
        if acl.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut flagset: *mut c_void = std::ptr::null_mut();
        // SAFETY: acl is a valid acl_t until freed below and flagset points to
        // a live stack slot written by acl_get_flagset_np.
        #[allow(unsafe_code)]
        let flagset_rc = unsafe { acl_get_flagset_np(acl, &mut flagset) };
        if flagset_rc != 0 {
            let err = io::Error::last_os_error();
            // SAFETY: acl was returned by acl_init above and has not been freed.
            #[allow(unsafe_code)]
            let _ = unsafe { acl_free(acl) };
            return Err(err);
        }
        // SAFETY: flagset is the acl_flagset_t of acl, valid until acl is freed.
        #[allow(unsafe_code)]
        let flag_rc = unsafe { acl_add_flag_np(flagset, ACL_FLAG_NO_INHERIT) };
        if flag_rc != 0 {
            let err = io::Error::last_os_error();
            // SAFETY: acl was returned by acl_init above and has not been freed.
            #[allow(unsafe_code)]
            let _ = unsafe { acl_free(acl) };
            return Err(err);
        }
        // SAFETY: filesec_init returns either null or a filesec_t owned by us.
        #[allow(unsafe_code)]
        let security = unsafe { filesec_init() };
        if security.is_null() {
            let err = io::Error::last_os_error();
            // SAFETY: acl was returned by acl_init above and has not been freed.
            #[allow(unsafe_code)]
            let _ = unsafe { acl_free(acl) };
            return Err(err);
        }
        let outcome = (|| -> io::Result<T> {
            // SAFETY: security is a valid filesec_t until freed below and mode
            // is a live Darwin mode_t read by filesec_set_property.
            #[allow(unsafe_code)]
            let mode_rc = unsafe {
                filesec_set_property(security, FILESEC_MODE, std::ptr::from_ref(&mode).cast())
            };
            if mode_rc != 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: security is a valid filesec_t and acl is a valid acl_t;
            // filesec_set_property copies the ACL from the pointer to the acl_t.
            #[allow(unsafe_code)]
            let acl_rc = unsafe {
                filesec_set_property(security, FILESEC_ACL, std::ptr::from_ref(&acl).cast())
            };
            if acl_rc != 0 {
                return Err(io::Error::last_os_error());
            }
            action(security)
        })();
        // SAFETY: security was returned by filesec_init above and has not been
        // freed.
        #[allow(unsafe_code)]
        let _ = unsafe { filesec_free(security) };
        // SAFETY: acl was returned by acl_init above and has not been freed.
        #[allow(unsafe_code)]
        let _ = unsafe { acl_free(acl) };
        outcome
    }

    /// Exclusively creates `path` with mode `0o600` and an empty extended ACL
    /// carrying `ACL_FLAG_NO_INHERIT`, atomically at open time.
    ///
    /// The initial filesec is applied by `openx_np` while the inode is
    /// created. Because the initial ACL carries `ACL_FLAG_NO_INHERIT`, XNU's
    /// ACL inheritance (kauth_acl_inherit) does not fetch the parent
    /// directory's inheritable entries, so no descriptor can be opened under
    /// inherited read access before the file is restricted.
    pub(super) fn create_restricted_new(path: &Path) -> io::Result<std::fs::File> {
        let path = c_path(path)?;
        with_restricted_filesec(0o600, |security| {
            // SAFETY: path is NUL-terminated, security is a valid filesec_t
            // until freed by the caller, and openx_np does not take ownership.
            #[allow(unsafe_code)]
            let fd = unsafe {
                openx_np(
                    path.as_ptr(),
                    O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC,
                    security,
                )
            };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: fd is a newly opened descriptor owned by us and
            // File::from_raw_fd takes ownership of it.
            #[allow(unsafe_code)]
            Ok(unsafe { std::fs::File::from_raw_fd(fd) })
        })
    }

    /// Exclusively creates `path` as a mode `0o700` directory with an empty
    /// extended ACL carrying `ACL_FLAG_NO_INHERIT`, so parent inheritable ACL
    /// entries are not applied at mkdir time.
    pub(super) fn create_restricted_dir(path: &Path) -> io::Result<()> {
        let path = c_path(path)?;
        with_restricted_filesec(0o700, |security| {
            // SAFETY: path is NUL-terminated and security is a valid filesec_t
            // until freed by the caller; mkdirx_np does not take ownership.
            #[allow(unsafe_code)]
            let rc = unsafe { mkdirx_np(path.as_ptr(), security) };
            if rc != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        })
    }

    /// Copies the source file's extended ACL onto the open `target` handle
    /// from the open source handle so the ACL belongs to the same inode whose
    /// ownership and mode were captured.
    ///
    /// Applying through the target descriptor rather than its path keeps the
    /// ACL bound to the exclusively created temp inode even if the path name
    /// is swapped in a shared directory.
    pub(crate) fn copy_access_acl_from_fd(
        source: &std::fs::File,
        target: &std::fs::File,
    ) -> io::Result<()> {
        let source_fd = source.as_raw_fd();
        // SAFETY: source_fd is a live descriptor owned by the caller for the
        // duration of this call and acl_get_fd_np returns either null or an
        // acl_t owned by us.
        #[allow(unsafe_code)]
        let acl = unsafe { acl_get_fd_np(source_fd, ACL_TYPE_EXTENDED) };
        if acl.is_null() {
            let err = io::Error::last_os_error();
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::Unsupported
            ) || matches!(err.raw_os_error(), Some(0 | ENOENT | ENOTSUP | EOPNOTSUPP))
            {
                return Ok(());
            }
            return Err(err);
        }
        // SAFETY: target.as_raw_fd() is a live descriptor owned by the caller
        // for the duration of this call, acl is a valid acl_t until freed
        // below, and acl_set_fd_np does not take ownership.
        #[allow(unsafe_code)]
        let rc = unsafe { acl_set_fd_np(target.as_raw_fd(), acl, ACL_TYPE_EXTENDED) };
        let result = if rc == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        };
        // SAFETY: acl was returned by acl_get_fd_np above and has not been freed.
        #[allow(unsafe_code)]
        let _ = unsafe { acl_free(acl) };
        result
    }

    /// Fetches the extended ACL on an open descriptor, treating a missing ACL
    /// or unsupported filesystem as `None`. Other read errors are returned so
    /// callers fail closed.
    fn fd_extended_acl(fd: c_int) -> io::Result<Option<*mut c_void>> {
        // SAFETY: fd is a live descriptor owned by the caller for the
        // duration of this call and acl_get_fd_np returns either null or an
        // acl_t owned by us.
        #[allow(unsafe_code)]
        let acl = unsafe { acl_get_fd_np(fd, ACL_TYPE_EXTENDED) };
        if acl.is_null() {
            let err = io::Error::last_os_error();
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::Unsupported
            ) || matches!(err.raw_os_error(), Some(0 | ENOENT | ENOTSUP | EOPNOTSUPP))
            {
                return Ok(None);
            }
            return Err(err);
        }
        Ok(Some(acl))
    }

    /// Returns the Darwin canonical text bytes for an ACL.
    fn acl_text_bytes(acl: *mut c_void) -> io::Result<Vec<u8>> {
        let mut len: isize = 0;
        // SAFETY: acl is a valid acl_t owned by the caller for the duration of
        // this call and acl_to_text returns either null or an acl_free-able
        // string.
        #[allow(unsafe_code)]
        let text = unsafe { acl_to_text(acl, &mut len) };
        if text.is_null() {
            return Err(io::Error::last_os_error());
        }
        let result = if len < 0 {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "negative ACL text length",
            ))
        } else {
            // SAFETY: acl_to_text wrote len bytes at text, valid until freed.
            #[allow(unsafe_code)]
            let bytes = unsafe { std::slice::from_raw_parts(text.cast::<u8>(), len as usize) };
            Ok(bytes.to_vec())
        };
        // SAFETY: text was returned by acl_to_text and has not been freed.
        #[allow(unsafe_code)]
        let _ = unsafe { acl_free(text.cast()) };
        result
    }

    /// Reads the extended ACL bytes for an open file descriptor.
    ///
    /// Returns `Ok(None)` when the file has no extended ACL (including
    /// unsupported filesystems); other ACL read or text-conversion errors are
    /// returned so callers fail closed.
    pub(crate) fn extended_acl_bytes_fd(file: &std::fs::File) -> io::Result<Option<Vec<u8>>> {
        let Some(acl) = fd_extended_acl(file.as_raw_fd())? else {
            return Ok(None);
        };
        let result = acl_text_bytes(acl);
        // SAFETY: acl was returned by acl_get_fd_np above and has not been
        // freed yet.
        #[allow(unsafe_code)]
        let _ = unsafe { acl_free(acl) };
        result.map(Some)
    }

    /// Parses Darwin canonical ACL text bytes and applies the ACL through
    /// `target`'s open descriptor.
    ///
    /// Applying through the target descriptor keeps the ACL bound to the same
    /// inode whose ownership and mode were captured, even if the temp path
    /// name is swapped in a shared directory.
    pub(crate) fn write_access_acl_fd(target: &std::fs::File, text: &[u8]) -> io::Result<()> {
        let text = CString::new(text).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "captured ACL text contains an interior NUL",
            )
        })?;
        // SAFETY: text is NUL-terminated and acl_from_text returns either null
        // or an acl_t owned by us.
        #[allow(unsafe_code)]
        let acl = unsafe { acl_from_text(text.as_ptr()) };
        if acl.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: target.as_raw_fd() is a live descriptor owned by the caller
        // for the duration of this call, acl is a valid acl_t until freed
        // below, and acl_set_fd_np does not take ownership.
        #[allow(unsafe_code)]
        let rc = unsafe { acl_set_fd_np(target.as_raw_fd(), acl, ACL_TYPE_EXTENDED) };
        let result = if rc == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        };
        // SAFETY: acl was returned by acl_from_text above and has not been
        // freed.
        #[allow(unsafe_code)]
        let _ = unsafe { acl_free(acl) };
        result
    }

    /// Clears a file's extended ACL through its open file descriptor.
    ///
    /// Darwin's `acl_get_fd_np` returns null when the file has no extended
    /// ACL (with errno 0 or ENOENT/ENOTSUP/EOPNOTSUPP), which is already the
    /// desired state. When an ACL exists it is replaced with an empty ACL,
    /// which APFS treats as removing the extended ACL.
    pub(crate) fn clear_extended_acl(file: &std::fs::File) -> io::Result<()> {
        let fd = file.as_raw_fd();
        // SAFETY: fd is a live descriptor owned by the caller for the
        // duration of this call and acl_get_fd_np returns either null or an
        // acl_t owned by us.
        #[allow(unsafe_code)]
        let existing = unsafe { acl_get_fd_np(fd, ACL_TYPE_EXTENDED) };
        if existing.is_null() {
            let err = io::Error::last_os_error();
            return match err.raw_os_error() {
                Some(0) | Some(ENOENT) | Some(ENOTSUP) | Some(EOPNOTSUPP) => Ok(()),
                _ => Err(err),
            };
        }
        // SAFETY: existing was returned by acl_get_fd_np above and has not
        // been freed yet.
        #[allow(unsafe_code)]
        let _ = unsafe { acl_free(existing) };
        // SAFETY: acl_init returns either null or an empty acl_t owned by us.
        #[allow(unsafe_code)]
        let empty = unsafe { acl_init(0) };
        if empty.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd is live, empty is a valid empty acl_t until freed below,
        // and acl_set_fd_np does not take ownership.
        #[allow(unsafe_code)]
        let rc = unsafe { acl_set_fd_np(fd, empty, ACL_TYPE_EXTENDED) };
        let result = if rc == 0 {
            Ok(())
        } else {
            let err = io::Error::last_os_error();
            if matches!(err.raw_os_error(), Some(ENOENT | ENOTSUP | EOPNOTSUPP)) {
                Ok(())
            } else {
                Err(err)
            }
        };
        // SAFETY: empty was returned by acl_init above and has not been freed.
        #[allow(unsafe_code)]
        let _ = unsafe { acl_free(empty) };
        result
    }

    /// Whether the extended ACL at `path` has any allow entry granting a
    /// write-class permission.
    ///
    /// A missing extended ACL (including unsupported filesystems) has no
    /// write-granting entry and returns `Ok(false)`. Any ACL read or parse
    /// error is returned so callers can fail closed.
    pub(super) fn path_extended_acl_has_write_allow(path: &Path) -> io::Result<bool> {
        let path = c_path(path)?;
        // SAFETY: path is NUL-terminated and acl_get_file returns either null
        // or an acl_t owned by us.
        #[allow(unsafe_code)]
        let acl = unsafe { acl_get_file(path.as_ptr(), ACL_TYPE_EXTENDED) };
        if acl.is_null() {
            let err = io::Error::last_os_error();
            return match err.raw_os_error() {
                Some(0) | Some(ENOENT) | Some(ENOTSUP) | Some(EOPNOTSUPP) => Ok(false),
                _ => Err(err),
            };
        }
        let outcome = (|| -> io::Result<bool> {
            let mut entry_id = ACL_FIRST_ENTRY;
            loop {
                let mut entry: *mut c_void = std::ptr::null_mut();
                // SAFETY: acl is a valid acl_t for the loop and entry points to
                // a live stack slot written by acl_get_entry.
                #[allow(unsafe_code)]
                let rc = unsafe { acl_get_entry(acl, entry_id, &mut entry) };
                if rc != 0 {
                    // Darwin returns 0 on success and -1 with errno EINVAL
                    // when the ACL has no more entries.
                    let err = io::Error::last_os_error();
                    if err.raw_os_error() == Some(EINVAL) {
                        return Ok(false);
                    }
                    return Err(err);
                }
                entry_id = ACL_NEXT_ENTRY;
                let mut tag: c_int = 0;
                // SAFETY: entry is a valid acl_entry_t owned by acl and tag
                // points to a live stack slot.
                #[allow(unsafe_code)]
                let tag_rc = unsafe { acl_get_tag_type(entry, &mut tag) };
                if tag_rc != 0 {
                    return Err(io::Error::last_os_error());
                }
                if tag != ACL_EXTENDED_ALLOW {
                    continue;
                }
                let mut mask: u64 = 0;
                // SAFETY: entry is a valid acl_entry_t owned by acl and mask
                // points to a live stack slot.
                #[allow(unsafe_code)]
                let mask_rc = unsafe { acl_get_permset_mask_np(entry, &mut mask) };
                if mask_rc != 0 {
                    return Err(io::Error::last_os_error());
                }
                if mask & WRITE_PERM_MASK != 0 {
                    return Ok(true);
                }
            }
        })();
        // SAFETY: acl was returned by acl_get_file above and has not been freed.
        #[allow(unsafe_code)]
        let _ = unsafe { acl_free(acl) };
        outcome
    }
}

/// Number of slots offered by the frontend (0-9).
pub const SLOT_COUNT: u8 = 10;
/// Longest accepted slot name, in characters.
const NAME_LIMIT: usize = 40;

/// Metadata stored beside one state file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotMeta {
    /// User-visible name; empty means the default.
    pub name: String,
    /// Emulated frame at the save point.
    pub frame: u64,
    /// Unix seconds when the state was written.
    pub saved_unix: u64,
}

impl SlotMeta {
    /// Serializes the on-disk key/value form.
    #[must_use]
    pub fn to_text(&self) -> String {
        format!(
            "# Unko save-state metadata\nname={}\nframe={}\nsaved={}\n",
            self.name, self.frame, self.saved_unix
        )
    }

    /// Parses the on-disk form, ignoring unknown keys and comments.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let mut meta = Self {
            name: String::new(),
            frame: 0,
            saved_unix: 0,
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "name" => meta.name = sanitize_slot_name(value).unwrap_or_default(),
                "frame" => meta.frame = value.trim().parse().unwrap_or(0),
                "saved" => meta.saved_unix = value.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
        meta
    }
}

/// Bounded FNV-1a hash of a byte slice, optionally folding ASCII case.
fn path_name_hash_bytes(bytes: &[u8], fold_ascii_case: bool) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = FNV_OFFSET;
    for &byte in bytes {
        let byte = if fold_ascii_case {
            byte.to_ascii_lowercase()
        } else {
            byte
        };
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Bounded FNV-1a hash of a file name, optionally folding ASCII case.
fn name_hash_bytes(name: &std::ffi::OsStr, fold_ascii_case: bool) -> u64 {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        name.as_bytes()
    };
    #[cfg(not(unix))]
    let lossy = name.to_string_lossy();
    #[cfg(not(unix))]
    let bytes = lossy.as_bytes();
    path_name_hash_bytes(bytes, fold_ascii_case)
}

/// Bounded FNV-1a hash of a path's ASCII-case-folded basename.
///
/// ASCII letters are folded to lowercase so a game stem or core id that
/// differs only by ASCII case derives the same hidden sibling paths on a
/// case-insensitive filesystem. Used for the writer-lock identity and as the
/// missing-state fallback marker identity.
pub(crate) fn path_name_hash(path: &Path) -> u64 {
    let Some(name) = path.file_name() else {
        return path_name_hash_bytes(&[], true);
    };
    name_hash_bytes(name, true)
}

/// Hash of the raw (non-folded) basename of `path`.
fn raw_basename_hash(path: &Path) -> u64 {
    let Some(name) = path.file_name() else {
        return path_name_hash_bytes(&[], false);
    };
    name_hash_bytes(name, false)
}

/// Hash of the canonical stored basename of `state_path` without folding case,
/// or `None` when the path cannot be canonicalized.
fn canonical_state_identity_hash(state_path: &Path) -> Option<u64> {
    let canonical = fs::canonicalize(state_path).ok()?;
    let name = canonical.file_name()?;
    Some(name_hash_bytes(name, false))
}

/// Bounded identity hash for a slot's cleanup marker, temp files and writer
/// lock.
///
/// When the state file exists, canonicalize it. On a case-sensitive filesystem
/// hash the stored canonical basename without folding case so two state files
/// whose names differ only by case keep distinct marker identities. On a
/// case-insensitive filesystem hash the ASCII-case-folded basename instead so
/// any case-only rename of the same file keeps one stable marker identity and
/// path. If the state path cannot be canonicalized (the state file is missing
/// or unreadable), fall back to the folded basename hash.
pub(crate) fn marker_path_hash(state_path: &Path) -> u64 {
    match canonical_state_identity_hash(state_path) {
        Some(canonical) => {
            if state_basename_case_insensitive(state_path) {
                path_name_hash(state_path)
            } else {
                canonical
            }
        }
        None => path_name_hash(state_path),
    }
}

/// State basename identity recorded in a cleanup marker, and whether it uses
/// the ASCII-case-folded basename on a case-insensitive filesystem.
///
/// When the state file exists this is the ASCII-case-folded basename hash on a
/// case-insensitive filesystem (so a case-only publish rename still matches)
/// and the canonical stored basename hash on a case-sensitive filesystem (so
/// case-distinct slots stay isolated). When the state is missing it is the
/// caller's raw basename hash so a differently-cased missing alias cannot
/// retire a marker created for another spelling.
pub(crate) fn marker_state_identity_hash(state_path: &Path) -> (u64, bool) {
    match canonical_state_identity_hash(state_path) {
        Some(canonical) => {
            if state_basename_case_insensitive(state_path) {
                (path_name_hash(state_path), true)
            } else {
                (canonical, false)
            }
        }
        None => (raw_basename_hash(state_path), false),
    }
}

/// Whether a marker's recorded state identity names the live state, given
/// whether the caller's state path is a regular file, whether the session was
/// created with a folded identity on a case-insensitive filesystem, and
/// whether the filesystem treats the current basename and its toggled ASCII
/// case as the same file.
fn marker_state_identity_matches(
    state_path: &Path,
    state_regular: bool,
    parsed_identity: u64,
    parsed_folded_identity: bool,
    case_insensitive_alias: bool,
) -> bool {
    if state_regular {
        canonical_state_identity_hash(state_path) == Some(parsed_identity)
            || (path_name_hash(state_path) == parsed_identity && case_insensitive_alias)
    } else if parsed_folded_identity {
        path_name_hash(state_path) == parsed_identity
    } else {
        raw_basename_hash(state_path) == parsed_identity
    }
}

/// Toggles the first ASCII alphabetic byte/character of a basename, or returns
/// \`None\` when it has none.
fn toggled_ascii_case_basename(name: &std::ffi::OsStr) -> Option<std::ffi::OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let mut bytes = name.as_bytes().to_vec();
        let byte = bytes.iter_mut().find(|byte| byte.is_ascii_alphabetic())?;
        *byte = if byte.is_ascii_lowercase() {
            byte.to_ascii_uppercase()
        } else {
            byte.to_ascii_lowercase()
        };
        Some(std::ffi::OsString::from_vec(bytes))
    }
    #[cfg(not(unix))]
    {
        let text = name.to_str()?;
        let mut toggled = String::with_capacity(text.len());
        let mut changed = false;
        for ch in text.chars() {
            if !changed && ch.is_ascii_alphabetic() {
                toggled.push(if ch.is_ascii_lowercase() {
                    ch.to_ascii_uppercase()
                } else {
                    ch.to_ascii_lowercase()
                });
                changed = true;
            } else {
                toggled.push(ch);
            }
        }
        changed.then(|| toggled.into())
    }
}

/// Whether the filesystem resolves a toggled ASCII-case spelling of the state
/// basename to the same existing file. Used only to match a cleanup marker
/// created under the pre-publication stored casing after a case-changing
/// publish rename was interrupted before marker retargeting; on a
/// case-sensitive filesystem this is false so case-distinct slots stay apart.
fn state_basename_case_insensitive(state_path: &Path) -> bool {
    let Some(toggled) = state_path.file_name().and_then(toggled_ascii_case_basename) else {
        return false;
    };
    let toggled_path = state_path.with_file_name(toggled);
    matches!(
        (
            fs::canonicalize(state_path),
            fs::canonicalize(&toggled_path),
        ),
        (Ok(current), Ok(alias)) if current == alias
    )
}

/// Magic prefix of the current-format Unko save state.
const CURRENT_STATE_MAGIC: &[u8; 8] = b"UNKOST25";

/// Effective user id of the current process on Unix.
#[cfg(unix)]
fn current_euid() -> u32 {
    extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: geteuid takes no arguments, cannot fail and has no side effects.
    #[allow(unsafe_code)]
    let euid = unsafe { geteuid() };
    euid
}

/// Classifies one DACL ACE for cleanup-marker write-authority verification.
///
/// Only an allow ACE that grants a write-class access right to a principal
/// other than the marker owner makes the marker untrusted. Deny ACEs never
/// grant access; unknown (for example object or callback) ACE types cannot be
/// proven harmless and are rejected conservatively. This pure policy is shared
/// with the Windows DACL verification and unit-tested on every host.
#[cfg(any(windows, test))]
const fn acl_ace_grants_untrusted_write(
    ace_type: u8,
    access_mask: u32,
    sid_is_owner: bool,
) -> bool {
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    const ACCESS_DENIED_ACE_TYPE: u8 = 1;
    const WRITE_ACCESS_MASK: u32 = 0x0000_0002 // FILE_WRITE_DATA / FILE_ADD_FILE
        | 0x0000_0004 // FILE_APPEND_DATA / FILE_ADD_SUBDIRECTORY
        | 0x0000_0010 // FILE_WRITE_EA
        | 0x0000_0100 // FILE_WRITE_ATTRIBUTES
        | 0x0001_0000 // DELETE
        | 0x0004_0000 // WRITE_DAC
        | 0x0008_0000 // WRITE_OWNER
        | 0x0200_0000 // MAXIMUM_ALLOWED
        | 0x1000_0000 // GENERIC_ALL
        | 0x4000_0000; // GENERIC_WRITE
    match ace_type {
        ACCESS_DENIED_ACE_TYPE => false,
        ACCESS_ALLOWED_ACE_TYPE => access_mask & WRITE_ACCESS_MASK != 0 && !sid_is_owner,
        _ => true,
    }
}

/// ABI layout of the Windows `SECURITY_DESCRIPTOR` record written by
/// `InitializeSecurityDescriptor` and `SetSecurityDescriptorDacl`.
///
/// Windows defines `BYTE Revision; BYTE Sbz1; WORD Control; PVOID Owner;
/// PVOID Group; PACL Sacl; PACL Dacl;`. On 64-bit Windows the pointer fields
/// are 8-byte aligned, so the 4-byte header is followed by 4 bytes of padding
/// and the record is 40 bytes with `Dacl` at offset 32; on 32-bit Windows it
/// is 20 bytes. The definition is compiled on the host too so its layout can
/// be asserted without a Windows toolchain.
#[cfg(any(windows, test))]
#[repr(C)]
#[allow(dead_code)]
pub(crate) struct SecurityDescriptor {
    revision: u8,
    sbz1: u8,
    control: u16,
    owner: *mut std::ffi::c_void,
    group: *mut std::ffi::c_void,
    sacl: *mut std::ffi::c_void,
    dacl: *mut std::ffi::c_void,
}

/// Resolves `.` and `..` segments in an already-split Windows absolute path
/// tail while keeping the first `base_len` root segments immutable.
#[cfg(any(windows, test))]
fn resolve_windows_path_segments(raw: &[Vec<u16>], base_len: usize) -> Vec<Vec<u16>> {
    const DOT: u16 = b'.' as u16;

    let mut segments: Vec<Vec<u16>> = raw[..base_len].to_vec();
    for segment in &raw[base_len..] {
        if segment.as_slice() == [DOT] {
            continue;
        }
        if segment.as_slice() == [DOT, DOT] {
            if segments.len() > base_len {
                segments.pop();
            }
            continue;
        }
        segments.push(segment.clone());
    }
    segments
}

/// Normalizes an absolute Windows path to its extended-length form for
/// direct Win32 path APIs, which otherwise reject paths longer than
/// `MAX_PATH` when called without the `\\?\` prefix.
///
/// - `.` and `..` segments in absolute drive and UNC paths are resolved before
///   prefixing, because Win32 does not normalize extended-length paths (for
///   example `C:\saves\..\actual` becomes `\\?\C:\actual`).
/// - `C:\...` and `C:/...` become `\\?\C:\...`.
/// - `\\server\share\...` and `//server/share/...` become
///   `\\?\UNC\server\share\...`.
/// - Paths already in the `\\?\` or `\\.\` namespaces are left untouched.
/// - Relative, drive-relative and rooted-but-not-qualified paths are left
///   untouched because prefixing them would produce an invalid extended path
///   and they may depend on the process current directory.
///
/// Operates on UTF-16 code units so it preserves any Windows path, including
/// unpaired surrogates in non-Unicode file names.
#[cfg(any(windows, test))]
pub(crate) fn normalize_windows_extended_wide(path: &[u16]) -> Vec<u16> {
    const SEP: u16 = b'\\' as u16;
    const FWD: u16 = b'/' as u16;
    const COLON: u16 = b':' as u16;
    const QUESTION: u16 = b'?' as u16;
    const DOT: u16 = b'.' as u16;

    let is_sep = |unit: u16| unit == SEP || unit == FWD;

    // Already extended-length (`\\?\`) or device (`\\.\`): leave intact.
    if path.len() >= 4
        && path[0] == SEP
        && path[1] == SEP
        && (path[2] == QUESTION || path[2] == DOT)
        && path[3] == SEP
    {
        return path.to_vec();
    }

    let had_trailing_sep = path.last().is_some_and(|&unit| is_sep(unit));
    let split_segments = |slice: &[u16]| -> Vec<Vec<u16>> {
        slice
            .split(|&unit| is_sep(unit))
            .filter(|segment| !segment.is_empty())
            .map(|segment| {
                segment
                    .iter()
                    .map(|&unit| if unit == FWD { SEP } else { unit })
                    .collect()
            })
            .collect()
    };
    let finish = |prefix: &str, segments: &[Vec<u16>], leading_drive: Option<u16>| {
        let mut out: Vec<u16> = prefix.encode_utf16().collect();
        if let Some(drive) = leading_drive {
            out.push(drive);
            out.push(COLON);
            out.push(SEP);
        }
        for (index, segment) in segments.iter().enumerate() {
            if index > 0 {
                out.push(SEP);
            }
            out.extend_from_slice(segment);
        }
        if had_trailing_sep && out.last() != Some(&SEP) {
            out.push(SEP);
        }
        out
    };

    // UNC path: two leading separators followed by server/share.
    if path.len() > 2 && is_sep(path[0]) && is_sep(path[1]) {
        let raw = split_segments(&path[2..]);
        let base_len = raw.len().min(2);
        let segments = resolve_windows_path_segments(&raw, base_len);
        return finish("\\\\?\\UNC\\", &segments, None);
    }

    // Drive-absolute path: single ASCII letter, ':', then a separator.
    if path.len() >= 3
        && path[0] < 0x80
        && (path[0] as u8).is_ascii_alphabetic()
        && path[1] == COLON
        && is_sep(path[2])
    {
        let raw = split_segments(&path[3..]);
        let segments = resolve_windows_path_segments(&raw, 0);
        return finish("\\\\?\\", &segments, Some(path[0]));
    }

    // Relative, drive-relative, empty or single-rooted paths are not
    // interchangeable with an extended-length path; leave them unchanged.
    path.to_vec()
}

/// Windows-only cleanup-marker security helpers.
///
/// Markers are created with an explicit, non-inherited DACL that grants access
/// only to the creating user's SID, and are trusted on read only when they are
/// owned by the current process user SID and their DACL grants no write-class
/// access to any other principal. The pre-open metadata check queries owner
/// and DACL by path; once the marker is opened, content trust reads owner and
/// DACL from that same open handle (`GetSecurityInfo`), never by path again.
/// The access check is fail-closed: any failure to read the token, owner, DACL
/// or ACEs makes the marker untrusted.
#[cfg(windows)]
mod windows_marker_security {
    #![allow(unsafe_code)]

    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
    use std::path::Path;

    type Dword = u32;
    type Handle = *mut c_void;

    const SE_FILE_OBJECT: Dword = 1;
    const OWNER_SECURITY_INFORMATION: Dword = 0x0000_0001;
    const DACL_SECURITY_INFORMATION: Dword = 0x0000_0004;
    const TOKEN_QUERY: Dword = 0x0008;
    const TOKEN_USER: Dword = 1;
    const ACL_REVISION: Dword = 2;
    const ACL_SIZE_INFORMATION_CLASS: Dword = 2;
    const SECURITY_DESCRIPTOR_REVISION: Dword = 1;
    const SE_DACL_PROTECTED: u16 = 0x1000;
    const GENERIC_WRITE: Dword = 0x4000_0000;
    const READ_CONTROL: Dword = 0x0002_0000;
    const WRITE_DAC: Dword = 0x0004_0000;
    const WRITE_OWNER: Dword = 0x0008_0000;
    const CREATE_NEW: Dword = 1;
    const FILE_ATTRIBUTE_NORMAL: Dword = 0x0000_0080;
    const FILE_ALL_ACCESS: Dword = 0x001F_01FF;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

    #[repr(C)]
    struct AclSizeInformation {
        ace_count: Dword,
        acl_bytes_in_use: Dword,
        acl_bytes_free: Dword,
    }

    #[repr(C)]
    struct SecurityAttributes {
        length: Dword,
        security_descriptor: *mut c_void,
        inherit_handle: i32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn GetNamedSecurityInfoW(
            object_name: *const u16,
            object_type: Dword,
            security_info: Dword,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut *mut c_void,
            descriptor: *mut *mut c_void,
        ) -> Dword;
        fn GetSecurityInfo(
            handle: Handle,
            object_type: Dword,
            security_info: Dword,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut *mut c_void,
            descriptor: *mut *mut c_void,
        ) -> Dword;
        fn GetAclInformation(
            acl: *mut c_void,
            info: *mut c_void,
            info_len: Dword,
            info_class: Dword,
        ) -> i32;
        fn GetAce(acl: *mut c_void, index: Dword, ace: *mut *mut c_void) -> i32;
        fn OpenProcessToken(process: Handle, access: Dword, token: *mut Handle) -> i32;
        fn GetTokenInformation(
            token: Handle,
            info_class: Dword,
            info: *mut c_void,
            info_len: Dword,
            return_len: *mut Dword,
        ) -> i32;
        fn EqualSid(sid1: *mut c_void, sid2: *mut c_void) -> i32;
        fn GetLengthSid(sid: *mut c_void) -> Dword;
        fn InitializeSecurityDescriptor(descriptor: *mut c_void, revision: Dword) -> i32;
        fn SetSecurityDescriptorOwner(
            descriptor: *mut c_void,
            owner: *mut c_void,
            owner_defaulted: i32,
        ) -> i32;
        fn SetSecurityDescriptorDacl(
            descriptor: *mut c_void,
            dacl_present: i32,
            dacl: *mut c_void,
            dacl_defaulted: i32,
        ) -> i32;
        fn SetSecurityDescriptorControl(
            descriptor: *mut c_void,
            control_bits_of_interest: u16,
            control_bits_to_set: u16,
        ) -> i32;
        fn InitializeAcl(acl: *mut c_void, acl_len: Dword, revision: Dword) -> i32;
        fn AddAccessAllowedAce(
            acl: *mut c_void,
            revision: Dword,
            access_mask: Dword,
            sid: *mut c_void,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
        fn CreateFileW(
            file_name: *const u16,
            desired_access: Dword,
            share_mode: Dword,
            security_attributes: *const SecurityAttributes,
            creation_disposition: Dword,
            flags_and_attributes: Dword,
            template_file: Handle,
        ) -> Handle;
        fn CreateDirectoryW(
            path_name: *const u16,
            security_attributes: *const SecurityAttributes,
        ) -> i32;
    }

    /// Copies the current process token's user SID into an aligned buffer.
    fn current_user_sid() -> Option<Vec<u32>> {
        let mut token: Handle = std::ptr::null_mut();
        // SAFETY: GetCurrentProcess is a pseudo-handle; token is local storage.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0
            || token.is_null()
        {
            return None;
        }
        let mut needed: Dword = 0;
        // SAFETY: querying the required buffer size with a null buffer is
        // allowed and only writes the size to needed.
        unsafe {
            GetTokenInformation(token, TOKEN_USER, std::ptr::null_mut(), 0, &mut needed);
        }
        let sid = if needed == 0 {
            None
        } else {
            let mut buffer = vec![0u8; needed as usize];
            // SAFETY: buffer is writable for needed bytes and outlives the call.
            let got = unsafe {
                GetTokenInformation(
                    token,
                    TOKEN_USER,
                    buffer.as_mut_ptr().cast::<c_void>(),
                    needed,
                    &mut needed,
                )
            };
            if got == 0 {
                None
            } else {
                // TOKEN_USER starts with SID_AND_ATTRIBUTES { sid: PSID, .. }.
                // SAFETY: buffer holds a TOKEN_USER written above; read the SID
                // pointer unaligned because the byte buffer has alignment 1.
                let raw_sid =
                    unsafe { std::ptr::read_unaligned(buffer.as_ptr().cast::<*mut c_void>()) };
                if raw_sid.is_null() {
                    None
                } else {
                    // SAFETY: raw_sid points into buffer, which is still alive.
                    let len = unsafe { GetLengthSid(raw_sid) } as usize;
                    if len == 0 {
                        None
                    } else {
                        let mut copy = vec![0u32; len.div_ceil(4)];
                        // SAFETY: copy has ceil(len / 4) * 4 >= len bytes and
                        // raw_sid is valid for len bytes.
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                raw_sid.cast::<u8>(),
                                copy.as_mut_ptr().cast::<u8>(),
                                len,
                            );
                        }
                        Some(copy)
                    }
                }
            }
        };
        // SAFETY: token was opened by OpenProcessToken above.
        unsafe {
            CloseHandle(token);
        }
        sid
    }

    /// Whether the DACL grants no write-class right to a non-owner SID.
    fn dacl_grants_owner_only_write(dacl: *mut c_void, owner_sid: *mut c_void) -> bool {
        let mut info: AclSizeInformation = AclSizeInformation {
            ace_count: 0,
            acl_bytes_in_use: 0,
            acl_bytes_free: 0,
        };
        // SAFETY: dacl is a valid ACL from GetNamedSecurityInfoW and info is a
        // correctly sized local buffer.
        let got_info = unsafe {
            GetAclInformation(
                dacl,
                (&mut info as *mut AclSizeInformation).cast::<c_void>(),
                std::mem::size_of::<AclSizeInformation>() as Dword,
                ACL_SIZE_INFORMATION_CLASS,
            )
        };
        if got_info == 0 {
            return false;
        }
        for index in 0..info.ace_count {
            let mut ace: *mut c_void = std::ptr::null_mut();
            // SAFETY: index is below the ACL's ACE count and ace is local storage.
            if unsafe { GetAce(dacl, index, &mut ace) } == 0 || ace.is_null() {
                return false;
            }
            // SAFETY: GetAce returns a pointer to a valid ACE_HEADER followed
            // by the ACE body within the ACL for at least ace_size bytes.
            let bytes = ace.cast::<u8>();
            let (ace_type, ace_size) =
                unsafe { (*bytes, u16::from_ne_bytes([*bytes.add(2), *bytes.add(3)])) };
            if ace_size < 4 {
                return false;
            }
            let (access_mask, sid_is_owner) = if matches!(ace_type, 0 | 1) {
                if ace_size < 8 {
                    return false;
                }
                // SAFETY: an allowed/denied ACE has an access mask at offset 4
                // and its SID at offset 8.
                let mask = unsafe { std::ptr::read_unaligned(bytes.add(4).cast::<u32>()) };
                let sid = unsafe { bytes.add(8).cast::<c_void>() };
                // SAFETY: sid and owner_sid are both valid SIDs.
                (mask, unsafe { EqualSid(sid, owner_sid) } != 0)
            } else {
                (0, false)
            };
            if super::acl_ace_grants_untrusted_write(ace_type, access_mask, sid_is_owner) {
                return false;
            }
        }
        true
    }

    /// Shared owner/DACL policy: the descriptor's owner must equal the
    /// current process user SID and its DACL must grant no write-class access
    /// to another principal. A null owner or DACL is rejected.
    fn owner_dacl_trusted(
        owner: *mut c_void,
        dacl: *mut c_void,
        user_sid_ptr: *mut c_void,
    ) -> bool {
        if owner.is_null() || dacl.is_null() {
            return false;
        }
        // A null DACL grants everyone access, so it is rejected above.
        // SAFETY: owner and dacl are valid for the lifetime of the descriptor
        // they came from.
        let same_owner = unsafe { EqualSid(owner, user_sid_ptr) } != 0;
        same_owner && dacl_grants_owner_only_write(dacl, user_sid_ptr)
    }

    /// Whether the Windows file at `path` is owned by the current process
    /// user SID and its DACL grants no write-class access to another
    /// principal. Used for metadata-only checks before any open; fail-closed
    /// on any query or parse failure.
    pub(super) fn marker_security_trusted(path: &Path) -> bool {
        let Some(user_sid) = current_user_sid() else {
            return false;
        };
        let user_sid_ptr = user_sid.as_ptr().cast_mut().cast::<c_void>();
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return false;
        }
        let mut wide = super::normalize_windows_extended_wide(&wide);
        wide.push(0);
        let mut owner: *mut c_void = std::ptr::null_mut();
        let mut dacl: *mut c_void = std::ptr::null_mut();
        let mut descriptor: *mut c_void = std::ptr::null_mut();
        // SAFETY: wide is NUL terminated and outlives the call; output pointers
        // refer to valid local storage.
        let status = unsafe {
            GetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        let trusted = status == 0 && owner_dacl_trusted(owner, dacl, user_sid_ptr);
        if !descriptor.is_null() {
            // SAFETY: descriptor was allocated by GetNamedSecurityInfoW.
            unsafe {
                LocalFree(descriptor);
            }
        }
        trusted
    }

    /// Whether the open file `file` is owned by the current process user SID
    /// and its DACL grants no write-class access to another principal, read
    /// from that handle (`GetSecurityInfo`) rather than by path. Fail-closed
    /// on any query or parse failure.
    pub(super) fn marker_security_trusted_handle(file: &std::fs::File) -> bool {
        let Some(user_sid) = current_user_sid() else {
            return false;
        };
        let user_sid_ptr = user_sid.as_ptr().cast_mut().cast::<c_void>();
        let mut owner: *mut c_void = std::ptr::null_mut();
        let mut dacl: *mut c_void = std::ptr::null_mut();
        let mut descriptor: *mut c_void = std::ptr::null_mut();
        // SAFETY: the file handle is live for the call and the output pointers
        // refer to valid local storage.
        let status = unsafe {
            GetSecurityInfo(
                file.as_raw_handle().cast(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        let trusted = status == 0 && owner_dacl_trusted(owner, dacl, user_sid_ptr);
        if !descriptor.is_null() {
            // SAFETY: descriptor was allocated by GetSecurityInfo.
            unsafe {
                LocalFree(descriptor);
            }
        }
        trusted
    }

    /// Builds a protected security descriptor owned by the current user SID
    /// with a DACL granting full access only to that SID and runs `action`
    /// with the NUL-terminated wide path and `SECURITY_ATTRIBUTES` that
    /// reference it.
    ///
    /// Parent inheritable ACEs are blocked by `SE_DACL_PROTECTED`, and the
    /// owner is set explicitly so a token whose default owner differs from its
    /// user SID still passes the trust check.
    fn with_restricted_attributes<T>(
        path: &Path,
        action: impl FnOnce(&[u16], &SecurityAttributes) -> io::Result<T>,
    ) -> io::Result<T> {
        let Some(user_sid) = current_user_sid() else {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "cannot read current user SID for restricted creation",
            ));
        };
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "restricted path contains NUL",
            ));
        }
        let mut wide = super::normalize_windows_extended_wide(&wide);
        wide.push(0);
        let mut acl_buffer = [0u64; 32];
        let acl = acl_buffer.as_mut_ptr().cast::<c_void>();
        // Use the ABI-correct, pointer-aligned Windows SECURITY_DESCRIPTOR
        // storage rather than a fixed u64 array: on 64-bit Windows the record
        // is 40 bytes with the Dacl pointer at offset 32.
        let mut descriptor_storage = std::mem::MaybeUninit::<super::SecurityDescriptor>::zeroed();
        let descriptor = descriptor_storage.as_mut_ptr().cast::<c_void>();
        // SAFETY: buffers are properly aligned and sized for an ACL with one
        // ACE for a user SID (max 68 bytes) and a SECURITY_DESCRIPTOR.
        unsafe {
            if InitializeAcl(acl, (acl_buffer.len() * 8) as Dword, ACL_REVISION) == 0 {
                return Err(io::Error::last_os_error());
            }
            if AddAccessAllowedAce(
                acl,
                ACL_REVISION,
                FILE_ALL_ACCESS,
                user_sid.as_ptr().cast_mut().cast::<c_void>(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if InitializeSecurityDescriptor(descriptor, SECURITY_DESCRIPTOR_REVISION) == 0 {
                return Err(io::Error::last_os_error());
            }
            if SetSecurityDescriptorOwner(
                descriptor,
                user_sid.as_ptr().cast_mut().cast::<c_void>(),
                0,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if SetSecurityDescriptorDacl(descriptor, 1, acl, 0) == 0 {
                return Err(io::Error::last_os_error());
            }
            if SetSecurityDescriptorControl(descriptor, SE_DACL_PROTECTED, SE_DACL_PROTECTED) == 0 {
                return Err(io::Error::last_os_error());
            }
            let attributes = SecurityAttributes {
                length: std::mem::size_of::<SecurityAttributes>() as Dword,
                security_descriptor: descriptor,
                inherit_handle: 0,
            };
            action(&wide, &attributes)
        }
    }

    /// Creates `path` exclusively owned by the current process user SID with
    /// a protected DACL granting access only to that SID.
    pub(super) fn create_restricted_new(path: &Path) -> io::Result<std::fs::File> {
        create_restricted_new_with_share(path, 0)
    }

    /// Like `create_restricted_new`, but the open handle allows rename while
    /// it stays open (`FILE_SHARE_DELETE`); other opens requesting read or
    /// write access are still denied by the share mode.
    pub(super) fn create_restricted_new_share_delete(path: &Path) -> io::Result<std::fs::File> {
        const FILE_SHARE_DELETE: Dword = 0x0000_0004;
        create_restricted_new_with_share(path, FILE_SHARE_DELETE)
    }

    fn create_restricted_new_with_share(
        path: &Path,
        share_mode: Dword,
    ) -> io::Result<std::fs::File> {
        with_restricted_attributes(path, |wide, attributes| {
            // WRITE_OWNER is requested alongside WRITE_DAC so a caller that
            // applies a captured owner SID and DACL through this handle (for
            // example a sidecar replacement preserving the source owner) can
            // restore the owner as well as the DACL.
            // SAFETY: wide is NUL-terminated and attributes references a valid
            // security descriptor for the duration of this call.
            let handle = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    GENERIC_WRITE | READ_CONTROL | WRITE_DAC | WRITE_OWNER,
                    share_mode,
                    attributes,
                    CREATE_NEW,
                    FILE_ATTRIBUTE_NORMAL,
                    std::ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: handle is a newly created handle owned by us and
            // File::from_raw_handle takes ownership of it.
            Ok(unsafe { std::fs::File::from_raw_handle(handle as RawHandle) })
        })
    }

    /// Creates `path` exclusively as a directory owned by the current process
    /// user SID with a protected DACL granting access only to that SID.
    pub(super) fn create_restricted_dir(path: &Path) -> io::Result<()> {
        with_restricted_attributes(path, |wide, attributes| {
            // SAFETY: wide is NUL-terminated and attributes references a valid
            // security descriptor for the duration of this call.
            if unsafe { CreateDirectoryW(wide.as_ptr(), attributes) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        })
    }
}

/// Whether marker metadata names a trusted regular file owned by this user
/// with exclusive write authority.
///
/// On macOS the file's extended ACL must also grant no write-class allow
/// entry; any ACL read error is untrusted. On Windows ownership is verified
/// against the current process token's user SID by path and the file DACL
/// must grant no write-class access to any other principal; this is the
/// metadata-only check used before opening a marker. Once a marker is opened,
/// `marker_file_trusted` re-decides trust from that open handle. On platforms
/// where ownership cannot be verified at all, an entry is treated as
/// untrusted so another principal cannot hide sidecars with an unverifiable
/// marker.
fn marker_metadata_trusted(path: &Path, metadata: &fs::Metadata) -> bool {
    #[cfg(not(windows))]
    let _ = path;
    if !metadata.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mode = metadata.mode() & 0o777;
        let mode_trusted =
            metadata.uid() == current_euid() && mode & 0o077 == 0 && mode & 0o600 == 0o600;
        #[cfg(target_os = "macos")]
        {
            mode_trusted && !macos_acl::path_extended_acl_has_write_allow(path).unwrap_or(true)
        }
        #[cfg(not(target_os = "macos"))]
        {
            mode_trusted
        }
    }
    #[cfg(windows)]
    {
        windows_marker_security::marker_security_trusted(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        false
    }
}

/// Whether the entry at `path` is a trusted cleanup marker.
///
/// On Unix this requires a regular file (checked without following symlinks),
/// owned by the current effective uid with owner read/write bits and no group
/// or other permission bits; on macOS its extended ACL must also grant no
/// write-class allow entry (any ACL read error is untrusted). On Windows it
/// requires a regular file owned by
/// the current process token's user SID whose DACL grants no write-class
/// access to any other principal, queried by path before the open. On other
/// platforms ownership cannot be verified, so entries are untrusted. Once a
/// marker is opened, content trust is re-decided from the open handle with
/// `marker_file_trusted`.
fn marker_entry_trusted(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(marker_metadata_trusted(path, &metadata)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// Whether the cleanup marker opened as `file` with `metadata` (`fstat` on
/// that open handle) is trusted.
///
/// On Unix and macOS this is `marker_metadata_trusted` on the open handle's
/// metadata and path (the macOS extended ACL is still read by path, unchanged).
/// On Windows owner and DACL trust is read from the same open `file` handle
/// (`GetSecurityInfo`), so a path swap between the pre-open metadata check and
/// the open cannot substitute another file's policy.
fn marker_file_trusted(path: &Path, file: &fs::File, metadata: &fs::Metadata) -> bool {
    #[cfg(not(windows))]
    {
        let _ = file;
        marker_metadata_trusted(path, metadata)
    }
    #[cfg(windows)]
    {
        let _ = path;
        metadata.file_type().is_file()
            && windows_marker_security::marker_security_trusted_handle(file)
    }
}

/// Whether an untrusted marker entry cannot be unlinked from its parent
/// directory without changing its ownership or permissions.
///
/// A directory entry is never removed by the marker unlink path. On Unix a
/// non-sticky parent directory must allow write and execute access for the
/// current process, and a sticky parent directory also requires the process
/// to own the entry or the directory. The check is conservative: anything
/// that cannot be shown unremovable returns `false` so callers keep the
/// existing refusal behavior.
fn marker_entry_unremovable(path: &Path, metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_dir() {
        return true;
    }
    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let Ok(parent_metadata) = fs::symlink_metadata(parent) else {
            return false;
        };
        if !parent_metadata.file_type().is_dir() {
            return false;
        }
        use std::os::unix::fs::MetadataExt;
        let euid = current_euid();
        if euid == 0 {
            return false;
        }
        let sticky = parent_metadata.mode() & 0o1000 != 0;
        if sticky && metadata.uid() != euid && parent_metadata.uid() != euid {
            return true;
        }
        !unix_directory_writable_executable(parent)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

#[cfg(unix)]
fn unix_directory_writable_executable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn access(path: *const std::ffi::c_char, mode: std::ffi::c_int) -> std::ffi::c_int;
    }
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // W_OK | X_OK
    #[allow(unsafe_code)]
    let rc = unsafe { access(path.as_ptr(), 0o3) };
    rc == 0
}

/// Whether cleanup-marker ownership and mode can be verified.
///
/// On Unix the marker must be an owner-only regular file owned by the current
/// effective uid and on Windows it must be owned by the current user SID with
/// no non-owner write ACE, so a read failure for a metadata-trusted marker is
/// a genuine error there. On
/// other platforms ownership cannot be verified; an unreadable entry may
/// belong to another principal and must be treated as untrusted/not-owned
/// rather than blocking save, rename or shutdown.
const fn cleanup_marker_ownership_verifiable() -> bool {
    cfg!(any(unix, windows))
}

/// Whether this platform can make directory-entry changes durable with a
/// directory sync. `sync_parent_dir` is a no-op elsewhere (notably Windows),
/// so reconciliation must not remove sidecars or retire cleanup records there.
const fn directory_sync_supported() -> bool {
    cfg!(unix)
}

/// Test-visible wrapper for platform directory-sync capability.
#[cfg(test)]
pub(crate) const fn directory_sync_supported_for_test() -> bool {
    directory_sync_supported()
}

/// Reconciliation metadata check that ignores an unreadable entry on
/// platforms where ownership cannot be verified from metadata.
fn marker_entry_trusted_for_reconcile_platform(
    path: &Path,
    ownership_verifiable: bool,
) -> io::Result<bool> {
    match marker_entry_trusted(path) {
        Ok(trusted) => Ok(trusted),
        Err(_) if !ownership_verifiable => Ok(false),
        Err(err) => Err(err),
    }
}

/// Syncs the directory containing `path` where the platform supports it.
fn sync_parent_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        fs::File::open(parent)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Internal marker for a directory-sync failure caused by a permission error,
/// such as opening a write+execute-only parent directory for syncing.
///
/// Reconciliation treats this like an unavailable directory sync so ordinary
/// saves, renames and cleanup can proceed while retaining pending cleanup
/// records and tombstones; other sync failures remain blocking errors.
#[derive(Debug)]
struct DirectorySyncPermissionFailure(io::Error);

impl std::fmt::Display for DirectorySyncPermissionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for DirectorySyncPermissionFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

fn wrap_directory_sync_error(err: io::Error) -> io::Error {
    if err.kind() == io::ErrorKind::PermissionDenied {
        io::Error::new(err.kind(), DirectorySyncPermissionFailure(err))
    } else {
        err
    }
}

fn is_deferred_directory_sync_error(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(|inner| inner.is::<DirectorySyncPermissionFailure>())
}

/// Internal marker for a directory-entry cleanup failure caused by a
/// permission limitation, such as unlinking a sidecar, marker, tombstone or
/// pending record or creating a retirement entry in a directory that denies
/// writes or is mounted read-only.
///
/// Reconciliation treats this like a permission-limited directory sync
/// failure and returns `Ok(false)` so ordinary saves and renames can proceed
/// while the retained cleanup record and any unremoved entries stay for a
/// later retry. Other cleanup failures remain blocking errors.
#[derive(Debug)]
struct CleanupEntryPermissionFailure(io::Error);

impl std::fmt::Display for CleanupEntryPermissionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for CleanupEntryPermissionFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

fn wrap_cleanup_entry_error(err: io::Error) -> io::Error {
    if matches!(
        err.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    ) {
        io::Error::new(err.kind(), CleanupEntryPermissionFailure(err))
    } else {
        err
    }
}

fn is_deferred_cleanup_entry_error(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(|inner| inner.is::<CleanupEntryPermissionFailure>())
}

const FNV1A_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash
}

/// Bounded FNV-1a hash matching the backup naming used by the player.
fn fnv1a_hash(bytes: &[u8]) -> u64 {
    fnv1a_update(FNV1A_OFFSET, bytes)
}

/// Length of the checkpoint magic stored at the start of a cleanup marker.
const CLEANUP_MARKER_MAGIC_LEN: usize = 8;
/// Flags, raw state basename identity, and three (length, FNV-1a fingerprint)
/// records: the published state generation and two sidecars.
const CLEANUP_MARKER_META_LEN: usize = 1 + 7 * 8;
/// Total length of a complete cleanup marker.
const CLEANUP_MARKER_LEN: usize = CLEANUP_MARKER_MAGIC_LEN + CLEANUP_MARKER_META_LEN;
/// Fixed bounded replacement written to a retirement tombstone when an
/// oversized malformed marker must be retired without hard links.
///
/// It is deliberately not a parseable marker or pending record (invalid flags)
/// and never copies attacker-sized bytes, so it cannot authorize sidecar
/// deletion or hide sidecars.
const MALFORMED_OVERSIZED_MARKER_PAYLOAD: [u8; CLEANUP_MARKER_LEN] = [0xFF; CLEANUP_MARKER_LEN];
/// Maximum length of a cleanup marker basename: `.unko-slot-<16 hex>.cleanup`.
const CLEANUP_MARKER_BASENAME_MAX_LEN: usize = ".unko-slot-".len() + 16 + ".cleanup".len();
/// Maximum length of a valid encoded pending-retirement record: one complete
/// cleanup marker payload followed by the longest valid tombstone basename.
const RETIREMENT_PENDING_RECORD_MAX_LEN: usize =
    CLEANUP_MARKER_LEN + CLEANUP_MARKER_BASENAME_MAX_LEN + ".retiring.r".len() + 16;

/// Bounded number of fixed retirement tombstone names tried beside a cleanup
/// marker.
///
/// An untrusted entry at the primary `.retiring` name is left untouched and
/// retirement moves on to `.retiring.1` through `.retiring.63`.
const RETIREMENT_TOMBSTONE_ATTEMPTS: u32 = 64;

/// Number of unpredictable random-suffix retirement tombstone names tried
/// when every fixed name is occupied by an untrusted entry.
///
/// A shared-directory participant can pre-fill the finite fixed namespace;
/// random 64-bit suffixes keep retirement sourceable without weakening the
/// no-overwrite rule. Tombstones with these names are rediscovered by listing
/// the marker's directory during reconciliation and deletion.
const RETIREMENT_TOMBSTONE_FALLBACK_ATTEMPTS: u32 = 64;

/// Bounded number of deterministic pending-retirement record names tried when
/// earlier names are occupied by untrusted entries.
const RETIREMENT_PENDING_RECORD_ATTEMPTS: u32 = 64;

/// Content identity recorded for one legacy sidecar at marker creation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SidecarFingerprint {
    len: u64,
    hash: u64,
}

/// Parsed trusted cleanup marker plus the marker file's own modification time.
struct TrustedCleanupMarker {
    marker: CleanupMarker,
    modified: Option<SystemTime>,
}

/// Decoded cleanup marker recording which legacy sidecars it authorizes and
/// the published state length and fingerprint recorded at marker creation.
#[derive(Debug)]
struct CleanupMarker {
    magic: [u8; CLEANUP_MARKER_MAGIC_LEN],
    state_identity: u64,
    folded_identity: bool,
    published_state: SidecarFingerprint,
    thumb: Option<SidecarFingerprint>,
    meta: Option<SidecarFingerprint>,
}

/// Result of inspecting a cleanup marker or tombstone entry.
enum CleanupEntryState {
    /// Missing or not a trusted owner-only regular file.
    Untrusted,
    /// Trusted regular file whose contents are not a complete marker.
    Malformed,
    /// Trusted regular file with a parsed marker.
    Parsed(CleanupMarker),
}

/// Linux/Android `O_DIRECTORY` and `O_NOFOLLOW` for target architectures
/// whose asm-generic flag layout applies (`O_DIRECTORY` = 0o40000 and
/// `O_NOFOLLOW` = 0o100000); the x86-style layout uses 0o200000 and
/// 0o400000 instead.
#[cfg(all(
    unix,
    any(target_os = "linux", target_os = "android"),
    any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "m68k",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    )
))]
const LINUX_O_DIRECTORY: i32 = 0o40_000;
#[cfg(all(
    unix,
    any(target_os = "linux", target_os = "android"),
    any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "m68k",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    )
))]
const LINUX_O_NOFOLLOW: i32 = 0o100_000;
/// Linux/Android `O_DIRECTORY` and `O_NOFOLLOW` for the remaining
/// architectures (x86, x86_64, riscv, s390x, mips, loongarch, sparc, csky and
/// hexagon), which use the 0o200000 and 0o400000 values.
#[cfg(all(
    unix,
    any(target_os = "linux", target_os = "android"),
    not(any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "m68k",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    ))
))]
const LINUX_O_DIRECTORY: i32 = 0o200_000;
#[cfg(all(
    unix,
    any(target_os = "linux", target_os = "android"),
    not(any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "m68k",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    ))
))]
const LINUX_O_NOFOLLOW: i32 = 0o400_000;

/// Flags opening a sidecar or marker read-only without blocking on a
/// non-regular entry and without following a final symlink.
#[cfg(all(unix, any(target_os = "linux", target_os = "android")))]
const OPEN_READ_SAFE_FLAGS: i32 = 0o4000 | LINUX_O_NOFOLLOW;
#[cfg(all(
    unix,
    any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )
))]
const OPEN_READ_SAFE_FLAGS: i32 = 0x0004 | 0x0100;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))
))]
const OPEN_READ_SAFE_FLAGS: i32 = 0;

#[cfg(all(unix, any(target_os = "linux", target_os = "android")))]
const LOOP_ERRNO: i32 = 40;
#[cfg(all(
    unix,
    any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )
))]
const LOOP_ERRNO: i32 = 62;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))
))]
const LOOP_ERRNO: i32 = i32::MIN;

/// Opens a regular file read-only without blocking on a FIFO or device and,
/// on Unix, without following a final symlink.
///
/// Returns `Ok(None)` for a missing path or a non-regular entry (including a
/// symlink rejected with `ELOOP`) so callers treat it as absent rather than
/// hanging or reading an unexpected file.
fn open_regular_file(path: &Path) -> io::Result<Option<fs::File>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(OPEN_READ_SAFE_FLAGS);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        #[cfg(unix)]
        Err(err) if err.raw_os_error() == Some(LOOP_ERRNO) => return Ok(None),
        Err(err) => return Err(err),
    };
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    Ok(Some(file))
}

/// Opens a regular state file for header reads without blocking on a FIFO or
/// device and, on Unix, without following a final symlink.
///
/// Returns `Ok(None)` only when the path does not exist. A non-regular entry
/// (a directory, FIFO, device or symlink) is reported as `InvalidInput` so
/// callers cannot mistake it for confirmed absence.
fn open_state_regular_file(path: &Path) -> io::Result<Option<fs::File>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(OPEN_READ_SAFE_FLAGS);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        #[cfg(unix)]
        Err(err) if err.raw_os_error() == Some(LOOP_ERRNO) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("state path is not a regular file: {}", path.display()),
            ));
        }
        Err(err) => return Err(err),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("state path is not a regular file: {}", path.display()),
        ));
    }
    Ok(Some(file))
}

/// Reads a regular file's contents without blocking on non-regular entries.
///
/// Missing or non-regular paths return `Ok(None)`.
pub(crate) fn read_regular_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let Some(mut file) = open_regular_file(path)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// Reads at most `max_len` bytes from a regular file and rejects a longer
/// record as `Ok(None)` without buffering the rest.
///
/// Missing or non-regular paths also return `Ok(None)`.
fn read_regular_file_bounded(path: &Path, max_len: usize) -> io::Result<Option<Vec<u8>>> {
    let Some(file) = open_regular_file(path)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(max_len.saturating_add(1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_len {
        return Ok(None);
    }
    Ok(Some(bytes))
}

/// Reads a cleanup marker for the copy-fallback retirement path.
///
/// Missing or non-regular paths return `Ok(None)` so retirement can report a
/// disappeared marker, while an oversized marker returns the fixed bounded
/// malformed replacement rather than being mistaken for absent or copied in
/// full.
fn read_cleanup_marker_for_retirement(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let Some(file) = open_regular_file(path)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take((CLEANUP_MARKER_LEN + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > CLEANUP_MARKER_LEN {
        return Ok(Some(MALFORMED_OVERSIZED_MARKER_PAYLOAD.to_vec()));
    }
    Ok(Some(bytes))
}

/// Captured access policy and link information for an existing sidecar before
/// a replacement or in-place fallback.
#[derive(Debug)]
struct ExistingSidecarPolicy {
    exists: bool,
    regular: bool,
    link_count: Option<u64>,
    #[cfg(unix)]
    unix_policy: Option<(u32, u32, fs::Permissions)>,
    #[cfg(unix)]
    dev_ino: Option<(u64, u64)>,
    #[cfg(not(unix))]
    permissions: Option<fs::Permissions>,
    #[cfg(windows)]
    file_identity: Option<WindowsFileIdentity>,
    /// Open handle to the captured source (existing sidecar or new-file
    /// probe). It stays alive until the replacement's ACL/DACL and Windows
    /// owner have been applied so every policy attribute comes from the same
    /// opened inode.
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    source: Option<fs::File>,
    /// Captured Windows owner SID and DACL snapshot from the opened source
    /// handle.
    #[cfg(windows)]
    dacl: Option<crate::player::WindowsDaclSnapshot>,
}

impl ExistingSidecarPolicy {
    fn capture(path: &Path) -> io::Result<Self> {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_file() => {
                // Open the source once with the write verification and derive
                // every captured attribute (existence, regular type, owner,
                // group, mode, link count and the ACL/DACL source handle) from
                // that same opened file so a path replacement cannot mix one
                // file's ownership/mode with another file's access policy.
                let source = open_existing_sidecar(path)?;
                let metadata = source.metadata()?;
                if !metadata.file_type().is_file() {
                    return Ok(Self::absent_policy(true));
                }
                let link_count = sidecar_link_count_from_open_file(&source, &metadata);
                #[cfg(unix)]
                let unix_policy = {
                    use std::os::unix::fs::MetadataExt;
                    Some((metadata.uid(), metadata.gid(), metadata.permissions()))
                };
                #[cfg(unix)]
                let dev_ino = {
                    use std::os::unix::fs::MetadataExt;
                    Some((metadata.dev(), metadata.ino()))
                };
                #[cfg(not(unix))]
                let permissions = Some(metadata.permissions());
                #[cfg(windows)]
                let file_identity = Some(windows_file_info(&source)?.0);
                #[cfg(windows)]
                let dacl = Some(crate::player::capture_windows_dacl_handle(&source)?);
                #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                let source = Some(source);
                Ok(Self {
                    exists: true,
                    regular: true,
                    link_count,
                    #[cfg(unix)]
                    unix_policy,
                    #[cfg(unix)]
                    dev_ino,
                    #[cfg(not(unix))]
                    permissions,
                    #[cfg(windows)]
                    file_identity,
                    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                    source,
                    #[cfg(windows)]
                    dacl,
                })
            }
            Ok(_) => Ok(Self::absent_policy(true)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::absent_policy(false)),
            Err(err) => Err(err),
        }
    }

    fn absent_policy(exists: bool) -> Self {
        Self {
            exists,
            regular: false,
            link_count: None,
            #[cfg(unix)]
            unix_policy: None,
            #[cfg(unix)]
            dev_ino: None,
            #[cfg(not(unix))]
            permissions: None,
            #[cfg(windows)]
            file_identity: None,
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            source: None,
            #[cfg(windows)]
            dacl: None,
        }
    }

    fn capture_new_file_probe(source: fs::File) -> io::Result<Self> {
        let metadata = source.metadata()?;
        #[cfg(unix)]
        let unix_policy = {
            use std::os::unix::fs::MetadataExt;
            Some((metadata.uid(), metadata.gid(), metadata.permissions()))
        };
        #[cfg(unix)]
        let dev_ino = None;
        #[cfg(not(unix))]
        let permissions = Some(metadata.permissions());
        #[cfg(windows)]
        let file_identity = None;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let source = Some(source);
        Ok(Self {
            exists: false,
            regular: false,
            link_count: None,
            #[cfg(unix)]
            unix_policy,
            #[cfg(unix)]
            dev_ino,
            #[cfg(not(unix))]
            permissions,
            #[cfg(windows)]
            file_identity,
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            source,
            #[cfg(windows)]
            dacl: None,
        })
    }

    fn can_write_in_place(&self) -> bool {
        self.regular && self.link_count == Some(1)
    }
}

struct TempPathGuard {
    path: Option<PathBuf>,
}

impl TempPathGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn remove(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

impl Drop for TempPathGuard {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Unpredictable fallback nonce for sidecar probe and staging names.
///
/// Used only after all fixed candidate names are occupied by untrusted
/// entries, so a participant cannot reserve a finite namespace and prevent a
/// trusted sidecar from being written.
fn sidecar_fallback_nonce(attempt: u32) -> u64 {
    use std::hash::{BuildHasher, Hasher};

    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(attempt);
    hasher.write_u32(std::process::id());
    if let Ok(elapsed) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        hasher.write_u128(elapsed.as_nanos());
    }
    hasher.finish()
}

fn create_sidecar_policy_probe(parent: &Path, hash: u64) -> io::Result<(TempPathGuard, fs::File)> {
    let create = |path: PathBuf| -> io::Result<Option<(TempPathGuard, fs::File)>> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        windows_sidecar_write_access(&mut options);
        match options.open(&path) {
            Ok(file) => Ok(Some((TempPathGuard::new(path), file))),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(None),
            Err(err) => Err(err),
        }
    };
    for attempt in 0..64u32 {
        let path = parent.join(format!(".unko-sidecar-{hash:016x}.probe{attempt}"));
        if let Some(created) = create(path)? {
            return Ok(created);
        }
    }
    for attempt in 0..64u32 {
        let nonce = sidecar_fallback_nonce(attempt);
        let path = parent.join(format!(".unko-sidecar-{hash:016x}.probe-r{nonce:016x}"));
        if let Some(created) = create(path)? {
            return Ok(created);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "could not create sidecar policy probe in {}",
            parent.display()
        ),
    ))
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowsFileIdentity {
    volume_serial: u32,
    file_index: u64,
}

/// Returns a Windows file's stable identity and hard-link count from its open
/// handle (via `GetFileInformationByHandle`).
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn windows_file_info(file: &fs::File) -> io::Result<(WindowsFileIdentity, u32)> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    type Dword = u32;

    #[repr(C)]
    struct FileTime {
        low: Dword,
        high: Dword,
    }

    #[repr(C)]
    struct ByHandleFileInformation {
        file_attributes: Dword,
        creation_time: FileTime,
        last_access_time: FileTime,
        last_write_time: FileTime,
        volume_serial_number: Dword,
        file_size_high: Dword,
        file_size_low: Dword,
        number_of_links: Dword,
        file_index_high: Dword,
        file_index_low: Dword,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(
            file: *mut c_void,
            information: *mut ByHandleFileInformation,
        ) -> i32;
    }

    // SAFETY: the struct is plain C integers and zeroed is a valid value.
    let mut info: ByHandleFileInformation = unsafe { std::mem::zeroed() };
    // SAFETY: file handle is live for the call and info is valid local storage.
    let rc = unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) };
    if rc == 0 {
        return Err(io::Error::last_os_error());
    }
    let file_index = (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low);
    Ok((
        WindowsFileIdentity {
            volume_serial: info.volume_serial_number,
            file_index,
        },
        info.number_of_links,
    ))
}

#[cfg(unix)]
fn sidecar_link_count_from_open_file(_file: &fs::File, metadata: &fs::Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(metadata.nlink())
}

#[cfg(windows)]
fn sidecar_link_count_from_open_file(file: &fs::File, _metadata: &fs::Metadata) -> Option<u64> {
    windows_file_info(file)
        .ok()
        .map(|(_, links)| u64::from(links))
}

#[cfg(not(any(unix, windows)))]
fn sidecar_link_count_from_open_file(_file: &fs::File, _metadata: &fs::Metadata) -> Option<u64> {
    None
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Debug)]
struct SidecarAclPolicyFailure(io::Error);

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl std::fmt::Display for SidecarAclPolicyFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl std::error::Error for SidecarAclPolicyFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn wrap_sidecar_acl_error(err: io::Error) -> io::Error {
    io::Error::new(err.kind(), SidecarAclPolicyFailure(err))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn is_sidecar_acl_policy_failure(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(|inner| inner.is::<SidecarAclPolicyFailure>())
}

#[cfg(unix)]
#[derive(Debug)]
struct SidecarOwnershipPolicyFailure(io::Error);

#[cfg(unix)]
impl std::fmt::Display for SidecarOwnershipPolicyFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(unix)]
impl std::error::Error for SidecarOwnershipPolicyFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[cfg(unix)]
fn wrap_sidecar_ownership_error(err: io::Error) -> io::Error {
    if err.kind() == io::ErrorKind::PermissionDenied {
        io::Error::new(err.kind(), SidecarOwnershipPolicyFailure(err))
    } else {
        err
    }
}

#[cfg(unix)]
fn is_sidecar_ownership_policy_failure(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(|inner| inner.is::<SidecarOwnershipPolicyFailure>())
}

/// Marker error for a Windows staged-sidecar policy failure: applying the
/// captured owner SID or DACL snapshot to the staged temp was refused (for
/// example a foreign sidecar owner the caller cannot restore). The existing
/// sidecar keeps its owner and DACL, so a regular single-link sidecar can be
/// rewritten in place instead of failing the replacement.
#[cfg(windows)]
#[derive(Debug)]
struct WindowsSidecarPolicyFailure(io::Error);

#[cfg(windows)]
impl std::fmt::Display for WindowsSidecarPolicyFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(windows)]
impl std::error::Error for WindowsSidecarPolicyFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[cfg(windows)]
fn wrap_windows_sidecar_policy_error(err: io::Error) -> io::Error {
    io::Error::new(err.kind(), WindowsSidecarPolicyFailure(err))
}

#[cfg(windows)]
fn is_windows_sidecar_policy_failure(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(|inner| inner.is::<WindowsSidecarPolicyFailure>())
}

#[cfg(unix)]
fn apply_unix_sidecar_ownership(file: &fs::File, uid: u32, gid: u32) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let current = file.metadata()?;
    if current.uid() != uid || current.gid() != gid {
        fchown_sidecar(file, uid, gid).map_err(wrap_sidecar_ownership_error)?;
    }
    Ok(())
}

#[cfg(unix)]
fn fchown_sidecar(file: &fs::File, uid: u32, gid: u32) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn fchown(fd: i32, owner: u32, group: u32) -> i32;
    }
    #[allow(unsafe_code)]
    let rc = unsafe { fchown(file.as_raw_fd(), uid, gid) };
    if rc == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Exclusively creates a new owner-only file.
///
/// On Unix the new file is created `0o600`; on macOS it is created via
/// `openx_np` with mode `0o600` and an empty non-inheriting ACL
/// (`ACL_FLAG_NO_INHERIT`) so parent inheritable ACL entries are never
/// applied at open time. On Windows it is created with a protected DACL
/// granting access only to the current user SID.
pub(crate) fn create_restricted_new(path: &Path) -> io::Result<fs::File> {
    #[cfg(windows)]
    {
        windows_marker_security::create_restricted_new(path)
    }
    #[cfg(target_os = "macos")]
    {
        macos_acl::create_restricted_new(path)
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(path)
    }
}

/// Restores owner read+write on a just-created restricted file through the
/// open handle.
///
/// The creation mode passed to `open`/`openx_np` is masked by the process
/// umask, so a umask such as `0477` or `0577` leaves the new file `0o200`
/// (write only). Applying `0o600` through the open handle restores owner
/// read+write without touching any other path, and sets no group/other bits
/// (on macOS the non-inheriting ACL created at open time is unchanged).
/// Windows creates the file from a protected DACL, so it needs nothing here.
pub(crate) fn restore_restricted_owner_access(file: &fs::File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Ok(())
    }
}

/// Exclusively creates a new owner-only directory.
///
/// On Unix the directory is created mode `0o700` (subject only to a
/// narrowing umask; any parent default ACL is masked to deny group/other
/// access). On macOS it is created via `mkdirx_np` with mode `0o700` and an
/// empty non-inheriting ACL (`ACL_FLAG_NO_INHERIT`). On Windows it is created
/// with a protected DACL granting access only to the current user SID.
pub(crate) fn create_restricted_dir(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows_marker_security::create_restricted_dir(path)
    }
    #[cfg(target_os = "macos")]
    {
        macos_acl::create_restricted_dir(path)
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = fs::DirBuilder::new();
            builder.mode(0o700);
            builder.create(path)
        }
        #[cfg(not(unix))]
        {
            fs::create_dir(path)
        }
    }
}

/// Platforms whose stage-directory open flags are defined below. On these
/// Unix targets the sidecar temp is created relative to a verified
/// stage-directory descriptor; other Unix targets keep path-based temp
/// creation.
#[cfg(all(
    unix,
    any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    )
))]
pub(crate) mod anchored_stage {
    use std::ffi::{c_char, c_int, CString};
    use std::fs;
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::os::unix::io::{AsRawFd, FromRawFd};
    use std::path::Path;

    #[cfg(any(target_os = "linux", target_os = "android"))]
    use super::{LINUX_O_DIRECTORY as O_DIRECTORY, LINUX_O_NOFOLLOW as O_NOFOLLOW};

    #[cfg(any(target_os = "linux", target_os = "android"))]
    const O_WRONLY: c_int = 0o1;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const O_CREAT: c_int = 0o100;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const O_EXCL: c_int = 0o200;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const O_CLOEXEC: c_int = 0o200_0000;
    /// Lookup-only open flag for re-checking a staged entry's identity without
    /// requiring read or write permission on the file.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const O_IDENTITY: c_int = 0o10000000;
    /// Lookup-only directory open flag (`O_PATH`) so a staging directory can
    /// be opened without read permission (for example mode `0o300` created
    /// under a restrictive umask) while still anchoring `*at` calls.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const O_SEARCH_DIR: c_int = 0o10000000;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const AT_FDCWD: c_int = -100;

    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const O_WRONLY: c_int = 0x0001;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const O_CREAT: c_int = 0x0200;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const O_EXCL: c_int = 0x0800;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const O_NOFOLLOW: c_int = 0x0100;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const O_DIRECTORY: c_int = 0x100000;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const O_CLOEXEC: c_int = 0x0100_0000;
    /// Event-only open flag for re-checking a staged entry's identity without
    /// requiring read or write permission on the file.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const O_IDENTITY: c_int = 0x8000;
    /// Search-only directory open flag (`O_SEARCH` = `O_EXEC | O_DIRECTORY`)
    /// so a staging directory can be opened without read permission while
    /// still anchoring `*at` calls.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const O_SEARCH_DIR: c_int = 0x4010_0000;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const AT_FDCWD: c_int = -2;
    /// Do not follow a symlink at the final path component.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const AT_SYMLINK_NOFOLLOW: c_int = 0x0020;

    /// Darwin's 64-bit `struct stat`, matching libc's Apple layout on every
    /// Apple target. Only the device, inode, mode and uid fields are read, and
    /// the size is asserted below so a layout drift cannot pass silently.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    #[repr(C)]
    struct DarwinStat {
        st_dev: i32,
        st_mode: u16,
        st_nlink: u16,
        st_ino: u64,
        st_uid: u32,
        st_gid: u32,
        st_rdev: i32,
        st_atime: i64,
        st_atime_nsec: i64,
        st_mtime: i64,
        st_mtime_nsec: i64,
        st_ctime: i64,
        st_ctime_nsec: i64,
        st_birthtime: i64,
        st_birthtime_nsec: i64,
        st_size: i64,
        st_blocks: i64,
        st_blksize: i32,
        st_flags: u32,
        st_gen: u32,
        st_lspare: i32,
        st_qspare: [i64; 2],
    }

    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    const _: [(); 144] = [(); std::mem::size_of::<DarwinStat>()];

    extern "C" {
        fn openat(dirfd: c_int, pathname: *const c_char, oflags: c_int, ...) -> c_int;
        fn renameat(
            olddirfd: c_int,
            oldpath: *const c_char,
            newdirfd: c_int,
            newpath: *const c_char,
        ) -> c_int;
        fn unlinkat(dirfd: c_int, pathname: *const c_char, flags: c_int) -> c_int;
    }

    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    extern "C" {
        // On macOS x86/x86_64 the 64-bit-inode export is suffixed; on arm64 and
        // iOS the plain symbol already uses the 64-bit stat layout.
        #[cfg_attr(
            all(target_os = "macos", any(target_arch = "x86", target_arch = "x86_64")),
            link_name = "fstatat$INODE64"
        )]
        fn fstatat(
            dirfd: c_int,
            pathname: *const c_char,
            buf: *mut DarwinStat,
            flags: c_int,
        ) -> c_int;
        fn fchmodat(dirfd: c_int, pathname: *const c_char, mode: u16, flags: c_int) -> c_int;
    }

    /// What the parent-anchored pre-open check found for an Apple staging
    /// directory.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    struct AppleStageIdentity {
        dev: i32,
        ino: u64,
    }

    /// Apple targets only: restores the owner write/search bits of a private
    /// staging directory through its parent directory descriptor, without
    /// following a symlink at the final component, before the search-only
    /// open.
    ///
    /// XNU authorizes `O_SEARCH` (mapped to `FEXEC`) with
    /// `KAUTH_VNODE_SEARCH`, so a staging directory narrowed by a restrictive
    /// umask to mode `0o200` or `0o000` cannot be opened before owner search
    /// exists. This helper stats the entry relative to the opened parent
    /// (`AT_SYMLINK_NOFOLLOW`) and requires a directory owned by the current
    /// effective uid with no group/other bits and at least owner write+search
    /// after the restore; it records `(dev, ino)`, adds only the missing owner
    /// write/search bits while preserving an inherited setgid bit
    /// (`(mode & 0o2700) | 0o300`, never group/other rwx bits and never owner
    /// read) with `fchmodat(AT_SYMLINK_NOFOLLOW)` when they are missing, and
    /// returns the identity so the caller can confirm the opened descriptor is
    /// the same inode. The post-restore comparison includes the setgid bit, so
    /// an Apple target that strips it fails cleanly as unusable. Any failure is
    /// returned and the caller maps it to the unusable-stage-dir error.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    fn prepare_apple_stage_dir(stage_dir: &Path) -> io::Result<AppleStageIdentity> {
        let (Some(parent), Some(name)) = (stage_dir.parent(), stage_dir.file_name()) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "staging directory path has no parent or file name",
            ));
        };
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        let name = CString::new(name.as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "staging directory name contains interior NUL",
            )
        })?;
        // O_SEARCH opens the parent without requiring read permission on it
        // (a save directory may be write+search only); the descriptor is used
        // solely to anchor `fstatat`/`fchmodat` on the entry.
        let parent_file = open_search_only_dir(parent)?;
        let parent_fd = parent_file.as_raw_fd();
        let metadata = stat_at(parent_fd, &name)?;
        let file_type = metadata.st_mode & 0o170000;
        if file_type != 0o040000
            || metadata.st_uid != super::current_euid()
            || metadata.st_mode & 0o077 != 0
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "staging directory ownership or mode is not owner-only",
            ));
        }
        let verified_mode = u32::from(metadata.st_mode) & 0o2700;
        let target_mode = verified_mode | 0o300;
        if verified_mode != target_mode {
            // `fchmodat` with `AT_SYMLINK_NOFOLLOW` acts on the entry in the
            // parent and fails rather than following a symlink that replaced
            // the staging directory name.
            // SAFETY: parent_fd is a live directory descriptor, name is
            // NUL-terminated, and target_mode fits mode_t's u16.
            #[allow(unsafe_code)]
            let rc = unsafe {
                fchmodat(
                    parent_fd,
                    name.as_ptr(),
                    target_mode as u16,
                    AT_SYMLINK_NOFOLLOW,
                )
            };
            if rc != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        // Re-read through the same parent descriptor and confirm the entry is
        // still the same owned owner-only directory now carrying exactly the
        // owner write/search mode.
        let restored = stat_at(parent_fd, &name)?;
        if restored.st_mode & 0o170000 != 0o040000
            || restored.st_uid != super::current_euid()
            || u32::from(restored.st_mode) & 0o7777 != target_mode
            || restored.st_dev != metadata.st_dev
            || restored.st_ino != metadata.st_ino
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "staging directory changed while restoring owner write/search",
            ));
        }
        Ok(AppleStageIdentity {
            dev: metadata.st_dev,
            ino: metadata.st_ino,
        })
    }

    /// `fstatat(parent_fd, name, AT_SYMLINK_NOFOLLOW)` into a Darwin `stat`.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    fn stat_at(parent_fd: c_int, name: &CString) -> io::Result<DarwinStat> {
        let mut raw = std::mem::MaybeUninit::<DarwinStat>::zeroed();
        // SAFETY: parent_fd is a live directory descriptor, name is
        // NUL-terminated, and raw is a valid DarwinStat buffer.
        #[allow(unsafe_code)]
        let rc = unsafe {
            fstatat(
                parent_fd,
                name.as_ptr(),
                raw.as_mut_ptr(),
                AT_SYMLINK_NOFOLLOW,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fstatat returned 0, so raw was initialized.
        #[allow(unsafe_code)]
        Ok(unsafe { raw.assume_init() })
    }

    /// Error marker for a staging directory that did not open as the private
    /// owner-only directory just created, so the caller cleans up and retries.
    #[derive(Debug)]
    pub(crate) struct UnsafeStageDir(io::Error);

    impl std::fmt::Display for UnsafeStageDir {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(
                f,
                "sidecar staging directory is not a private owner-only directory: {}",
                self.0
            )
        }
    }

    impl std::error::Error for UnsafeStageDir {}

    pub(crate) fn unusable_error(err: io::Error) -> io::Error {
        io::Error::new(err.kind(), UnsafeStageDir(err))
    }

    pub(crate) fn is_unusable_error(err: &io::Error) -> bool {
        err.get_ref()
            .is_some_and(|inner| inner.is::<UnsafeStageDir>())
    }

    /// Opens `stage_dir` without following a final symlink using a
    /// lookup/search-only descriptor (`O_PATH` on Linux/Android, `O_SEARCH`
    /// on Apple targets), so directory read permission is not required (a
    /// `0o700` staging directory narrowed to `0o300` by a restrictive umask
    /// still opens), and verifies through the descriptor that it is a
    /// directory owned by the current effective uid with no group or other
    /// permission bits.
    ///
    /// A restrictive process umask can also narrow the just-created `0o700`
    /// staging directory below owner write+search (for example umask `0577`
    /// leaves `0o200`, which cannot create a temp entry with `openat`). Once
    /// the descriptor is verified to be this uid's owner-only directory, any
    /// missing owner write/search bits are added through the pinned descriptor
    /// itself (never a mutable path, so a replaced staging-directory path
    /// cannot redirect the chmod) while owner read stays as the umask left it
    /// and any inherited setgid bit is preserved, and the descriptor is
    /// re-verified to be owner-only with owner write+search. If the owner bits
    /// cannot be restored the unusable-stage-dir error is returned so the
    /// caller removes the entry and retries/cleans up.
    ///
    /// On Apple targets the lookup-only `O_SEARCH` open itself needs owner
    /// search (XNU authorizes it as `KAUTH_VNODE_SEARCH`), so a directory
    /// narrowed to `0o200` or `0o000` would fail to open before the
    /// descriptor-based repair could run. When that open fails there, the
    /// missing owner write/search bits are restored through the parent
    /// directory (`fstatat`/`fchmodat` with `AT_SYMLINK_NOFOLLOW`, requiring
    /// an owned owner-only directory, adding only the missing owner
    /// write/search bits and preserving any inherited setgid), and the
    /// `O_SEARCH` open is retried and then confirmed to be the same owned
    /// owner-only directory with the restored mode. Linux/Android `O_PATH`
    /// does not authorize the open, so their path is unchanged.
    ///
    /// On both Linux and Apple targets the kernel clears `S_ISGID` on chmod
    /// when the caller is not a member of the staging directory's group and
    /// lacks `CAP_FSETID`, so a setgid staging directory whose group the
    /// caller cannot claim loses the inherited setgid bit (and fails the
    /// post-restore check on Apple) rather than keeping it.
    pub(crate) fn open_verified_stage_dir(stage_dir: &Path) -> io::Result<fs::File> {
        let dir = match open_search_only_dir(stage_dir) {
            Ok(dir) => dir,
            Err(err) => {
                #[cfg(any(
                    target_os = "macos",
                    target_os = "ios",
                    target_os = "tvos",
                    target_os = "watchos",
                    target_os = "visionos"
                ))]
                {
                    // The search-only open itself failed; `err` is replaced by
                    // the parent-anchored restore error if that fails too.
                    let _ = err;
                    let expected = prepare_apple_stage_dir(stage_dir).map_err(unusable_error)?;
                    let dir = open_search_only_dir(stage_dir).map_err(unusable_error)?;
                    let metadata = dir.metadata().map_err(unusable_error)?;
                    if metadata.dev() != expected.dev as u64 || metadata.ino() != expected.ino {
                        return Err(unusable_error(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "staging directory changed before it was opened",
                        )));
                    }
                    dir
                }
                #[cfg(not(any(
                    target_os = "macos",
                    target_os = "ios",
                    target_os = "tvos",
                    target_os = "watchos",
                    target_os = "visionos"
                )))]
                {
                    return Err(unusable_error(err));
                }
            }
        };
        let metadata = dir.metadata().map_err(unusable_error)?;
        if !metadata.file_type().is_dir()
            || metadata.uid() != super::current_euid()
            || metadata.mode() & 0o077 != 0
        {
            return Err(unusable_error(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "staging directory ownership or mode is not owner-only",
            )));
        }
        if metadata.mode() & 0o300 != 0o300 {
            // `ensure_owner_write_search_through_descriptor` covers
            // Linux/Android (O_PATH) and Apple (`/dev/fd`). On Apple this is
            // reached only if a concurrent chmod removed owner write/search
            // again after the pre-open restore.
            ensure_owner_write_search_through_descriptor(&dir).map_err(unusable_error)?;
            let verified = dir.metadata().map_err(unusable_error)?;
            if !verified.file_type().is_dir()
                || verified.uid() != super::current_euid()
                || verified.mode() & 0o077 != 0
                || verified.mode() & 0o300 != 0o300
            {
                return Err(unusable_error(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "staging directory ownership or mode is not owner-only",
                )));
            }
        }
        Ok(dir)
    }

    /// Opens `stage_dir` read-only with the lookup/search-only flags.
    fn open_search_only_dir(stage_dir: &Path) -> io::Result<fs::File> {
        let mut options = fs::OpenOptions::new();
        // OpenOptions requires an access mode, but O_PATH/O_SEARCH makes the
        // descriptor lookup-only, so the O_RDONLY access bits do not require
        // read permission on the directory.
        options.read(true);
        options.custom_flags(O_SEARCH_DIR | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
        options.open(stage_dir)
    }

    /// Adds the missing owner write and search bits to the directory pinned
    /// by `dir` without touching owner read, group or other bits.
    ///
    /// `openat`, `renameat` and `unlinkat` through the pinned descriptor need
    /// owner write+search; owner read is not required. The new mode takes the
    /// verified descriptor's owner bits plus any inherited setgid bit with
    /// write+search set: `(mode & 0o2700) | 0o300`. The kernel may still clear
    /// `S_ISGID` on chmod when the caller is not a member of the directory's
    /// group and lacks `CAP_FSETID`. On Linux/Android the pinned `O_PATH`
    /// descriptor cannot be chmod'ed directly (`fchmod` fails with `EBADF`),
    /// so the request goes through the kernel's stable `/proc/self/fd/<fd>`
    /// link, which resolves to the pinned inode even when the original path
    /// was renamed, replaced by a symlink or unlinked; verified on Linux. On
    /// Apple targets the descriptor is opened with `O_SEARCH`, which the BSD
    /// kernel rejects for `fchmod` unless the caller has file-descriptor read
    /// access, so the same `/dev/fd/<fd>` path is used; Apple targets are
    /// compile-checked only on this host.
    ///
    /// Any failure is returned; callers convert it into the unusable-stage-dir
    /// error so the existing retry/cleanup logic runs.
    fn ensure_owner_write_search_through_descriptor(dir: &fs::File) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        // Keep any inherited setgid bit (a staging directory created inside a
        // setgid save directory inherits it); only owner write/search are
        // added.
        let verified_mode = dir.metadata()?.mode() & 0o2700;
        let target_mode = verified_mode | 0o300;
        let fd = dir.as_raw_fd();
        let proc_fd_link = if cfg!(any(target_os = "linux", target_os = "android")) {
            format!("/proc/self/fd/{fd}")
        } else {
            format!("/dev/fd/{fd}")
        };
        fs::set_permissions(&proc_fd_link, fs::Permissions::from_mode(target_mode))?;
        Ok(())
    }

    fn entry_name(temp: &Path) -> io::Result<CString> {
        let Some(name) = temp.file_name() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "staged temp path has no file name",
            ));
        };
        CString::new(name.as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "staged temp name contains interior NUL",
            )
        })
    }

    /// Exclusively creates `temp`'s file name inside the verified directory
    /// descriptor with mode `0o600`, without following a symlink at the temp
    /// name.
    pub(crate) fn create_temp_in_dir(dir: &fs::File, temp: &Path) -> io::Result<fs::File> {
        let name = entry_name(temp)?;
        // SAFETY: dir is a live directory descriptor, name is NUL-terminated,
        // and the variadic mode argument is a promoted 32-bit value used only
        // when the temp is created.
        #[allow(unsafe_code)]
        let fd = unsafe {
            openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC,
                0o600u32,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd is a newly created descriptor owned by us.
        #[allow(unsafe_code)]
        Ok(unsafe { fs::File::from_raw_fd(fd) })
    }

    /// Confirms the entry `temp` inside the verified staging directory still
    /// names the staged regular file with `staged_identity` (device/inode),
    /// without following a symlink at the temp name. The lookup open needs no
    /// read or write permission on the file, so it also works after the
    /// staged policy restores a write-only or unreadable source mode.
    pub(crate) fn entry_matches_identity(
        dir: &fs::File,
        temp: &Path,
        staged_identity: (u64, u64),
    ) -> io::Result<bool> {
        let name = entry_name(temp)?;
        // SAFETY: dir is a live directory descriptor and name is
        // NUL-terminated.
        #[allow(unsafe_code)]
        let fd = unsafe {
            openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                O_IDENTITY | O_NOFOLLOW | O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd is a newly opened descriptor owned by us.
        #[allow(unsafe_code)]
        let entry = unsafe { fs::File::from_raw_fd(fd) };
        let metadata = entry.metadata()?;
        Ok(metadata.file_type().is_file() && (metadata.dev(), metadata.ino()) == staged_identity)
    }

    /// Publishes the staged entry `temp` to `dest` with a rename relative
    /// to the pinned staging-directory descriptor, so replacing the staging
    /// directory path cannot redirect the published source.
    pub(crate) fn rename_temp_in_dir(dir: &fs::File, temp: &Path, dest: &Path) -> io::Result<()> {
        let name = entry_name(temp)?;
        let dest = CString::new(dest.as_os_str().as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "staged destination path contains interior NUL",
            )
        })?;
        // SAFETY: dir is a live directory descriptor, name and dest are
        // NUL-terminated, and AT_FDCWD resolves dest relative to the current
        // directory like the path-based rename it replaces.
        #[allow(unsafe_code)]
        let rc = unsafe { renameat(dir.as_raw_fd(), name.as_ptr(), AT_FDCWD, dest.as_ptr()) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Best-effort unlink of the staged entry `temp` relative to the pinned
    /// staging-directory descriptor, never following a symlink at the temp
    /// name or a replaced staging-directory path.
    pub(crate) fn unlink_temp_in_dir(dir: &fs::File, temp: &Path) {
        let Ok(name) = entry_name(temp) else {
            return;
        };
        // SAFETY: dir is a live directory descriptor and name is
        // NUL-terminated.
        #[allow(unsafe_code)]
        let _ = unsafe { unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) };
    }
}

#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    target_os = "tvos",
    target_os = "watchos",
    target_os = "visionos"
))]
pub(crate) fn is_unusable_stage_dir_error(err: &io::Error) -> bool {
    anchored_stage::is_unusable_error(err)
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    target_os = "tvos",
    target_os = "watchos",
    target_os = "visionos"
)))]
pub(crate) fn is_unusable_stage_dir_error(_err: &io::Error) -> bool {
    false
}

struct StagedSidecarTemp {
    file: fs::File,
    /// On anchored Unix targets this is the verified staging-directory
    /// descriptor the temp was created in; it stays pinned through
    /// publication so the staged entry cannot be redirected by replacing the
    /// staging directory path.
    stage_dir: Option<fs::File>,
}

/// Creates the staged sidecar temp inside the just-created private stage
/// directory.
///
/// On Linux/Android and macOS/iOS the temp is created relative to the opened
/// and verified stage-directory descriptor (mode `0o600`), so replacing the
/// staging directory path between directory creation and temp creation cannot
/// redirect the temp into another directory. On macOS the stage directory was
/// created with an empty non-inheriting ACL, so the temp inherits no parent
/// ACL entries. On Windows the stage directory keeps its protected DACL and
/// the temp is created with a protected DACL granting access only to the
/// current user SID.
fn create_staged_sidecar_temp(stage_dir: &Path, temp: &Path) -> io::Result<StagedSidecarTemp> {
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    {
        let dir = anchored_stage::open_verified_stage_dir(stage_dir)?;
        match anchored_stage::create_temp_in_dir(&dir, temp) {
            Ok(file) => Ok(StagedSidecarTemp {
                file,
                stage_dir: Some(dir),
            }),
            Err(err) => {
                anchored_stage::unlink_temp_in_dir(&dir, temp);
                Err(err)
            }
        }
    }
    #[cfg(windows)]
    {
        let _ = stage_dir;
        Ok(StagedSidecarTemp {
            file: windows_marker_security::create_restricted_new_share_delete(temp)?,
            stage_dir: None,
        })
    }
    #[cfg(all(
        unix,
        not(any(
            target_os = "linux",
            target_os = "android",
            target_os = "macos",
            target_os = "ios",
            target_os = "tvos",
            target_os = "watchos",
            target_os = "visionos"
        ))
    ))]
    {
        let _ = stage_dir;
        Ok(StagedSidecarTemp {
            file: create_restricted_new(temp)?,
            stage_dir: None,
        })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = stage_dir;
        Ok(StagedSidecarTemp {
            file: create_restricted_new(temp)?,
            stage_dir: None,
        })
    }
}

/// Publishes the staged sidecar temp to `path`.
///
/// On anchored Unix targets the staged entry is confirmed to still be the
/// staged file and renamed relative to the pinned verified staging-directory
/// descriptor, so replacing the staging directory path cannot redirect the
/// published source. Other platforms keep the path-based rename.
fn publish_staged_sidecar(
    stage_dir: Option<&fs::File>,
    staged_identity: StagedSidecarIdentity,
    temp: &Path,
    path: &Path,
) -> io::Result<()> {
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    if let Some(dir) = stage_dir {
        if !anchored_stage::entry_matches_identity(dir, temp, staged_identity)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "staged sidecar temp was replaced before publication",
            ));
        }
        return anchored_stage::rename_temp_in_dir(dir, temp, path);
    }
    let _ = (stage_dir, staged_identity);
    fs::rename(temp, path)
}

/// Opens an existing sidecar once for the write-permission check and policy
/// capture. On Unix the open uses the same no-follow, non-blocking flags as
/// the former verification open; on Windows it requests `READ_CONTROL` in
/// addition to write access so the same handle can supply the source owner
/// SID and DACL.
fn open_existing_sidecar(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(OPEN_READ_SAFE_FLAGS);
    }
    #[cfg(windows)]
    windows_sidecar_write_access(&mut options);
    options.open(path)
}

#[cfg(windows)]
fn windows_sidecar_write_access(options: &mut fs::OpenOptions) {
    use std::os::windows::fs::OpenOptionsExt;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const READ_CONTROL: u32 = 0x0002_0000;
    options.access_mode(GENERIC_WRITE | READ_CONTROL);
}

/// Access for opening the published sidecar path while the staged handle is
/// still pinned open (its share mode allows delete only, so data read/write
/// opens are denied): attribute and security read access is enough to compare
/// file identity, attributes and DACL before applying the late policy through
/// the bound staged handle.
#[cfg(windows)]
fn windows_sidecar_published_identity_access(options: &mut fs::OpenOptions) {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_READ_ATTRIBUTES: u32 = 0x0000_0080;
    const READ_CONTROL: u32 = 0x0002_0000;
    options.access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL);
}

fn sidecar_atomic_fallback_allowed(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    )
}

/// Captured identity of the existing sidecar an in-place fallback may modify.
///
/// The fallback reopens the path after the policy was captured, so it must
/// confirm the opened handle is still the captured file before truncating it.
struct InPlaceSidecarIdentity {
    #[cfg(unix)]
    dev_ino: Option<(u64, u64)>,
    #[cfg(windows)]
    file_identity: Option<WindowsFileIdentity>,
}

impl InPlaceSidecarIdentity {
    fn from_policy(policy: &ExistingSidecarPolicy) -> Self {
        Self {
            #[cfg(unix)]
            dev_ino: policy.dev_ino,
            #[cfg(windows)]
            file_identity: policy.file_identity,
        }
    }

    fn verify(&self, path: &Path, file: &fs::File, metadata: &fs::Metadata) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let _ = file;
            let Some((dev, ino)) = self.dev_ino else {
                return Err(sidecar_policy_changed(
                    path,
                    "captured identity missing for in-place update",
                ));
            };
            if (metadata.dev(), metadata.ino()) != (dev, ino) {
                return Err(sidecar_policy_changed(
                    path,
                    "inode changed before in-place update",
                ));
            }
        }
        #[cfg(windows)]
        {
            let _ = metadata;
            let Some(captured) = self.file_identity else {
                return Err(sidecar_policy_changed(
                    path,
                    "captured identity missing for in-place update",
                ));
            };
            let Ok((live, _)) = windows_file_info(file) else {
                return Err(sidecar_policy_changed(
                    path,
                    "identity unreadable for in-place update",
                ));
            };
            if live != captured {
                return Err(sidecar_policy_changed(
                    path,
                    "identity changed before in-place update",
                ));
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (file, metadata);
            return Err(sidecar_policy_changed(
                path,
                "identity cannot be verified for in-place update",
            ));
        }
        #[allow(unreachable_code)]
        Ok(())
    }
}

/// Falls back to an in-place rewrite only for a regular, single-link existing
/// sidecar when the directory refuses temp-create or rename. Multi-link files
/// may be preserved hard-link backups and must never be modified in place.
/// The opened handle must also still be the sidecar identity captured before
/// the fallback, so a replacement at the same path is never truncated.
fn write_slot_sidecar_in_place(
    path: &Path,
    bytes: &[u8],
    identity: &InPlaceSidecarIdentity,
) -> io::Result<()> {
    write_slot_sidecar_in_place_with_writer(path, bytes, identity, |file, bytes| {
        file.write_all(bytes)
    })
}

/// Maximum sidecar size snapshotted before an in-place rewrite. Normal
/// sidecars are a 64x60 RGBA thumbnail (15,360 bytes) or a small metadata
/// file; larger existing files are still rewritten in place but are not
/// snapshotted, so a failed write cannot restore them.
const IN_PLACE_SIDECAR_SNAPSHOT_MAX_BYTES: usize = 64 * 1024;

/// Maximum legacy sidecar size accepted when capturing the fingerprint
/// recorded in a pending-cleanup marker and when matching one during
/// reconciliation. Normal sidecars are a 64x60 RGBA thumbnail (15,360 bytes)
/// or a small metadata file; the 64 KiB bound matches the in-place snapshot
/// limit and stops an oversized or sparse sidecar from forcing an unbounded
/// read while the shutdown takeover holds every slot writer lock.
pub(crate) const SIDECAR_FINGERPRINT_MAX_BYTES: u64 = 64 * 1024;

fn write_slot_sidecar_in_place_with_writer<W>(
    path: &Path,
    bytes: &[u8],
    identity: &InPlaceSidecarIdentity,
    writer: W,
) -> io::Result<()>
where
    W: FnOnce(&mut fs::File, &[u8]) -> io::Result<()>,
{
    let mut read_write = fs::OpenOptions::new();
    read_write.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        read_write.custom_flags(OPEN_READ_SAFE_FLAGS);
    }
    let (mut file, can_snapshot) = match read_write.open(path) {
        Ok(file) => (file, true),
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            let mut write_only = fs::OpenOptions::new();
            write_only.write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                write_only.custom_flags(OPEN_READ_SAFE_FLAGS);
            }
            (write_only.open(path)?, false)
        }
        Err(err) => return Err(err),
    };
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file()
        || sidecar_link_count_from_open_file(&file, &metadata) != Some(1)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "sidecar is not a single-link regular file; refusing in-place update: {}",
                path.display()
            ),
        ));
    }
    identity.verify(path, &file, &metadata)?;
    let previous_contents =
        if can_snapshot && metadata.len() <= IN_PLACE_SIDECAR_SNAPSHOT_MAX_BYTES as u64 {
            let mut old = Vec::new();
            (&mut file)
                .take(IN_PLACE_SIDECAR_SNAPSHOT_MAX_BYTES as u64 + 1)
                .read_to_end(&mut old)?;
            if old.len() > IN_PLACE_SIDECAR_SNAPSHOT_MAX_BYTES {
                None
            } else {
                Some(old)
            }
        } else {
            None
        };
    file.seek(SeekFrom::Start(0))?;
    file.set_len(0)?;
    let write_err = match writer(&mut file, bytes) {
        Ok(()) => return Ok(()),
        Err(err) => err,
    };
    let base = format!("in-place sidecar write failed: {write_err}");
    if let Some(old) = previous_contents {
        let restore = (|| -> io::Result<()> {
            file.seek(SeekFrom::Start(0))?;
            file.set_len(0)?;
            file.write_all(&old)?;
            file.set_len(old.len() as u64)
        })();
        match restore {
            Ok(()) => Err(io::Error::new(
                write_err.kind(),
                format!(
                    "{base}; previous contents restored best-effort, but sidecar may be corrupted or incomplete if the failure persists: {}",
                    path.display()
                ),
            )),
            Err(restore_err) => Err(io::Error::new(
                write_err.kind(),
                format!(
                    "{base}; restoring previous contents failed ({restore_err}); sidecar may be corrupted or incomplete: {}",
                    path.display()
                ),
            )),
        }
    } else {
        Err(io::Error::new(
            write_err.kind(),
            format!(
                "{base}; previous contents could not be saved for restoration; sidecar may be corrupted or incomplete: {}",
                path.display()
            ),
        ))
    }
}

/// Writes a slot sidecar through a fresh restrictive temp file and rename so
/// replacing a live sidecar never writes through an existing hard link (for
/// example a preserved hard-link legacy backup).
///
/// The temp is created owner-only before any contents are written, then the
/// existing sidecar's access policy (Unix owner/group/mode or Windows DACL) is
/// applied before rename. For a new sidecar, an empty probe created with
/// ordinary default creation captures the directory/process creation policy
/// (umask/default ACL or inherited DACL) that is then applied before rename.
/// The temp and probe files are removed on any failure. When the
/// directory refuses temp creation or rename and the existing sidecar is a
/// regular single-link file, an in-place rewrite preserves an existing
/// writable sidecar in a read-only directory without touching backups.
pub(crate) fn write_slot_sidecar(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_slot_sidecar_with_hooks(path, bytes, &|_| {}, None)
}

type SidecarPolicyHook<'a> = &'a dyn Fn(&fs::File) -> io::Result<()>;

#[cfg(all(test, unix))]
fn write_slot_sidecar_with_observer(
    path: &Path,
    bytes: &[u8],
    observe_temp: &dyn Fn(&Path),
) -> io::Result<()> {
    write_slot_sidecar_with_hooks(path, bytes, observe_temp, None)
}

type SidecarAclReadHook<'a> = &'a dyn Fn(&fs::File) -> io::Result<Option<Vec<u8>>>;
type SidecarAclWriteHook<'a> = &'a dyn Fn(&fs::File, &[u8]) -> io::Result<()>;

fn sidecar_policy_changed(path: &Path, reason: &str) -> io::Error {
    io::Error::other(format!(
        "sidecar {} changed before replacement: {reason}",
        path.display()
    ))
}

/// Re-reads the live sidecar at `path` and verifies it still matches the
/// policy captured before staging the replacement. A missing, non-regular,
/// replaced or policy-changed live sidecar refuses the replacement instead of
/// overwriting a newer policy or contents.
fn revalidate_sidecar_policy(
    path: &Path,
    policy: &ExistingSidecarPolicy,
    captured_acl: Option<&[u8]>,
) -> io::Result<()> {
    let _ = captured_acl;
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => return Err(sidecar_policy_changed(path, "no longer a regular file")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if policy.exists {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "sidecar {} changed before replacement: disappeared",
                        path.display()
                    ),
                ));
            }
            return Ok(());
        }
        Err(err) => return Err(err),
    }
    if !policy.exists || !policy.regular {
        return Err(sidecar_policy_changed(path, "was created concurrently"));
    }
    let live_file = match open_existing_sidecar(path) {
        Ok(file) => file,
        Err(err) => {
            return Err(io::Error::new(
                err.kind(),
                format!(
                    "sidecar {} changed before replacement: {err}",
                    path.display()
                ),
            ));
        }
    };
    let live_metadata = live_file.metadata()?;
    if !live_metadata.file_type().is_file() {
        return Err(sidecar_policy_changed(path, "no longer a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Some((dev, ino)) = policy.dev_ino else {
            return Err(sidecar_policy_changed(path, "captured identity missing"));
        };
        if live_metadata.dev() != dev || live_metadata.ino() != ino {
            return Err(sidecar_policy_changed(path, "inode changed"));
        }
        let Some((uid, gid, permissions)) = policy.unix_policy.as_ref() else {
            return Err(sidecar_policy_changed(path, "captured policy missing"));
        };
        if live_metadata.uid() != *uid
            || live_metadata.gid() != *gid
            || &live_metadata.permissions() != permissions
        {
            return Err(sidecar_policy_changed(path, "ownership or mode changed"));
        }
    }
    #[cfg(not(unix))]
    {
        let Some(permissions) = policy.permissions.as_ref() else {
            return Err(sidecar_policy_changed(path, "captured policy missing"));
        };
        if &live_metadata.permissions() != permissions {
            return Err(sidecar_policy_changed(path, "permissions changed"));
        }
        #[cfg(windows)]
        {
            let Some(captured_identity) = policy.file_identity else {
                return Err(sidecar_policy_changed(path, "captured identity missing"));
            };
            let Ok((live_identity, _)) = windows_file_info(&live_file) else {
                return Err(sidecar_policy_changed(path, "identity unreadable"));
            };
            if live_identity != captured_identity {
                return Err(sidecar_policy_changed(path, "identity changed"));
            }
            let Some(captured_dacl) = policy.dacl.as_ref() else {
                return Err(sidecar_policy_changed(
                    path,
                    "captured owner and DACL missing",
                ));
            };
            match crate::player::capture_windows_dacl_handle(&live_file) {
                Ok(current) if &current == captured_dacl => {}
                _ => {
                    return Err(sidecar_policy_changed(path, "owner or DACL changed"));
                }
            }
        }
    }
    let live_links = sidecar_link_count_from_open_file(&live_file, &live_metadata);
    if live_links != policy.link_count {
        return Err(sidecar_policy_changed(path, "link count changed"));
    }
    #[cfg(target_os = "linux")]
    {
        let current = linux_acl::read_access_acl_fd(&live_file).map_err(|err| {
            sidecar_policy_changed(path, &format!("access ACL unreadable: {err}"))
        })?;
        if current.as_deref() != captured_acl {
            return Err(sidecar_policy_changed(path, "access ACL changed"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        let current = macos_acl::extended_acl_bytes_fd(&live_file).map_err(|err| {
            sidecar_policy_changed(path, &format!("extended ACL unreadable: {err}"))
        })?;
        if current.as_deref() != captured_acl {
            return Err(sidecar_policy_changed(path, "extended ACL changed"));
        }
    }
    Ok(())
}

/// Sidecar policy re-read from the captured old-inode handle after publish
/// when the old inode's live policy changed between revalidation and rename.
struct LateSidecarPolicy {
    #[cfg(unix)]
    unix_policy: (u32, u32, fs::Permissions),
    #[cfg(not(unix))]
    permissions: fs::Permissions,
    #[cfg(target_os = "linux")]
    access_acl: Option<Vec<u8>>,
    #[cfg(target_os = "macos")]
    extended_acl: Option<Vec<u8>>,
    #[cfg(windows)]
    dacl: Option<crate::player::WindowsDaclSnapshot>,
}

/// File identity of the staged sidecar temp captured from its open handle
/// before publish, used to bind late-policy adoption to the published staged
/// instance rather than any file that later occupies the published path.
#[cfg(unix)]
type StagedSidecarIdentity = (u64, u64);
#[cfg(windows)]
type StagedSidecarIdentity = WindowsFileIdentity;
#[cfg(not(any(unix, windows)))]
type StagedSidecarIdentity = ();

#[cfg(unix)]
fn staged_sidecar_identity(file: &fs::File) -> io::Result<StagedSidecarIdentity> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn staged_sidecar_identity(file: &fs::File) -> io::Result<StagedSidecarIdentity> {
    Ok(windows_file_info(file)?.0)
}

#[cfg(not(any(unix, windows)))]
fn staged_sidecar_identity(_file: &fs::File) -> io::Result<StagedSidecarIdentity> {
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn capture_late_sidecar_policy(
    policy: &ExistingSidecarPolicy,
    captured_acl: Option<&[u8]>,
) -> io::Result<Option<LateSidecarPolicy>> {
    let _ = captured_acl;
    let Some(source) = policy.source.as_ref() else {
        return Ok(None);
    };
    let metadata = source.metadata()?;
    let mut changed = false;
    #[cfg(unix)]
    let unix_policy = {
        use std::os::unix::fs::MetadataExt;
        let Some((uid, gid, permissions)) = policy.unix_policy.as_ref() else {
            return Ok(None);
        };
        if metadata.uid() != *uid
            || metadata.gid() != *gid
            || &metadata.permissions() != permissions
        {
            changed = true;
        }
        (metadata.uid(), metadata.gid(), metadata.permissions())
    };
    #[cfg(not(unix))]
    let permissions = {
        let Some(permissions) = policy.permissions.as_ref() else {
            return Ok(None);
        };
        if &metadata.permissions() != permissions {
            changed = true;
        }
        metadata.permissions()
    };
    #[cfg(target_os = "linux")]
    let access_acl = {
        let current = linux_acl::read_access_acl_fd(source)?;
        if current.as_deref() != captured_acl {
            changed = true;
        }
        current
    };
    #[cfg(target_os = "macos")]
    let extended_acl = {
        let current = macos_acl::extended_acl_bytes_fd(source)?;
        if current.as_deref() != captured_acl {
            changed = true;
        }
        current
    };
    #[cfg(windows)]
    let dacl = if let Some(captured_dacl) = policy.dacl.as_ref() {
        let current = crate::player::capture_windows_dacl_handle(source)?;
        if &current != captured_dacl {
            changed = true;
        }
        Some(current)
    } else {
        None
    };
    if !changed {
        return Ok(None);
    }
    Ok(Some(LateSidecarPolicy {
        #[cfg(unix)]
        unix_policy,
        #[cfg(not(unix))]
        permissions,
        #[cfg(target_os = "linux")]
        access_acl,
        #[cfg(target_os = "macos")]
        extended_acl,
        #[cfg(windows)]
        dacl,
    }))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn capture_late_sidecar_policy(
    _policy: &ExistingSidecarPolicy,
    _captured_acl: Option<&[u8]>,
) -> io::Result<Option<LateSidecarPolicy>> {
    Ok(None)
}

/// Whether the published sidecar at `path` still carries the policy that was
/// staged onto it (the captured source policy), so late-policy adoption does
/// not overwrite a change already applied to the published path.
fn open_sidecar_matches_staged_policy(
    file: &fs::File,
    policy: &ExistingSidecarPolicy,
    captured_acl: Option<&[u8]>,
    staged_identity: StagedSidecarIdentity,
) -> io::Result<bool> {
    let _ = captured_acl;
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() {
        return Ok(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (metadata.dev(), metadata.ino()) != staged_identity {
            return Ok(false);
        }
        let Some((uid, gid, permissions)) = policy.unix_policy.as_ref() else {
            return Ok(false);
        };
        if metadata.uid() != *uid
            || metadata.gid() != *gid
            || &metadata.permissions() != permissions
        {
            return Ok(false);
        }
    }
    #[cfg(windows)]
    if windows_file_info(file)?.0 != staged_identity {
        return Ok(false);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = staged_identity;
    #[cfg(not(unix))]
    {
        let Some(permissions) = policy.permissions.as_ref() else {
            return Ok(false);
        };
        if &metadata.permissions() != permissions {
            return Ok(false);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let current = linux_acl::read_access_acl_fd(file)?;
        if current.as_deref() != captured_acl {
            return Ok(false);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let current = macos_acl::extended_acl_bytes_fd(file)?;
        if current.as_deref() != captured_acl {
            return Ok(false);
        }
    }
    #[cfg(windows)]
    if let Some(captured_dacl) = policy.dacl.as_ref() {
        let current = crate::player::capture_windows_dacl_handle(file)?;
        if &current != captured_dacl {
            return Ok(false);
        }
    }
    Ok(true)
}

fn sidecar_policy_adoption_error(path: &Path, err: io::Error) -> io::Error {
    io::Error::new(
        err.kind(),
        format!(
            "sidecar {} published with new contents, but the updated live policy could not be preserved: {err} (contents published, no data loss)",
            path.display()
        ),
    )
}

/// Verifies the published sidecar path still refers to the staged file and
/// that the staged file still carries the staged captured policy, so late
/// policy adoption does not overwrite a concurrent path replacement or policy
/// change.
///
/// On Unix the pinned staged descriptor prevents inode recycling, so comparing
/// the published path's device/inode to the staged identity detects a
/// replacement; the staged descriptor itself is then checked for the staged
/// policy. On Windows the published path is opened to compare its file
/// identity and DACL with the staged capture before the late policy is applied
/// through the pinned staged handle.
#[cfg(unix)]
fn published_sidecar_matches_staged(
    path: &Path,
    staged: &fs::File,
    policy: &ExistingSidecarPolicy,
    captured_acl: Option<&[u8]>,
    staged_identity: StagedSidecarIdentity,
) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file()
                || (metadata.dev(), metadata.ino()) != staged_identity
            {
                return Ok(false);
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    }
    open_sidecar_matches_staged_policy(staged, policy, captured_acl, staged_identity)
}

#[cfg(windows)]
fn published_sidecar_matches_staged(
    path: &Path,
    staged: &fs::File,
    policy: &ExistingSidecarPolicy,
    captured_acl: Option<&[u8]>,
    staged_identity: StagedSidecarIdentity,
) -> io::Result<bool> {
    let _ = staged;
    let published = open_published_sidecar_for_policy_adoption(path)?;
    open_sidecar_matches_staged_policy(&published, policy, captured_acl, staged_identity)
}

#[cfg(not(any(unix, windows)))]
fn published_sidecar_matches_staged(
    path: &Path,
    staged: &fs::File,
    policy: &ExistingSidecarPolicy,
    captured_acl: Option<&[u8]>,
    staged_identity: StagedSidecarIdentity,
) -> io::Result<bool> {
    let _ = path;
    open_sidecar_matches_staged_policy(staged, policy, captured_acl, staged_identity)
}

/// Applies the late live policy captured from the old sidecar inode onto the
/// newly published sidecar through the staged descriptor kept pinned across
/// the publish rename, in the same ownership -> ACL -> mode order used while
/// staging the replacement. The published path is first checked to still
/// refer to the staged file and carry the staged policy, so a replaced path or
/// concurrent policy change is refused.
fn adopt_late_sidecar_policy(
    path: &Path,
    file: &fs::File,
    policy: &ExistingSidecarPolicy,
    captured_acl: Option<&[u8]>,
    late: &LateSidecarPolicy,
    staged_identity: StagedSidecarIdentity,
) -> io::Result<()> {
    let matches =
        published_sidecar_matches_staged(path, file, policy, captured_acl, staged_identity)
            .map_err(|err| sidecar_policy_adoption_error(path, err))?;
    if !matches {
        return Err(sidecar_policy_adoption_error(
            path,
            io::Error::new(
                io::ErrorKind::InvalidData,
                "published sidecar policy changed concurrently; refusing to overwrite it",
            ),
        ));
    }
    let result = (|| -> io::Result<()> {
        #[cfg(unix)]
        {
            apply_unix_sidecar_ownership(file, late.unix_policy.0, late.unix_policy.1)?;
            #[cfg(target_os = "linux")]
            if let Some(acl) = late.access_acl.as_deref() {
                linux_acl::write_access_acl_fd(file, acl).map_err(wrap_sidecar_acl_error)?;
            } else {
                linux_acl::remove_access_acl_fd(file).map_err(wrap_sidecar_acl_error)?;
            }
            #[cfg(target_os = "macos")]
            match late.extended_acl.as_deref() {
                Some(_) => {
                    let source = policy.source.as_ref().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "captured source handle unavailable for macOS ACL adoption",
                        )
                    })?;
                    macos_acl::copy_access_acl_from_fd(source, file)
                        .map_err(wrap_sidecar_acl_error)?;
                }
                None => macos_acl::clear_extended_acl(file).map_err(wrap_sidecar_acl_error)?,
            }
            file.set_permissions(late.unix_policy.2.clone())?;
        }
        #[cfg(not(unix))]
        {
            file.set_permissions(late.permissions.clone())?;
            #[cfg(windows)]
            if let Some(dacl) = late.dacl.as_ref() {
                crate::player::apply_windows_dacl_snapshot_handle(file, dacl)?;
            } else if let Some(source) = policy.source.as_ref() {
                crate::player::copy_windows_dacl_between_handles(source, file)?;
            }
        }
        Ok(())
    })();
    result.map_err(|err| sidecar_policy_adoption_error(path, err))
}

/// Opens the published Windows sidecar for a read-only identity, attribute,
/// owner and DACL check before late-policy adoption; the late policy itself
/// is applied through the staged handle kept open across the rename.
#[cfg(windows)]
fn open_published_sidecar_for_policy_adoption(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    windows_sidecar_published_identity_access(&mut options);
    options.open(path)
}

/// Applies the captured sidecar policy to the staged Windows sidecar through
/// the still-open handle used to write and rename it, after revalidation and
/// immediately before the publish rename.
///
/// The handle shares only delete access, so other opens requesting data read
/// or write stay denied while the staged temp carries the captured policy.
/// For an existing sidecar this applies the captured `policy.dacl` snapshot
/// (owner SID and DACL) rather than re-reading the live source handle, so a
/// late owner or DACL change on the source is detected after publish instead
/// of being silently adopted here. For a new-sidecar probe (`policy.dacl` is
/// `None`) it copies the probe owner and DACL through the open handles.
#[cfg(windows)]
fn apply_windows_staged_sidecar_policy(
    file: &fs::File,
    policy: &ExistingSidecarPolicy,
) -> io::Result<()> {
    if let Some(permissions) = policy.permissions.as_ref() {
        file.set_permissions(permissions.clone())?;
    }
    // A denied owner or DACL restore is marked so the caller can fall back to
    // an in-place rewrite of a regular single-link existing sidecar, which
    // keeps the live file's owner and DACL. The read-only attribute set above
    // is left unmarked: a refusal there is not specific to the captured
    // owner/DACL snapshot and keeps the existing hard failure.
    let dacl_result = if let Some(dacl) = policy.dacl.as_ref() {
        crate::player::apply_windows_dacl_snapshot_handle(file, dacl)
    } else if let Some(source) = policy.source.as_ref() {
        crate::player::copy_windows_dacl_between_handles(source, file)
    } else {
        Ok(())
    };
    dacl_result.map_err(wrap_windows_sidecar_policy_error)?;
    Ok(())
}

/// Removes one staging entry without following a final symlink: directories
/// are removed only when empty and every other entry (including a symlink) is
/// unlinked as a path entry.
pub(crate) fn remove_stage_entry(path: &Path) {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() => {
            let _ = fs::remove_dir(path);
        }
        Ok(_) => {
            let _ = fs::remove_file(path);
        }
        Err(_) => {}
    }
}

/// Removes a staged sidecar temp and its private staging directory without
/// following a symlink.
///
/// On anchored Unix targets the temp is unlinked relative to the pinned
/// verified staging-directory descriptor when available, so cleanup never
/// follows a replaced staging-directory symlink. On other platforms, and on
/// anchored targets when no descriptor was obtained, temp creation already
/// cleaned up through the descriptor on failure, so only the staging path
/// entry is removed.
fn remove_sidecar_stage(staged_dir: Option<&fs::File>, temp: &Path, stage_dir: &Path) {
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    {
        if let Some(dir) = staged_dir {
            anchored_stage::unlink_temp_in_dir(dir, temp);
        } else {
            let _ = temp;
        }
        remove_stage_entry(stage_dir);
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    )))]
    {
        let _ = staged_dir;
        remove_stage_entry(temp);
        remove_stage_entry(stage_dir);
    }
}

fn write_slot_sidecar_with_hooks(
    path: &Path,
    bytes: &[u8],
    observe_temp: &dyn Fn(&Path),
    policy_hook: Option<SidecarPolicyHook<'_>>,
) -> io::Result<()> {
    write_slot_sidecar_with_hooks_and_acl(path, bytes, observe_temp, policy_hook, None, None)
}

fn write_slot_sidecar_with_hooks_and_acl(
    path: &Path,
    bytes: &[u8],
    observe_temp: &dyn Fn(&Path),
    policy_hook: Option<SidecarPolicyHook<'_>>,
    acl_read_hook: Option<SidecarAclReadHook<'_>>,
    acl_write_hook: Option<SidecarAclWriteHook<'_>>,
) -> io::Result<()> {
    write_slot_sidecar_with_hooks_and_acl_inner(
        path,
        bytes,
        observe_temp,
        policy_hook,
        acl_read_hook,
        acl_write_hook,
        None,
        None,
        None,
    )
}

/// Test-only entry point that runs `pre_rename_hook` after the live sidecar
/// policy revalidation succeeds and immediately before the publish rename, so
/// a test can simulate an external policy change in that window.
#[cfg(all(test, unix))]
fn write_slot_sidecar_with_hooks_and_acl_and_pre_rename(
    path: &Path,
    bytes: &[u8],
    observe_temp: &dyn Fn(&Path),
    policy_hook: Option<SidecarPolicyHook<'_>>,
    acl_read_hook: Option<SidecarAclReadHook<'_>>,
    acl_write_hook: Option<SidecarAclWriteHook<'_>>,
    pre_rename_hook: &dyn Fn(&Path),
) -> io::Result<()> {
    write_slot_sidecar_with_hooks_and_acl_inner(
        path,
        bytes,
        observe_temp,
        policy_hook,
        acl_read_hook,
        acl_write_hook,
        Some(pre_rename_hook),
        None,
        None,
    )
}

/// Test-only entry point that runs `pre_rename_hook` before the publish
/// rename and `post_rename_hook` after it and before late-policy adoption, so
/// a test can simulate policy changes and path replacement in that window.
#[cfg(all(test, unix))]
fn write_slot_sidecar_with_rename_hooks(
    path: &Path,
    bytes: &[u8],
    pre_rename_hook: &dyn Fn(&Path),
    post_rename_hook: &dyn Fn(&Path),
) -> io::Result<()> {
    write_slot_sidecar_with_hooks_and_acl_inner(
        path,
        bytes,
        &|_| {},
        None,
        None,
        None,
        Some(pre_rename_hook),
        Some(post_rename_hook),
        None,
    )
}

/// Test-only entry point that runs `stage_dir_hook` after the private staging
/// directory is created and before the staged temp is created inside it, so a
/// test can simulate replacing the staging directory in that window.
#[cfg(all(test, unix))]
fn write_slot_sidecar_with_stage_dir_hook(
    path: &Path,
    bytes: &[u8],
    stage_dir_hook: &dyn Fn(&Path),
) -> io::Result<()> {
    write_slot_sidecar_with_hooks_and_acl_inner(
        path,
        bytes,
        &|_| {},
        None,
        None,
        None,
        None,
        None,
        Some(stage_dir_hook),
    )
}

#[allow(clippy::too_many_arguments)]
fn write_slot_sidecar_with_hooks_and_acl_inner(
    path: &Path,
    bytes: &[u8],
    observe_temp: &dyn Fn(&Path),
    policy_hook: Option<SidecarPolicyHook<'_>>,
    acl_read_hook: Option<SidecarAclReadHook<'_>>,
    acl_write_hook: Option<SidecarAclWriteHook<'_>>,
    pre_rename_hook: Option<&dyn Fn(&Path)>,
    post_rename_hook: Option<&dyn Fn(&Path)>,
    stage_dir_hook: Option<&dyn Fn(&Path)>,
) -> io::Result<()> {
    #[cfg(not(target_os = "linux"))]
    let _ = (acl_read_hook, acl_write_hook);
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let hash = raw_basename_hash(path);
    let mut policy = ExistingSidecarPolicy::capture(path)?;
    #[cfg(target_os = "linux")]
    let mut existing_access_acl = if let Some(source) = policy.source.as_ref() {
        let read = match acl_read_hook {
            Some(hook) => hook(source),
            None => linux_acl::read_access_acl_fd(source),
        };
        match read {
            Ok(acl) => acl,
            Err(err) => {
                let err = wrap_sidecar_acl_error(err);
                if policy.can_write_in_place() {
                    return write_slot_sidecar_in_place(
                        path,
                        bytes,
                        &InPlaceSidecarIdentity::from_policy(&policy),
                    );
                }
                return Err(err);
            }
        }
    } else {
        None
    };
    #[cfg(target_os = "macos")]
    let mut existing_macos_acl = if let Some(source) = policy.source.as_ref() {
        match macos_acl::extended_acl_bytes_fd(source) {
            Ok(acl) => acl,
            Err(err) => {
                let err = wrap_sidecar_acl_error(err);
                if policy.can_write_in_place() {
                    return write_slot_sidecar_in_place(
                        path,
                        bytes,
                        &InPlaceSidecarIdentity::from_policy(&policy),
                    );
                }
                return Err(err);
            }
        }
    } else {
        None
    };
    #[cfg(any(windows, target_os = "macos"))]
    let mut probe_guard: Option<TempPathGuard> = None;
    if !policy.exists {
        let (guard, probe_file) = create_sidecar_policy_probe(parent, hash)?;
        #[cfg(target_os = "linux")]
        {
            let read = match acl_read_hook {
                Some(hook) => hook(&probe_file),
                None => linux_acl::read_access_acl_fd(&probe_file),
            };
            existing_access_acl = read.map_err(wrap_sidecar_acl_error)?;
        }
        #[cfg(target_os = "macos")]
        {
            existing_macos_acl =
                macos_acl::extended_acl_bytes_fd(&probe_file).map_err(wrap_sidecar_acl_error)?;
        }
        policy = ExistingSidecarPolicy::capture_new_file_probe(probe_file)?;
        #[cfg(any(windows, target_os = "macos"))]
        {
            probe_guard = Some(guard);
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let mut guard = guard;
            guard.remove();
        }
    }
    let mut last_error = None;
    for attempt in 0..128u32 {
        let (stage_name, temp_name) = if attempt < 64 {
            (
                format!(".unko-sidecar-{hash:016x}.stage{attempt}"),
                format!(".unko-sidecar-{hash:016x}.tmp{attempt}"),
            )
        } else {
            let nonce = sidecar_fallback_nonce(attempt - 64);
            (
                format!(".unko-sidecar-{hash:016x}.stage-r{nonce:016x}"),
                format!(".unko-sidecar-{hash:016x}.tmp-r{nonce:016x}"),
            )
        };
        let stage_dir = parent.join(stage_name);
        match create_restricted_dir(&stage_dir) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(err);
                continue;
            }
            Err(err) if sidecar_atomic_fallback_allowed(&err) && policy.can_write_in_place() => {
                return write_slot_sidecar_in_place(
                    path,
                    bytes,
                    &InPlaceSidecarIdentity::from_policy(&policy),
                );
            }
            Err(err) => return Err(err),
        }
        if let Some(hook) = stage_dir_hook {
            hook(&stage_dir);
        }
        let temp = stage_dir.join(temp_name);
        let StagedSidecarTemp {
            mut file,
            stage_dir: staged_dir,
        } = match create_staged_sidecar_temp(&stage_dir, &temp) {
            Ok(staged) => staged,
            Err(err) => {
                if is_unusable_stage_dir_error(&err) {
                    // The staging path no longer opens as the private
                    // owner-only directory just created: remove that path
                    // entry without touching any replacement target and retry.
                    remove_stage_entry(&stage_dir);
                    last_error = Some(err);
                    continue;
                }
                remove_sidecar_stage(None, &temp, &stage_dir);
                if err.kind() == io::ErrorKind::AlreadyExists {
                    last_error = Some(err);
                    continue;
                }
                if sidecar_atomic_fallback_allowed(&err) && policy.can_write_in_place() {
                    return write_slot_sidecar_in_place(
                        path,
                        bytes,
                        &InPlaceSidecarIdentity::from_policy(&policy),
                    );
                }
                return Err(err);
            }
        };
        observe_temp(&temp);
        let write_result = (|| -> io::Result<()> {
            #[cfg(target_os = "macos")]
            macos_acl::clear_extended_acl(&file).map_err(wrap_sidecar_acl_error)?;
            file.write_all(bytes)?;
            // On Unix keep the staged temp owner-only while applying
            // ownership, then copy the source ACL, and restore the source mode
            // last. Applying the source mode before the ACL copy would briefly
            // grant the owning group access that the copied ACL then removes.
            // Windows keeps the creation-time owner-only DACL through write
            // and revalidation; its captured policy is applied through the
            // still-open staged handle after revalidation and before rename.
            #[cfg(unix)]
            if let Some(hook) = policy_hook {
                hook(&file)?;
            } else if let Some((uid, gid, _)) = policy.unix_policy.as_ref() {
                apply_unix_sidecar_ownership(&file, *uid, *gid)?;
            }
            #[cfg(not(unix))]
            {
                let _ = policy_hook;
            }
            #[cfg(not(any(unix, windows)))]
            if let Some(permissions) = policy.permissions.as_ref() {
                file.set_permissions(permissions.clone())?;
            }
            #[cfg(target_os = "linux")]
            if let Some(acl) = existing_access_acl.as_deref() {
                let write_acl = match acl_write_hook {
                    Some(hook) => hook(&file, acl),
                    None => linux_acl::write_access_acl_fd(&file, acl),
                };
                write_acl.map_err(wrap_sidecar_acl_error)?;
            } else if policy.exists && policy.regular {
                // An existing regular sidecar has no access ACL: drop any
                // access ACL inherited from a directory default ACL on the
                // temp before restoring the source mode, so inherited
                // named-user entries cannot be unmasked.
                linux_acl::remove_access_acl_fd(&file).map_err(wrap_sidecar_acl_error)?;
            }
            #[cfg(target_os = "macos")]
            if let Some(source) = policy.source.as_ref() {
                macos_acl::copy_access_acl_from_fd(source, &file)
                    .map_err(wrap_sidecar_acl_error)?;
            }
            #[cfg(unix)]
            if let Some((_, _, permissions)) = policy.unix_policy.as_ref() {
                file.set_permissions(permissions.clone())?;
            }
            Ok(())
        })();
        let staged_identity = match &write_result {
            Ok(()) => match staged_sidecar_identity(&file) {
                Ok(identity) => Some(identity),
                Err(err) => {
                    drop(file);
                    remove_sidecar_stage(staged_dir.as_ref(), &temp, &stage_dir);
                    return Err(err);
                }
            },
            Err(_) => None,
        };
        if let Err(err) = write_result {
            drop(file);
            remove_sidecar_stage(staged_dir.as_ref(), &temp, &stage_dir);
            #[cfg(unix)]
            if is_sidecar_ownership_policy_failure(&err) && policy.can_write_in_place() {
                return write_slot_sidecar_in_place(
                    path,
                    bytes,
                    &InPlaceSidecarIdentity::from_policy(&policy),
                );
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            if is_sidecar_acl_policy_failure(&err) && policy.can_write_in_place() {
                return write_slot_sidecar_in_place(
                    path,
                    bytes,
                    &InPlaceSidecarIdentity::from_policy(&policy),
                );
            }
            return Err(err);
        }
        let Some(staged_identity) = staged_identity else {
            unreachable!("staged identity is captured after a successful write");
        };
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(mut guard) = probe_guard.take() {
            guard.remove();
        }
        #[cfg(target_os = "linux")]
        let captured_acl = existing_access_acl.as_deref();
        #[cfg(target_os = "macos")]
        let captured_acl = existing_macos_acl.as_deref();
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let captured_acl: Option<&[u8]> = None;
        if let Err(err) = revalidate_sidecar_policy(path, &policy, captured_acl) {
            drop(file);
            remove_sidecar_stage(staged_dir.as_ref(), &temp, &stage_dir);
            return Err(err);
        }
        if let Some(hook) = pre_rename_hook {
            hook(path);
        }
        // On Windows apply the captured read-only attribute and DACL to the
        // staged temp through the still-open handle (whose share mode still
        // denies data read/write opens) immediately before rename, so the
        // publish rename atomically exposes the final policy and a pre-publish
        // failure leaves the existing sidecar untouched.
        #[cfg(windows)]
        if let Err(err) = apply_windows_staged_sidecar_policy(&file, &policy) {
            drop(file);
            remove_sidecar_stage(staged_dir.as_ref(), &temp, &stage_dir);
            if is_windows_sidecar_policy_failure(&err) && policy.can_write_in_place() {
                return write_slot_sidecar_in_place(
                    path,
                    bytes,
                    &InPlaceSidecarIdentity::from_policy(&policy),
                );
            }
            return Err(err);
        }
        match publish_staged_sidecar(staged_dir.as_ref(), staged_identity, &temp, path) {
            Ok(()) => {
                // Leaving an empty owner-only staging directory would be
                // harmless, so a removal failure is not reported as a failed
                // publish.
                remove_stage_entry(&stage_dir);
                // Keep the staged handle open through late-policy adoption.
                if let Some(hook) = post_rename_hook {
                    hook(path);
                }
                // POSIX rename has no compare-and-swap: an external chmod,
                // setfacl or chgrp between revalidation and rename lands on
                // the old inode. Detect that late change through the still-open
                // source handle and adopt the updated policy onto the
                // published sidecar through the pinned staged descriptor.
                match capture_late_sidecar_policy(&policy, captured_acl) {
                    Ok(None) => return Ok(()),
                    Ok(Some(late)) => {
                        return adopt_late_sidecar_policy(
                            path,
                            &file,
                            &policy,
                            captured_acl,
                            &late,
                            staged_identity,
                        );
                    }
                    Err(err) => return Err(sidecar_policy_adoption_error(path, err)),
                }
            }
            Err(err) => {
                drop(file);
                remove_sidecar_stage(staged_dir.as_ref(), &temp, &stage_dir);
                if sidecar_atomic_fallback_allowed(&err) && policy.can_write_in_place() {
                    return write_slot_sidecar_in_place(
                        path,
                        bytes,
                        &InPlaceSidecarIdentity::from_policy(&policy),
                    );
                }
                return Err(err);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("could not create sidecar temp for {}", path.display()),
        )
    }))
}

/// Reads a file's length and FNV-1a content fingerprint, reading at most
/// `SIDECAR_FINGERPRINT_MAX_BYTES + 1` bytes.
///
/// An oversized stream is rejected with an explicit error instead of reading
/// to EOF, so a sparse or concurrently grown sidecar cannot force an unbounded
/// read.
fn reader_fingerprint(mut reader: impl Read) -> io::Result<SidecarFingerprint> {
    let limit = SIDECAR_FINGERPRINT_MAX_BYTES;
    let mut hash = FNV1A_OFFSET;
    let mut len = 0u64;
    let mut buf = [0u8; 8192];
    while len <= limit {
        let remaining = usize::try_from(limit + 1 - len).unwrap_or(usize::MAX);
        let want = remaining.min(buf.len());
        let read = reader.read(&mut buf[..want])?;
        if read == 0 {
            break;
        }
        len += read as u64;
        hash = fnv1a_update(hash, &buf[..read]);
    }
    if len > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("sidecar too large: exceeds the {limit}-byte fingerprint limit"),
        ));
    }
    Ok(SidecarFingerprint { len, hash })
}

/// Whether a reader's content matches `expected`, reading at most
/// `expected.len + 1` bytes.
///
/// The bound means a file that grows concurrently cannot force an unbounded
/// read: any extra byte proves the length differs and the result is `false`.
fn reader_fingerprint_matches(
    mut reader: impl Read,
    expected: SidecarFingerprint,
) -> io::Result<bool> {
    let limit = expected.len.saturating_add(1);
    let mut hash = FNV1A_OFFSET;
    let mut len = 0u64;
    let mut buf = [0u8; 8192];
    while len < limit {
        let remaining = usize::try_from(limit - len).unwrap_or(usize::MAX);
        let want = remaining.min(buf.len());
        let read = reader.read(&mut buf[..want])?;
        if read == 0 {
            break;
        }
        len += read as u64;
        hash = fnv1a_update(hash, &buf[..read]);
    }
    Ok(len == expected.len && hash == expected.hash)
}

/// Fingerprint of the published state bytes passed by the takeover caller.
fn state_bytes_fingerprint(bytes: &[u8]) -> SidecarFingerprint {
    SidecarFingerprint {
        len: bytes.len() as u64,
        hash: fnv1a_hash(bytes),
    }
}

/// Reads a sidecar's length and FNV-1a content fingerprint.
///
/// A missing or non-regular entry is reported as absent so reconciliation
/// leaves anything unexpected untouched. A regular sidecar larger than
/// `SIDECAR_FINGERPRINT_MAX_BYTES` is rejected before any content is read.
fn sidecar_fingerprint(path: &Path) -> io::Result<Option<SidecarFingerprint>> {
    let Some(file) = open_regular_file(path)? else {
        return Ok(None);
    };
    let metadata = file.metadata()?;
    if metadata.len() > SIDECAR_FINGERPRINT_MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "legacy sidecar too large: {} exceeds the {}-byte fingerprint limit",
                path.display(),
                SIDECAR_FINGERPRINT_MAX_BYTES
            ),
        ));
    }
    Ok(Some(reader_fingerprint(file)?))
}

/// Whether the sidecar at `path` still matches `expected`.
///
/// The file length is checked before any content is hashed, so a mismatched
/// or grown file is rejected without reading its contents. An `expected`
/// length above `SIDECAR_FINGERPRINT_MAX_BYTES` is rejected without opening
/// the file so a malformed or trusted marker cannot demand an oversized read.
/// A missing or non-regular entry is reported as `false`.
fn sidecar_fingerprint_matches(path: &Path, expected: SidecarFingerprint) -> io::Result<bool> {
    if expected.len > SIDECAR_FINGERPRINT_MAX_BYTES {
        return Ok(false);
    }
    let Some(file) = open_regular_file(path)? else {
        return Ok(false);
    };
    if file.metadata()?.len() != expected.len {
        return Ok(false);
    }
    reader_fingerprint_matches(file, expected)
}

fn encode_cleanup_marker(
    magic: &[u8],
    state_identity: u64,
    folded_identity: bool,
    published_state: SidecarFingerprint,
    thumb: Option<SidecarFingerprint>,
    meta: Option<SidecarFingerprint>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(magic.len() + CLEANUP_MARKER_META_LEN);
    out.extend_from_slice(magic);
    let mut flags = 0u8;
    if thumb.is_some() {
        flags |= 0x01;
    }
    if meta.is_some() {
        flags |= 0x02;
    }
    if folded_identity {
        flags |= 0x04;
    }
    out.push(flags);
    out.extend_from_slice(&state_identity.to_le_bytes());
    out.extend_from_slice(&published_state.len.to_le_bytes());
    out.extend_from_slice(&published_state.hash.to_le_bytes());
    for fp in [thumb, meta] {
        let fp = fp.unwrap_or(SidecarFingerprint { len: 0, hash: 0 });
        out.extend_from_slice(&fp.len.to_le_bytes());
        out.extend_from_slice(&fp.hash.to_le_bytes());
    }
    out
}

fn parse_cleanup_marker(bytes: &[u8]) -> Option<CleanupMarker> {
    if bytes.len() != CLEANUP_MARKER_LEN {
        return None;
    }
    let mut magic = [0u8; CLEANUP_MARKER_MAGIC_LEN];
    magic.copy_from_slice(&bytes[..CLEANUP_MARKER_MAGIC_LEN]);
    let flags = bytes[CLEANUP_MARKER_MAGIC_LEN];
    if flags & !0x07 != 0 {
        return None;
    }
    let state_identity = u64::from_le_bytes(
        bytes[CLEANUP_MARKER_MAGIC_LEN + 1..CLEANUP_MARKER_MAGIC_LEN + 9]
            .try_into()
            .ok()?,
    );
    let published_offset = CLEANUP_MARKER_MAGIC_LEN + 9;
    let published_state = SidecarFingerprint {
        len: u64::from_le_bytes(
            bytes[published_offset..published_offset + 8]
                .try_into()
                .ok()?,
        ),
        hash: u64::from_le_bytes(
            bytes[published_offset + 8..published_offset + 16]
                .try_into()
                .ok()?,
        ),
    };
    let decode = |offset: usize, present: bool| -> Option<Option<SidecarFingerprint>> {
        let len = u64::from_le_bytes(bytes[offset..offset + 8].try_into().ok()?);
        let hash = u64::from_le_bytes(bytes[offset + 8..offset + 16].try_into().ok()?);
        if present {
            Some(Some(SidecarFingerprint { len, hash }))
        } else if len == 0 && hash == 0 {
            Some(None)
        } else {
            None
        }
    };
    let thumb = decode(published_offset + 16, flags & 0x01 != 0)?;
    let meta = decode(published_offset + 32, flags & 0x02 != 0)?;
    Some(CleanupMarker {
        magic,
        state_identity,
        folded_identity: flags & 0x04 != 0,
        published_state,
        thumb,
        meta,
    })
}

/// Re-encodes a cleanup marker payload after a publish rename moved the state
/// to a new stored basename casing.
///
/// Preserves the recorded magic, published-state fingerprint and sidecar
/// fingerprints while recomputing the raw/canonical state identity hash from
/// `state_path`. Returns `None` when the payload is not a complete marker, so
/// callers can preserve their existing behavior for malformed markers.
pub(crate) fn retarget_cleanup_marker_payload(
    payload: &[u8],
    state_path: &Path,
) -> Option<Vec<u8>> {
    let parsed = parse_cleanup_marker(payload)?;
    let (state_identity, folded_identity) = marker_state_identity_hash(state_path);
    Some(encode_cleanup_marker(
        &parsed.magic,
        state_identity,
        folded_identity,
        parsed.published_state,
        parsed.thumb,
        parsed.meta,
    ))
}

/// Bounded retirement tombstone path beside an explicit cleanup marker path.
///
/// Derived from the marker path itself so retiring a marker resolved before a
/// state deletion still uses the same sibling tombstone identity.
fn retirement_tombstone_path_for_marker(marker: &Path, attempt: u32) -> PathBuf {
    let name = marker
        .file_name()
        .unwrap_or(marker.as_os_str())
        .to_os_string();
    let mut tombstone = name;
    if attempt == 0 {
        tombstone.push(".retiring");
    } else {
        tombstone.push(format!(".retiring.{attempt}"));
    }
    marker.with_file_name(tombstone)
}

/// Unpredictable fallback retirement tombstone path beside a cleanup marker.
///
/// Used only after all fixed candidate names are occupied by untrusted
/// entries, so a participant cannot reserve a finite namespace and prevent a
/// trusted marker from retiring.
fn retirement_tombstone_fallback_path_for_marker(marker: &Path, attempt: u32) -> PathBuf {
    use std::hash::{BuildHasher, Hasher};

    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(attempt);
    hasher.write_u32(std::process::id());
    if let Ok(elapsed) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        hasher.write_u128(elapsed.as_nanos());
    }
    let nonce = hasher.finish();
    let name = marker
        .file_name()
        .unwrap_or(marker.as_os_str())
        .to_os_string();
    let mut tombstone = name;
    tombstone.push(format!(".retiring.r{nonce:016x}"));
    marker.with_file_name(tombstone)
}

/// Deterministic pending-retirement record path beside a cleanup marker.
///
/// A random-suffix fallback tombstone is not derivable without listing the
/// parent directory. This owner-only record stores the complete marker payload
/// followed by the fallback tombstone's basename so reconciliation and deletion
/// can still find the tombstone in write+execute-only directories where
/// `read_dir` fails.
#[cfg(test)]
fn retirement_pending_record_path_for_marker(marker: &Path) -> PathBuf {
    retirement_pending_record_path_for_marker_attempt(marker, 0)
}

fn retirement_pending_record_path_for_marker_attempt(marker: &Path, attempt: u32) -> PathBuf {
    let name = marker
        .file_name()
        .unwrap_or(marker.as_os_str())
        .to_os_string();
    let mut record = name;
    record.push(".retiring.pending");
    if attempt > 0 {
        record.push(format!(".{attempt}"));
    }
    marker.with_file_name(record)
}

fn pending_record_marker_name(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let (marker_name, suffix) = name.split_once(".retiring.pending")?;
    if marker_name.is_empty() {
        return None;
    }
    if suffix.is_empty() {
        return Some(marker_name);
    }
    let rest = suffix.strip_prefix('.')?;
    if !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()) {
        Some(marker_name)
    } else {
        None
    }
}

/// Validates the random-tombstone basename of a pending-retirement record
/// beside `path` and returns its target path.
fn validate_retirement_pending_record_target(path: &Path, target: &str) -> Option<PathBuf> {
    let marker_name = pending_record_marker_name(path)?;
    let expected_prefix = format!("{marker_name}.retiring.r");
    if !target.starts_with(&expected_prefix) || target.len() != expected_prefix.len() + 16 {
        return None;
    }
    let suffix = &target[expected_prefix.len()..];
    if !suffix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Some(parent.join(target))
}

/// Parses a pending-retirement record into its recorded marker and the target
/// random tombstone path.
///
/// The record must have the marker's pending-record basename and hold a
/// complete marker payload followed by a valid random-tombstone basename for
/// that same marker. Anything else is ignored as malformed.
fn parse_retirement_pending_record(path: &Path, bytes: &[u8]) -> Option<(CleanupMarker, PathBuf)> {
    if bytes.len() <= CLEANUP_MARKER_LEN {
        return None;
    }
    let marker = parse_cleanup_marker(&bytes[..CLEANUP_MARKER_LEN])?;
    let target = std::str::from_utf8(&bytes[CLEANUP_MARKER_LEN..]).ok()?;
    let target_path = validate_retirement_pending_record_target(path, target)?;
    Some((marker, target_path))
}

/// Extracts the random-tombstone target from a pending-retirement record even
/// when it records the bounded malformed replacement for an oversized marker.
///
/// This is only for discovering and clearing the bounded fallback tombstone;
/// malformed records still never classify as an owned marker.
fn parse_retirement_pending_record_target(path: &Path, bytes: &[u8]) -> Option<PathBuf> {
    if bytes.len() <= CLEANUP_MARKER_LEN {
        return None;
    }
    let marker_bytes = &bytes[..CLEANUP_MARKER_LEN];
    if marker_bytes != MALFORMED_OVERSIZED_MARKER_PAYLOAD.as_slice()
        && parse_cleanup_marker(marker_bytes).is_none()
    {
        return None;
    }
    let target = std::str::from_utf8(&bytes[CLEANUP_MARKER_LEN..]).ok()?;
    validate_retirement_pending_record_target(path, target)
}

/// Directory entry names captured once for cleanup prefilter lookups.
///
/// `names` is `None` when the directory cannot be listed (for example a
/// write+execute-only directory); pending-record candidates are still found by
/// their deterministic paths without a directory snapshot.
struct DirectoryEntrySnapshot {
    directory: PathBuf,
    names: Option<Vec<String>>,
}

impl DirectoryEntrySnapshot {
    fn scan(directory: &Path) -> Self {
        let names = fs::read_dir(directory).ok().map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        });
        Self {
            directory: directory.to_path_buf(),
            names,
        }
    }
}

fn push_retirement_candidate_name(
    candidates: &mut Vec<PathBuf>,
    seen: &mut HashSet<PathBuf>,
    parent: &Path,
    prefix: &str,
    entry_name: &str,
) {
    let Some(suffix) = entry_name.strip_prefix(prefix) else {
        return;
    };
    let is_candidate = if suffix.is_empty() {
        true
    } else if let Some(rest) = suffix.strip_prefix('.') {
        (!rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
            || (rest.len() == 17
                && rest.starts_with('r')
                && rest[1..].bytes().all(|byte| byte.is_ascii_hexdigit()))
    } else {
        false
    };
    if !is_candidate {
        return;
    }
    let path = parent.join(entry_name);
    if seen.insert(path.clone()) {
        candidates.push(path);
    }
}

/// Fixed and discovered random-suffix retirement tombstone paths beside
/// `marker`.
///
/// Fixed names are enumerated for compatibility. A pending-retirement record
/// names a fallback tombstone without needing directory listing, so it is read
/// first; its target is included before the record itself so clearing removes
/// the tombstone before its pointer. When listing succeeds, entries matching
/// the marker's retirement prefix with a fixed or random suffix are also
/// included. Trust and ownership checks still decide whether an entry is
/// retired; untrusted entries are left untouched.
fn retirement_tombstone_candidates_for_marker(marker: &Path) -> Vec<PathBuf> {
    retirement_tombstone_candidates_for_marker_with_snapshot(marker, None)
}

fn retirement_tombstone_candidates_for_marker_with_snapshot(
    marker: &Path,
    snapshot: Option<&DirectoryEntrySnapshot>,
) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = (0..RETIREMENT_TOMBSTONE_ATTEMPTS)
        .map(|attempt| retirement_tombstone_path_for_marker(marker, attempt))
        .collect();
    let mut seen: HashSet<PathBuf> = candidates.iter().cloned().collect();
    let Some(name) = marker.file_name().and_then(|name| name.to_str()) else {
        return candidates;
    };
    let parent = marker
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut pending_records = Vec::with_capacity(RETIREMENT_PENDING_RECORD_ATTEMPTS as usize);
    let mut pending_targets = Vec::new();
    for attempt in 0..RETIREMENT_PENDING_RECORD_ATTEMPTS {
        let pending_record = retirement_pending_record_path_for_marker_attempt(marker, attempt);
        if let Ok(Some(bytes)) =
            read_regular_file_bounded(&pending_record, RETIREMENT_PENDING_RECORD_MAX_LEN)
        {
            if let Some(target) = parse_retirement_pending_record_target(&pending_record, &bytes) {
                if !pending_targets.contains(&target) {
                    pending_targets.push(target);
                }
            }
        }
        pending_records.push(pending_record);
    }
    let prefix = format!("{name}.retiring");
    let snapshot_names = snapshot
        .and_then(|snapshot| (snapshot.directory == parent).then_some(snapshot.names.as_deref()));
    match snapshot_names {
        Some(Some(names)) => {
            for entry_name in names {
                push_retirement_candidate_name(
                    &mut candidates,
                    &mut seen,
                    parent,
                    &prefix,
                    entry_name,
                );
            }
        }
        Some(None) => {}
        None => {
            if let Ok(entries) = fs::read_dir(parent) {
                for entry in entries.flatten() {
                    let Ok(entry_name) = entry.file_name().into_string() else {
                        continue;
                    };
                    push_retirement_candidate_name(
                        &mut candidates,
                        &mut seen,
                        parent,
                        &prefix,
                        &entry_name,
                    );
                }
            }
        }
    }
    for target in pending_targets {
        if seen.insert(target.clone()) {
            candidates.push(target);
        }
    }
    for pending_record in pending_records {
        if seen.insert(pending_record.clone()) {
            candidates.push(pending_record);
        }
    }
    candidates
}

/// Whether the current sidecar is still the legacy sidecar a marker recorded
/// as authorized for removal. A changed or absent file returns false, and so
/// does a sidecar modified after the marker was created: a later ordinary save
/// may write sidecar bytes identical to the legacy fingerprint, and its
/// publication time proves it is successor-authored rather than legacy.
fn sidecar_matches_marker(
    path: &Path,
    expected: Option<SidecarFingerprint>,
    marker_modified: Option<SystemTime>,
) -> io::Result<bool> {
    let Some(expected) = expected else {
        return Ok(false);
    };
    if !sidecar_fingerprint_matches(path, expected)? {
        return Ok(false);
    }
    if let Some(marker_modified) = marker_modified {
        if let Ok(metadata) = fs::symlink_metadata(path) {
            if let Ok(sidecar_modified) = metadata.modified() {
                if sidecar_modified > marker_modified {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// Default display name for a slot.
#[must_use]
pub fn default_slot_name(slot: u8) -> String {
    format!("Slot {slot}")
}

/// Trims, collapses whitespace, drops control characters and limits the
/// length. Returns `None` when nothing meaningful remains.
#[must_use]
pub fn sanitize_slot_name(name: &str) -> Option<String> {
    let mut cleaned = String::new();
    let mut pending_space = false;
    for ch in name.chars() {
        // Tabs and newlines are whitespace and fold to one space; other
        // control characters are dropped.
        if ch.is_whitespace() {
            pending_space = !cleaned.is_empty();
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if pending_space {
            cleaned.push(' ');
            pending_space = false;
        }
        cleaned.push(ch);
        if cleaned.chars().count() >= NAME_LIMIT {
            break;
        }
    }
    let trimmed = cleaned.trim_end();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// One slot's current on-disk state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotInfo {
    /// Slot index.
    pub slot: u8,
    /// Whether a state file exists.
    pub exists: bool,
    /// User-visible name (or the default for an empty slot).
    pub name: String,
    /// Emulated frame at the save point; `0` when unknown.
    pub frame: u64,
    /// Unix seconds of the save; `0` when unknown.
    pub saved_unix: u64,
    /// State file size in bytes.
    pub bytes: u64,
    /// Whether a thumbnail sidecar exists.
    pub has_thumb: bool,
}

/// Outcome of installing a random-suffix fallback retirement tombstone.
enum FallbackRetirementOutcome {
    Installed,
    TombstoneOccupied,
    PendingRecordOccupied,
}

#[derive(Debug)]
struct RetirementNamespaceExhausted(String);

impl std::fmt::Display for RetirementNamespaceExhausted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RetirementNamespaceExhausted {}

fn retirement_namespace_exhausted_error(marker: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        RetirementNamespaceExhausted(format!(
            "no free retirement tombstone or pending record name for cleanup marker: {}",
            marker.display()
        )),
    )
}

fn is_retirement_namespace_exhausted(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(|inner| inner.is::<RetirementNamespaceExhausted>())
}

/// Paths and sidecars for one game's slots.
#[derive(Debug, Clone)]
pub struct SlotStore {
    directory: PathBuf,
    prefix: String,
}

impl SlotStore {
    /// Creates a store for `stem`/`core_id` inside `directory`.
    #[must_use]
    pub fn new(directory: &Path, stem: &str, core_id: &str) -> Self {
        Self {
            directory: directory.to_path_buf(),
            prefix: format!("{stem}.{core_id}"),
        }
    }

    /// State file path.
    #[must_use]
    pub fn state_path(&self, slot: u8) -> PathBuf {
        self.directory
            .join(format!("{}.slot{slot}.state", self.prefix))
    }

    /// Thumbnail sidecar path.
    #[must_use]
    pub fn thumb_path(&self, slot: u8) -> PathBuf {
        self.directory
            .join(format!("{}.slot{slot}.thumb", self.prefix))
    }

    /// Metadata sidecar path.
    #[must_use]
    pub fn meta_path(&self, slot: u8) -> PathBuf {
        self.directory
            .join(format!("{}.slot{slot}.meta", self.prefix))
    }

    /// Pending-sidecar-cleanup marker path for a slot.
    ///
    /// Derived from a bounded hash of the state file basename so long ROM
    /// stems keep the marker filename under the filesystem component limit.
    #[must_use]
    pub fn cleanup_marker_path(&self, slot: u8) -> PathBuf {
        let state = self.state_path(slot);
        let hash = marker_path_hash(&state);
        let parent = state.parent().unwrap_or_else(|| Path::new("."));
        parent.join(format!(".unko-slot-{hash:016x}.cleanup"))
    }

    /// Cleanup marker path for an explicit state basename identity hash.
    ///
    /// Lets the delete path also check the raw caller spelling identity after
    /// a partial delete removed the state, so a marker left behind under its
    /// canonical creation path is still found and retired.
    fn cleanup_marker_path_for_identity(&self, slot: u8, identity: u64) -> PathBuf {
        let state = self.state_path(slot);
        let parent = state.parent().unwrap_or_else(|| Path::new("."));
        parent.join(format!(".unko-slot-{identity:016x}.cleanup"))
    }

    /// Candidate cleanup marker paths for a slot, covering the current path,
    /// the raw caller-spelling basename, the folded fallback and the canonical
    /// existing-state basename. Reconciliation uses these so a marker left
    /// under its canonical creation path is still found after the state
    /// disappears, while ownership checks keep case-distinct slots apart.
    fn cleanup_marker_candidates(&self, slot: u8) -> Vec<PathBuf> {
        let state = self.state_path(slot);
        let mut candidates = vec![self.cleanup_marker_path(slot)];
        for identity in [raw_basename_hash(&state), path_name_hash(&state)] {
            let path = self.cleanup_marker_path_for_identity(slot, identity);
            if !candidates.contains(&path) {
                candidates.push(path);
            }
        }
        if let Some(identity) = canonical_state_identity_hash(&state) {
            let path = self.cleanup_marker_path_for_identity(slot, identity);
            if !candidates.contains(&path) {
                candidates.push(path);
            }
        }
        candidates
    }

    /// Alternate cleanup-marker candidates derived from the stable raw and
    /// folded caller-spelling basename identities.
    ///
    /// The canonical existing-state identity is excluded because a
    /// case-changing publish rename can change it; only paths that remain in
    /// the candidate list after publication are safe alternate installs.
    fn cleanup_marker_alternate_candidates(&self, slot: u8) -> Vec<PathBuf> {
        let primary = self.cleanup_marker_path(slot);
        let state = self.state_path(slot);
        let stable = [
            self.cleanup_marker_path_for_identity(slot, raw_basename_hash(&state)),
            self.cleanup_marker_path_for_identity(slot, path_name_hash(&state)),
        ];
        let mut alternates = Vec::new();
        for candidate in self.cleanup_marker_candidates(slot) {
            if candidate != primary
                && stable.contains(&candidate)
                && !alternates.contains(&candidate)
            {
                alternates.push(candidate);
            }
        }
        alternates
    }

    /// Whether the primary marker path is occupied by an untrusted entry that
    /// cannot be unlinked while the live state is still a readable legacy
    /// checkpoint.
    fn untrusted_marker_unremovable_over_legacy_state(&self, slot: u8, marker: &Path) -> bool {
        let state_path = self.state_path(slot);
        let mut live = [0u8; CLEANUP_MARKER_MAGIC_LEN];
        match open_state_regular_file(&state_path) {
            Ok(Some(mut file)) => {
                if file.read_exact(&mut live).is_err() {
                    return false;
                }
            }
            Ok(None) | Err(_) => return false,
        }
        if &live[..] == CURRENT_STATE_MAGIC {
            return false;
        }
        let Ok(metadata) = fs::symlink_metadata(marker) else {
            return false;
        };
        if marker_metadata_trusted(marker, &metadata) {
            return false;
        }
        marker_entry_unremovable(marker, &metadata)
    }

    /// Bounded retirement tombstone path beside the cleanup marker.
    ///
    /// Reconciliation renames a trusted marker here before unlinking it so an
    /// interrupted retirement leaves durable state across a restart. When the
    /// primary name is occupied by an untrusted entry, retirement uses the
    /// next bounded alternate name instead of touching that entry.
    #[cfg(test)]
    fn cleanup_retirement_tombstone_path_attempt(&self, slot: u8, attempt: u32) -> PathBuf {
        retirement_tombstone_path_for_marker(&self.cleanup_marker_path(slot), attempt)
    }

    /// Primary retirement tombstone path for `slot` (used by tests).
    #[cfg(test)]
    fn cleanup_retirement_tombstone_path(&self, slot: u8) -> PathBuf {
        self.cleanup_retirement_tombstone_path_attempt(slot, 0)
    }

    /// Whether a trusted retirement tombstone exists for `slot`.
    #[must_use]
    #[allow(dead_code)]
    pub fn has_retirement_tombstone(&self, slot: u8) -> bool {
        retirement_tombstone_candidates_for_marker(&self.cleanup_marker_path(slot))
            .into_iter()
            .any(|tombstone| marker_entry_trusted(&tombstone).unwrap_or(false))
    }

    /// Whether a trusted pending-sidecar-cleanup marker exists for `slot`.
    ///
    /// Untrusted entries (symlinks, non-files, or on Unix files with a
    /// different owner or group/other permission bits) are ignored.
    #[must_use]
    pub fn has_cleanup_marker(&self, slot: u8) -> bool {
        let primary = self.cleanup_marker_path(slot);
        if marker_entry_trusted(&primary).unwrap_or(false) {
            return true;
        }
        // Only a blocked primary path can carry an owned alternate marker.
        // When the primary is absent, a marker left at another spelling is
        // found by reconciliation's candidate scan, not reported here.
        if fs::symlink_metadata(&primary).is_err() {
            return false;
        }
        for candidate in self.cleanup_marker_alternate_candidates(slot) {
            if marker_entry_trusted(&candidate).unwrap_or(false)
                && matches!(
                    self.read_cleanup_entry(&candidate),
                    Ok(CleanupEntryState::Parsed(parsed))
                        if self.cleanup_marker_owned_by_slot(slot, &parsed)
                )
            {
                return true;
            }
        }
        false
    }

    /// Whether any cleanup marker or retirement tombstone candidate for `slot`
    /// may need reconciliation.
    ///
    /// Mirrors reconciliation's candidate and ownership rules so the startup
    /// prefilter does not skip a marker or tombstone stored under the raw
    /// caller-spelling or canonical basename identity after a mixed-case state
    /// disappeared. Untrusted or other-spelling entries are ignored so the
    /// no-work fast path stays cheap and takes no writer lock or directory
    /// sync.
    #[must_use]
    #[allow(dead_code)]
    pub(crate) fn has_pending_cleanup_work(&self, slot: u8) -> bool {
        let snapshot = DirectoryEntrySnapshot::scan(&self.directory);
        self.has_pending_cleanup_work_with_snapshot(slot, &snapshot)
    }

    /// Startup prefilter flags for every slot using one shared directory
    /// snapshot, so the directory is listed once across all slots and alternate
    /// marker identities.
    #[must_use]
    pub(crate) fn pending_cleanup_work_flags(&self) -> [bool; SLOT_COUNT as usize] {
        let snapshot = DirectoryEntrySnapshot::scan(&self.directory);
        std::array::from_fn(|slot| {
            self.has_pending_cleanup_work_with_snapshot(slot as u8, &snapshot)
        })
    }

    fn has_pending_cleanup_work_with_snapshot(
        &self,
        slot: u8,
        snapshot: &DirectoryEntrySnapshot,
    ) -> bool {
        if self.has_cleanup_marker(slot) {
            return true;
        }
        let primary_marker = self.cleanup_marker_path(slot);
        if retirement_tombstone_candidates_for_marker_with_snapshot(&primary_marker, Some(snapshot))
            .into_iter()
            .any(|tombstone| marker_entry_trusted(&tombstone).unwrap_or(false))
        {
            return true;
        }
        for candidate in self.cleanup_marker_candidates(slot) {
            if candidate == primary_marker {
                continue;
            }
            if marker_entry_trusted(&candidate).unwrap_or(false)
                && matches!(
                    self.read_cleanup_entry(&candidate),
                    Ok(CleanupEntryState::Parsed(parsed))
                        if self.cleanup_marker_owned_by_slot(slot, &parsed)
                )
            {
                return true;
            }
            for tombstone in
                retirement_tombstone_candidates_for_marker_with_snapshot(&candidate, Some(snapshot))
            {
                if !marker_entry_trusted(&tombstone).unwrap_or(false) {
                    continue;
                }
                if self
                    .cleanup_entry_owned_by_slot(slot, &tombstone)
                    .unwrap_or(false)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Exclusively creates a new cleanup-marker, tombstone or staging file
    /// with owner-only write authority.
    ///
    /// On Unix the new file is created `0o600`; on macOS it is created via
    /// `openx_np` with mode `0o600` and an empty non-inheriting ACL
    /// (`ACL_FLAG_NO_INHERIT`) so parent inheritable ACL entries are never
    /// applied at open time. On Windows it is created with a protected DACL
    /// granting access only to the current user SID so no other principal can
    /// modify a marker record it does not own.
    ///
    /// On Unix the creation mode is subject to the process umask: under a
    /// umask such as `0477` or `0577` the new file lands `0o200`, which the
    /// owner read/write trust check would reject. The owner read+write bits
    /// are therefore restored as `0o600` through the open handle before the
    /// handle is returned (never a mutable path, and no group/other bits are
    /// added).
    pub(crate) fn create_marker_file_new(path: &Path) -> io::Result<fs::File> {
        let file = create_restricted_new(path)?;
        restore_restricted_owner_access(&file)?;
        Ok(file)
    }

    /// Temporary path used to stage a cleanup marker before installing it.
    fn cleanup_marker_temp_path(&self, slot: u8, attempt: u32) -> PathBuf {
        let state = self.state_path(slot);
        let hash = marker_path_hash(&state);
        let parent = state.parent().unwrap_or_else(|| Path::new("."));
        parent.join(format!(".unko-slot-{hash:016x}.cleanup.tmp{attempt}"))
    }

    /// Writes the pending-cleanup marker with the published checkpoint magic,
    /// the recorded published-state length and FNV-1a fingerprint (kept in the
    /// marker format) and the recorded length and fingerprint of each legacy
    /// sidecar that exists at marker creation.
    ///
    /// Reconciliation acts on the recorded magic and the recorded legacy
    /// sidecar fingerprints rather than comparing the full state generation,
    /// so a successor checkpoint that keeps the same magic follows the same
    /// cleanup path.
    ///
    /// The marker contents are staged in an exclusive temporary file in the
    /// same directory, written and synced, and only then installed at the final
    /// marker path with a hard link, which atomically refuses to overwrite an
    /// existing entry (including a symlink or dangling symlink). A marker path
    /// therefore never exposes a partial or zero-byte marker, and an existing
    /// entry is never opened, followed, or truncated. On Unix the staged file is
    /// created owner-only (`0o600`), and the parent directory is synced where
    /// supported after installation.
    ///
    /// On filesystems without hard links the install falls back to creating the
    /// final path directly with `create_new(true)` (still refusing an existing
    /// file or symlink and never truncating or following). That fallback can
    /// expose a partial trusted marker if the process crashes mid-write; the
    /// incomplete-marker reconciliation path handles that malformed marker.
    ///
    /// # Errors
    ///
    /// Returns `AlreadyExists` with a pending-cleanup diagnostic when the
    /// marker path already exists, and any other filesystem error when the
    /// marker cannot be staged, written, synced or installed. Temporary files
    /// created here are removed on both success and failure, and an installed
    /// marker is removed if the final directory sync fails.
    #[cfg(test)]
    pub fn write_cleanup_marker(
        &self,
        slot: u8,
        magic: &[u8],
        published_state: &[u8],
    ) -> io::Result<()> {
        self.write_cleanup_marker_path(slot, magic, published_state)
            .map(|_| ())
    }

    /// Writes the pending-cleanup marker and returns the path it was installed
    /// at. Normally this is the primary marker path; when the primary path is
    /// an unremovable untrusted entry over readable legacy state, the marker is
    /// installed at a free owned alternate candidate path instead.
    pub(crate) fn write_cleanup_marker_path(
        &self,
        slot: u8,
        magic: &[u8],
        published_state: &[u8],
    ) -> io::Result<PathBuf> {
        self.write_cleanup_marker_with_installer(slot, magic, published_state, |temp, path| {
            fs::hard_link(temp, path)
        })
    }

    /// Staging implementation with an injectable hard-link step so tests can
    /// exercise the direct-create fallback used on filesystems without links.
    fn write_cleanup_marker_with_installer<F>(
        &self,
        slot: u8,
        magic: &[u8],
        published_state: &[u8],
        mut hard_link: F,
    ) -> io::Result<PathBuf>
    where
        F: FnMut(&Path, &Path) -> io::Result<()>,
    {
        let primary = self.cleanup_marker_path(slot);
        let thumb = sidecar_fingerprint(&self.thumb_path(slot))?;
        let meta = sidecar_fingerprint(&self.meta_path(slot))?;
        let (state_identity, folded_identity) = marker_state_identity_hash(&self.state_path(slot));
        let published_state = state_bytes_fingerprint(published_state);
        let payload = encode_cleanup_marker(
            magic,
            state_identity,
            folded_identity,
            published_state,
            thumb,
            meta,
        );
        let path =
            match self.install_cleanup_marker_verified(slot, &primary, &payload, &mut hard_link) {
                Ok(()) => primary,
                Err(err)
                    if err.kind() == io::ErrorKind::AlreadyExists
                        && self.untrusted_marker_unremovable_over_legacy_state(slot, &primary) =>
                {
                    let mut installed = None;
                    for candidate in self.cleanup_marker_alternate_candidates(slot) {
                        match self.install_cleanup_marker_verified(
                            slot,
                            &candidate,
                            &payload,
                            &mut hard_link,
                        ) {
                            Ok(()) => {
                                installed = Some(candidate);
                                break;
                            }
                            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                            Err(err) => return Err(err),
                        }
                    }
                    match installed {
                        Some(candidate) => candidate,
                        None => return Err(err),
                    }
                }
                Err(err) => return Err(err),
            };
        if let Err(err) = sync_parent_dir(&path) {
            let _ = fs::remove_file(&path);
            return Err(err);
        }
        Ok(path)
    }

    /// Installs and verifies a trusted marker at one target path.
    fn install_cleanup_marker_verified<F>(
        &self,
        slot: u8,
        path: &Path,
        payload: &[u8],
        hard_link: &mut F,
    ) -> io::Result<()>
    where
        F: FnMut(&Path, &Path) -> io::Result<()>,
    {
        self.install_cleanup_marker_payload(slot, path, payload, hard_link)?;
        let trusted = match marker_entry_trusted(path) {
            Ok(trusted) => trusted,
            Err(err) => {
                let _ = fs::remove_file(path);
                return Err(err);
            }
        };
        if !trusted {
            let _ = fs::remove_file(path);
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "pending cleanup marker is not trusted after install: {}",
                    path.display()
                ),
            ));
        }
        Ok(())
    }

    /// Stages `payload` in an exclusive owner-only temp file and installs it at
    /// `path` with the supplied hard-link step, falling back to exclusive
    /// direct create when hard links are unavailable. Does not sync the parent
    /// directory; callers decide how a sync failure is handled.
    fn install_cleanup_marker_payload<F>(
        &self,
        slot: u8,
        path: &Path,
        payload: &[u8],
        hard_link: &mut F,
    ) -> io::Result<()>
    where
        F: FnMut(&Path, &Path) -> io::Result<()>,
    {
        let mut staged: Option<(PathBuf, fs::File)> = None;
        for attempt in 0..64u32 {
            let candidate = self.cleanup_marker_temp_path(slot, attempt);
            match Self::create_marker_file_new(&candidate) {
                Ok(file) => {
                    staged = Some((candidate, file));
                    break;
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err),
            }
        }
        let Some((temp_path, mut file)) = staged else {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "could not stage pending cleanup marker temp for {}",
                    path.display()
                ),
            ));
        };
        let write_result = file.write_all(payload).and_then(|()| file.sync_all());
        drop(file);
        if let Err(err) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(err);
        }
        let link_result = hard_link(&temp_path, path);
        let _ = fs::remove_file(&temp_path);
        match link_result {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("pending cleanup marker already exists: {}", path.display()),
                ));
            }
            Err(_) => self.install_cleanup_marker_direct(path, payload)?,
        }
        Ok(())
    }

    /// Restores a marker that was unlinked before its final directory sync
    /// failed so a later reconciliation retries retirement. An entry already
    /// present is left alone.
    fn restore_cleanup_marker(&self, slot: u8, path: &Path, payload: &[u8]) -> io::Result<()> {
        let mut hard_link = |temp: &Path, target: &Path| fs::hard_link(temp, target);
        match self.install_cleanup_marker_payload(slot, path, payload, &mut hard_link) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// Installs the marker directly with exclusive create when hard links are
    /// unavailable. Refuses any existing entry and removes a partial marker on
    /// a write failure.
    fn install_cleanup_marker_direct(&self, path: &Path, payload: &[u8]) -> io::Result<()> {
        let mut file = match Self::create_marker_file_new(path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("pending cleanup marker already exists: {}", path.display()),
                ));
            }
            Err(err) => return Err(err),
        };
        if let Err(err) = file.write_all(payload).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(path);
            return Err(err);
        }
        Ok(())
    }

    /// Reads a trusted, well-formed cleanup marker for `slot`.
    ///
    /// Marker authority is decided from metadata before the marker contents
    /// are opened, so another principal's owner-only marker cannot make a
    /// metadata check appear trusted or surface a read error. Untrusted
    /// entries and malformed/short markers return `None`.
    fn trusted_cleanup_marker(&self, slot: u8) -> Option<TrustedCleanupMarker> {
        for path in self.cleanup_marker_candidates(slot) {
            let Some(trusted) = self.trusted_cleanup_marker_at(&path) else {
                continue;
            };
            if self.cleanup_marker_owned_by_slot(slot, &trusted.marker) {
                return Some(trusted);
            }
        }
        None
    }

    /// Reads a trusted, well-formed cleanup marker from one explicit path.
    fn trusted_cleanup_marker_at(&self, path: &Path) -> Option<TrustedCleanupMarker> {
        if !marker_entry_trusted(path).ok()? {
            return None;
        }
        let file = open_regular_file(path).ok().flatten()?;
        let metadata = file.metadata().ok()?;
        if !marker_file_trusted(path, &file, &metadata) {
            return None;
        }
        let modified = metadata.modified().ok();
        let mut limited = file.take((CLEANUP_MARKER_LEN + 1) as u64);
        let mut bytes = Vec::new();
        limited.read_to_end(&mut bytes).ok()?;
        parse_cleanup_marker(&bytes).map(|marker| TrustedCleanupMarker { marker, modified })
    }

    /// Whether a trusted, well-formed marker applies to the live state: the
    /// live checkpoint must have the current-format magic the marker recorded,
    /// or the state header cannot be read while a marker exists, so mixed
    /// legacy metadata must not be presented.
    ///
    /// The marker keeps authority over the recorded legacy sidecar identities
    /// across a successor state-only save that keeps the same format magic and
    /// changes the state fingerprint: only sidecars whose current content still
    /// matches the marker-recorded legacy fingerprint and that were not
    /// modified after the marker was created are hidden, so a successor's
    /// genuinely fresh sidecars stay visible even when their bytes match the
    /// legacy fingerprint. A live state with a different (pre-publish legacy)
    /// magic does not hide the live legacy sidecars.
    fn cleanup_pending_for_live_state(&self, slot: u8) -> bool {
        let Some(trusted) = self.trusted_cleanup_marker(slot) else {
            return false;
        };
        let marker = trusted.marker;
        let state_path = self.state_path(slot);
        if canonical_state_identity_hash(&state_path).is_some()
            && !self.marker_matches_state_identity(
                &state_path,
                true,
                marker.state_identity,
                marker.folded_identity,
            )
        {
            return false;
        }
        let mut live = [0u8; CLEANUP_MARKER_MAGIC_LEN];
        match open_state_regular_file(&state_path) {
            Ok(Some(mut file)) => match file.read_exact(&mut live) {
                Ok(()) => live[..] == marker.magic[..],
                Err(_) => true,
            },
            Ok(None) => false,
            Err(_) => true,
        }
    }

    /// Whether a trusted pending-cleanup marker still hides `slot`'s legacy
    /// thumbnail. A successor-authored thumbnail that differs from the
    /// recorded legacy identity, or was written after the marker, is shown
    /// instead.
    #[must_use]
    pub fn pending_cleanup_hides_thumb(&self, slot: u8) -> bool {
        if !self.cleanup_pending_for_live_state(slot) {
            return false;
        }
        let Some(trusted) = self.trusted_cleanup_marker(slot) else {
            return false;
        };
        sidecar_matches_marker(
            &self.thumb_path(slot),
            trusted.marker.thumb,
            trusted.modified,
        )
        .unwrap_or(false)
    }

    /// Whether a trusted pending-cleanup marker still hides `slot`'s legacy
    /// metadata sidecar.
    #[must_use]
    pub fn pending_cleanup_hides_meta(&self, slot: u8) -> bool {
        if !self.cleanup_pending_for_live_state(slot) {
            return false;
        }
        let Some(trusted) = self.trusted_cleanup_marker(slot) else {
            return false;
        };
        sidecar_matches_marker(&self.meta_path(slot), trusted.marker.meta, trusted.modified)
            .unwrap_or(false)
    }

    /// Whether a trusted pending-cleanup marker hides any legacy sidecar for
    /// `slot`.
    #[must_use]
    #[allow(dead_code)]
    pub fn pending_cleanup_hides_sidecars(&self, slot: u8) -> bool {
        self.pending_cleanup_hides_thumb(slot) || self.pending_cleanup_hides_meta(slot)
    }

    /// Reconciles a pending cleanup marker, returning whether one existed.
    ///
    /// Marker authority is decided from metadata before marker contents are
    /// opened. Only a trusted marker (regular file, and on Unix owned by the
    /// current effective uid with owner read/write bits and no group/other
    /// bits) is obeyed; an untrusted entry belongs to another principal and is
    /// left untouched, returning `Ok(false)` so it cannot block saving or
    /// renaming. Exception: when an untrusted marker entry sits over a
    /// readable legacy state whose header is not the current `UNKOST25`
    /// format, an interrupted pre-publish takeover left it behind, so only
    /// the marker entry is removed (never following symlinks, never touching
    /// sidecars) and `Ok(true)` is returned. An untrusted marker over a
    /// current-format, absent or unreadable state is still left in place.
    /// When the live state header matches the magic recorded in the marker,
    /// the replacement checkpoint was published (or a successor saved a
    /// checkpoint with the same magic), and each legacy sidecar whose current
    /// content still matches its marker-recorded fingerprint and length and
    /// whose modification time is not later than the marker's is removed
    /// before the marker; a sidecar that differs (a successor's fresh metadata
    /// or thumbnail), was written after the marker even with identical bytes,
    /// or was absent at marker creation is left untouched. Reconciliation does
    /// not compare the full state generation, so a successor checkpoint with
    /// the same magic follows this same cleanup path.
    /// When the state header is readable and differs, the process stopped
    /// before publish, so the legacy state and its sidecars stay intact and
    /// only the marker is discarded. When the state is confirmed absent,
    /// sidecars still matching the marker-recorded legacy fingerprints and
    /// pre-dating the marker are removed before the marker is retired; if any
    /// sidecar survives, the marker is kept instead so stale sidecars cannot
    /// attach to a later checkpoint. A short or truncated state header (an
    /// incomplete ordinary save) defers reconciliation with the trusted marker
    /// and sidecars retained (`Ok(false)`) so the writer can rewrite the state
    /// and retry later; an I/O-unreadable state header remains an error and
    /// keeps the marker until the state can be read again.
    ///
    /// Candidate identity lookup covers the canonical existing state basename,
    /// the raw caller-spelling basename and the folded fallback, so a marker
    /// left under its canonical creation path is still found after the state
    /// disappears. Alternate candidate paths act only on trusted records whose
    /// recorded identity is owned by this slot; other-spelling entries and
    /// tombstones are left untouched.
    ///
    /// Durable retirement ordering: after sidecar removal the parent directory
    /// is synced before the marker is retired. Retirement stages the marker as
    /// a sibling `.retiring` tombstone without overwriting an existing entry,
    /// unlinks the marker, syncs the parent directory so the retirement is
    /// durable, then removes the tombstone and syncs again. A sync failure
    /// leaves the tombstone in place (or restores it) and returns an error, so
    /// the next reconciliation must clear the tombstone before any save can
    /// write fresh sidecars. A missing marker and tombstone returns `Ok(false)`
    /// without opening or syncing the parent directory, so ordinary saves and
    /// renames still work in write+execute-only directories with no pending
    /// cleanup history. On platforms without directory sync (Windows), or
    /// when opening the parent directory for sync fails with a permission
    /// error (for example a write+execute-only directory), reconciliation
    /// treats directory sync as unavailable: it leaves the marker, tombstones,
    /// pending records and legacy sidecars untouched and returns `Ok(false)`
    /// so saves, renames and cleanup can proceed without unsafe deletion; the
    /// retained marker keeps hiding matching legacy sidecars and other sync
    /// failures still block. On platforms without directory sync (Windows),
    /// reconciliation leaves the marker, tombstones and legacy sidecars
    /// untouched and returns `Ok(false)` so saves and renames proceed without
    /// deletion; the retained marker keeps hiding matching legacy sidecars.
    ///
    /// A malformed marker (older eight-byte or otherwise incomplete markers)
    /// is never allowed to delete sidecars. If the live state header is
    /// readable legacy format, or the state is absent, only the marker is
    /// discarded without touching sidecars. If the live state header is
    /// current-format, a malformed marker is ignored (`Ok(false)`, marker and
    /// sidecars untouched) regardless of any backup sibling names, so ordinary
    /// saves and shutdown still proceed and no marker retirement is attempted
    /// from a name-only backup check; if the header is unreadable the marker
    /// is kept for a later retry.
    ///
    /// # Errors
    ///
    /// Returns any filesystem error other than "not found", including
    /// I/O-unreadable state headers and a non-permission directory sync failure
    /// while retiring the marker; the marker is left in place or recreated so
    /// reconciliation can retry. A short/truncated state header, a permission
    /// failure opening the parent directory for sync, and exhausted retirement
    /// names defer with `Ok(false)` instead, as documented above.
    pub fn reconcile_cleanup_marker(&self, slot: u8) -> io::Result<bool> {
        self.reconcile_cleanup_marker_with_sync_and_open_and_ownership(
            slot,
            sync_parent_dir,
            open_regular_file,
            cleanup_marker_ownership_verifiable(),
            directory_sync_supported(),
        )
    }

    /// Reconciliation implementation with an injectable parent-directory sync
    /// step so tests can exercise a failed final marker-removal sync.
    #[cfg(test)]
    fn reconcile_cleanup_marker_with_sync<F>(&self, slot: u8, sync: F) -> io::Result<bool>
    where
        F: Fn(&Path) -> io::Result<()>,
    {
        self.reconcile_cleanup_marker_with_sync_and_open(slot, sync, open_regular_file)
    }

    /// Reconciliation implementation with injectable parent-directory sync and
    /// marker open steps so tests can exercise sync failures and an unreadable
    /// marker without changing the marker's on-disk ownership.
    #[cfg(test)]
    fn reconcile_cleanup_marker_with_sync_and_open<F, O>(
        &self,
        slot: u8,
        sync: F,
        open_marker: O,
    ) -> io::Result<bool>
    where
        F: Fn(&Path) -> io::Result<()>,
        O: FnMut(&Path) -> io::Result<Option<fs::File>>,
    {
        self.reconcile_cleanup_marker_with_sync_and_open_and_ownership(
            slot,
            sync,
            open_marker,
            cleanup_marker_ownership_verifiable(),
            // The injectable sync closure models a platform whose directory
            // sync actually flushes the parent entry.
            true,
        )
    }

    /// Reconciliation implementation with injectable marker ownership
    /// classification so tests can exercise platforms where metadata cannot
    /// verify ownership (for example Windows) on any host.
    ///
    /// A directory sync that fails with a permission error (for example an
    /// unreadable write+execute-only parent directory) is treated like an
    /// unavailable directory sync: pending records and tombstones are retained
    /// and reconciliation defers without error. Other sync failures still
    /// block and return their error.
    fn reconcile_cleanup_marker_with_sync_and_open_and_ownership<F, O>(
        &self,
        slot: u8,
        sync: F,
        open_marker: O,
        ownership_verifiable: bool,
        dir_sync_supported: bool,
    ) -> io::Result<bool>
    where
        F: Fn(&Path) -> io::Result<()>,
        O: FnMut(&Path) -> io::Result<Option<fs::File>>,
    {
        let deferrable_sync = |path: &Path| sync(path).map_err(wrap_directory_sync_error);
        match self.reconcile_cleanup_marker_with_sync_and_open_and_ownership_inner(
            slot,
            deferrable_sync,
            open_marker,
            ownership_verifiable,
            dir_sync_supported,
        ) {
            Err(err)
                if is_deferred_directory_sync_error(&err)
                    || is_deferred_cleanup_entry_error(&err) =>
            {
                Ok(false)
            }
            result => result,
        }
    }

    fn reconcile_cleanup_marker_with_sync_and_open_and_ownership_inner<F, O>(
        &self,
        slot: u8,
        sync: F,
        mut open_marker: O,
        ownership_verifiable: bool,
        dir_sync_supported: bool,
    ) -> io::Result<bool>
    where
        F: Fn(&Path) -> io::Result<()>,
        O: FnMut(&Path) -> io::Result<Option<fs::File>>,
    {
        if !dir_sync_supported {
            // Directory entries cannot be made durable here, so removing
            // sidecars or retiring a published marker could be undone by power
            // loss while the replacement checkpoint stays published. Leave a
            // published marker, tombstones and sidecars untouched (the marker
            // keeps hiding matching legacy sidecars), but confirm and discard a
            // pre-publication marker over a legacy or absent state so a process
            // that stopped after marker installation does not leave takeover
            // permanently stuck.
            return self.discard_prepublication_marker_without_dir_sync(
                slot,
                &mut open_marker,
                ownership_verifiable,
            );
        }
        let primary_marker = self.cleanup_marker_path(slot);
        let candidates = self.cleanup_marker_candidates(slot);
        // A trusted tombstone proves a previous retirement of one of this
        // slot's markers was not yet confirmed durable. Sync it, remove it and
        // sync again before any save can proceed; a failure keeps the tombstone
        // and blocks the save. Untrusted or other-spelling tombstone entries
        // are ignored and left untouched, and a trusted owned tombstone at any
        // bounded alternate name or candidate identity is cleared. A trusted
        // but unparseable tombstone at the slot's primary marker path keeps
        // the legacy clearing behavior.
        for candidate in &candidates {
            for tombstone in retirement_tombstone_candidates_for_marker(candidate) {
                if !marker_entry_trusted_for_reconcile_platform(&tombstone, ownership_verifiable)? {
                    continue;
                }
                let owned = self.cleanup_entry_owned_by_slot_for_reconcile_platform(
                    slot,
                    &tombstone,
                    ownership_verifiable,
                )?;
                let legacy_primary_malformed = *candidate == primary_marker
                    && matches!(
                        self.read_cleanup_entry_for_reconcile_platform(
                            &tombstone,
                            ownership_verifiable
                        )?,
                        CleanupEntryState::Malformed
                    );
                if owned || legacy_primary_malformed {
                    self.clear_retirement_tombstone(slot, &tombstone, &sync)?;
                }
            }
        }
        let mut reconciled = false;
        for marker in candidates {
            if marker != primary_marker {
                // Alternate candidate identities only act on a trusted marker
                // owned by this slot; other-spelling or malformed entries stay
                // untouched.
                match self
                    .read_cleanup_entry_for_reconcile_platform(&marker, ownership_verifiable)?
                {
                    CleanupEntryState::Parsed(parsed)
                        if self.cleanup_marker_owned_by_slot(slot, &parsed) => {}
                    _ => continue,
                }
            }
            if self.reconcile_cleanup_marker_at(
                slot,
                &marker,
                &sync,
                &mut open_marker,
                ownership_verifiable,
            )? {
                reconciled = true;
            }
        }
        Ok(reconciled)
    }

    /// Reconciles one explicit cleanup marker path for `slot`.
    fn reconcile_cleanup_marker_at<F, O>(
        &self,
        slot: u8,
        marker: &Path,
        sync: &F,
        open_marker: &mut O,
        ownership_verifiable: bool,
    ) -> io::Result<bool>
    where
        F: Fn(&Path) -> io::Result<()>,
        O: FnMut(&Path) -> io::Result<Option<fs::File>>,
    {
        // Decide authority from metadata before opening or reading any
        // contents: a foreign owner-only marker must not surface a read
        // error and block save/rename. Where ownership cannot be verified
        // (non-Unix), an unreadable or indeterminate entry is ignored and left
        // untouched rather than treated as an error.
        match marker_entry_trusted(marker) {
            Ok(true) => {}
            Ok(false) => {
                return self.discard_untrusted_marker_over_legacy_state(slot, marker, sync);
            }
            Err(_) if !ownership_verifiable => return Ok(false),
            Err(err) => return Err(err),
        }
        let file = match open_marker(marker) {
            Ok(Some(file)) => file,
            Ok(None) => return Ok(false),
            Err(err) => {
                if !ownership_verifiable {
                    // The regular entry may belong to another principal and
                    // is unreadable; ignore it without deleting or hiding the
                    // marker so save, rename and shutdown still proceed.
                    return Ok(false);
                }
                if err.kind() == io::ErrorKind::PermissionDenied
                    && !marker_entry_trusted(marker).unwrap_or(false)
                {
                    // The entry changed or became untrusted between the
                    // metadata check and the open; ignore it unless it is a
                    // stale takeover marker over a legacy state.
                    return self.discard_untrusted_marker_over_legacy_state(slot, marker, sync);
                }
                return Err(err);
            }
        };
        let metadata = match file.metadata() {
            Ok(metadata) => metadata,
            Err(_) if !ownership_verifiable => return Ok(false),
            Err(err) => return Err(err),
        };
        if !marker_file_trusted(marker, &file, &metadata) {
            // Untrusted entries (another principal's symlink, directory,
            // foreign-owned or permissive file) are not ours to obey; only a
            // stale marker over a legible pre-publish state is retired.
            return self.discard_untrusted_marker_over_legacy_state(slot, marker, sync);
        }
        let marker_modified = metadata.modified().ok();
        let mut limited = file.take((CLEANUP_MARKER_LEN + 1) as u64);
        let mut bytes = Vec::new();
        if let Err(err) = limited.read_to_end(&mut bytes) {
            if !ownership_verifiable {
                return Ok(false);
            }
            return Err(err);
        }
        let Some(parsed) = parse_cleanup_marker(&bytes) else {
            return self.reconcile_incomplete_marker(slot, marker, sync);
        };
        let state_path = self.state_path(slot);
        let mut live = [0u8; CLEANUP_MARKER_MAGIC_LEN];
        // Published: the live state header carries the magic recorded in the
        // marker, so the marker's legacy sidecars may be cleaned. PrePublish:
        // the marker was written before publication and the legacy state is
        // still live; discard only the marker. Absent: the state is gone, so
        // matching legacy sidecars must be removed and the marker retired only
        // when no surviving sidecars remain to attach to a later checkpoint.
        // A successor checkpoint with the same magic also classifies as
        // Published, so only sidecars that still match the marker-recorded
        // legacy fingerprints are removed and the marker is retired.
        enum Publication {
            PrePublish,
            Absent,
            Published,
        }
        let publication = match open_state_regular_file(&state_path)? {
            Some(mut file) => {
                // A marker is only obeyed for the state identity it recorded.
                // On a case-sensitive filesystem the canonical basename must
                // match before sidecars are removed or the marker retired; a
                // mismatch leaves the marker and sidecars untouched, except a
                // pre-publication casing marker on a case-insensitive
                // filesystem whose alias resolves to the same state file.
                if !self.marker_matches_state_identity(
                    &state_path,
                    true,
                    parsed.state_identity,
                    parsed.folded_identity,
                ) {
                    return Ok(false);
                }
                match file.read_exact(&mut live) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => {
                        // A short/truncated state is an interrupted ordinary save,
                        // not an unreadable cleanup obligation: keep the trusted
                        // marker and sidecars intact and defer so the writer can
                        // rewrite and repair the state.
                        return Ok(false);
                    }
                    Err(err) => return Err(err),
                }
                if live[..] != parsed.magic[..] {
                    Publication::PrePublish
                } else {
                    Publication::Published
                }
            }
            None => {
                // A missing state retires the marker only when the caller's
                // raw spelling matches a raw recorded identity, or its folded
                // spelling matches a marker that recorded a folded identity
                // on a case-insensitive filesystem. A differently-cased
                // missing alias cannot consume another slot's marker.
                if !self.marker_matches_state_identity(
                    &state_path,
                    false,
                    parsed.state_identity,
                    parsed.folded_identity,
                ) {
                    return Ok(false);
                }
                Publication::Absent
            }
        };
        if !matches!(publication, Publication::PrePublish) {
            // Sync the publish rename before unlinking legacy sidecars. If the
            // rename itself is not durable, a crash must not persist sidecar
            // removals without it; keep the marker on failure so a later
            // reconciliation retries.
            sync(marker)?;
            for (sidecar, recorded) in [
                (self.thumb_path(slot), parsed.thumb),
                (self.meta_path(slot), parsed.meta),
            ] {
                if !sidecar_matches_marker(&sidecar, recorded, marker_modified)? {
                    // The sidecar was absent at marker creation or a successor
                    // wrote its own metadata/thumbnail (even with identical
                    // bytes, which the newer modification time reveals); leave
                    // it untouched.
                    continue;
                }
                match fs::remove_file(&sidecar) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(wrap_cleanup_entry_error(err)),
                }
            }
            // Make the sidecar removals durable before retiring the marker.
            // If this fails the marker stays so a later reconciliation retries
            // and no fresh save writes sidecars a restored marker could delete.
            sync(marker)?;
        }
        if matches!(publication, Publication::Absent) {
            // An absent state must not retire its marker while any sidecar
            // survives (for example an unmatched or successor-written file),
            // otherwise a later checkpoint could inherit stale sidecars.
            for sidecar in [self.thumb_path(slot), self.meta_path(slot)] {
                match fs::symlink_metadata(&sidecar) {
                    Ok(_) => return Ok(false),
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
            }
        }
        // Retire the marker durably through its tombstone before callers
        // proceed to fresh saves. If every fixed tombstone and pending-record
        // name is occupied by untrusted entries, defer like an unavailable
        // directory sync so saves/renames can proceed while the trusted marker
        // remains for a later reconciliation retry.
        match self.retire_cleanup_marker(slot, marker, sync) {
            Ok(()) => Ok(true),
            Err(err) if is_retirement_namespace_exhausted(&err) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Discards only a confirmed pre-publication cleanup marker when the
    /// platform cannot sync directory entries.
    ///
    /// A trusted marker is confirmed pre-publication when the live state is
    /// readable and its header differs from the marker's recorded published
    /// magic (the legacy or older-format state was never replaced), or when the
    /// state is absent, its identity matches the marker's recorded state
    /// identity, and no sidecar survives. A current-format state (`UNKOST25`)
    /// keeps the marker, because a successor state-only save still relies on
    /// the marker to hide the recorded legacy sidecars. A malformed marker
    /// over a legacy or absent state is likewise removed, but never over a
    /// current-format state.
    ///
    /// Only the marker entry is removed; the legacy state, sidecars and any
    /// tombstones are left untouched. Returns whether a marker was removed.
    fn discard_prepublication_marker_without_dir_sync<O>(
        &self,
        slot: u8,
        open_marker: &mut O,
        ownership_verifiable: bool,
    ) -> io::Result<bool>
    where
        O: FnMut(&Path) -> io::Result<Option<fs::File>>,
    {
        let primary = self.cleanup_marker_path(slot);
        let state_path = self.state_path(slot);
        let mut reconciled = false;
        for marker in self.cleanup_marker_candidates(slot) {
            let is_primary = marker == primary;
            let untrusted =
                match marker_entry_trusted_for_reconcile_platform(&marker, ownership_verifiable) {
                    Ok(true) => false,
                    Ok(false) => true,
                    Err(_) if !ownership_verifiable => true,
                    Err(err) => return Err(err),
                };
            if untrusted {
                // Only the primary marker may be removed on legacy-state
                // evidence. An untrusted alternate or folded candidate can
                // name another case-distinct slot's canonical marker, so it
                // must be left untouched like the synchronized path does.
                if is_primary {
                    // On a platform without directory sync a pre-publication
                    // marker owned by a predecessor account cannot be retired
                    // by the normal path, so still discard only the marker
                    // entry when the live state is readable legacy format.
                    // Current-format, unreadable and absent states keep it.
                    if self.remove_untrusted_marker_over_legacy_state(slot, &marker)? {
                        reconciled = true;
                    }
                }
                continue;
            }
            let file = match open_marker(&marker) {
                Ok(Some(file)) => file,
                Ok(None) => continue,
                Err(_) if !ownership_verifiable => {
                    if is_primary
                        && self.remove_untrusted_marker_over_legacy_state(slot, &marker)?
                    {
                        reconciled = true;
                    }
                    continue;
                }
                Err(err) => {
                    if is_primary
                        && err.kind() == io::ErrorKind::PermissionDenied
                        && !marker_entry_trusted(&marker).unwrap_or(false)
                    {
                        if self.remove_untrusted_marker_over_legacy_state(slot, &marker)? {
                            reconciled = true;
                        }
                        continue;
                    }
                    return Err(err);
                }
            };
            let metadata = match file.metadata() {
                Ok(metadata) => metadata,
                Err(_) if !ownership_verifiable => {
                    if is_primary
                        && self.remove_untrusted_marker_over_legacy_state(slot, &marker)?
                    {
                        reconciled = true;
                    }
                    continue;
                }
                Err(err) => return Err(err),
            };
            if !marker_file_trusted(&marker, &file, &metadata) {
                if is_primary && self.remove_untrusted_marker_over_legacy_state(slot, &marker)? {
                    reconciled = true;
                }
                continue;
            }
            let mut limited = file.take((CLEANUP_MARKER_LEN + 1) as u64);
            let mut bytes = Vec::new();
            if let Err(err) = limited.read_to_end(&mut bytes) {
                if !ownership_verifiable {
                    continue;
                }
                return Err(err);
            }
            let parsed = parse_cleanup_marker(&bytes);
            if parsed.is_none() {
                if marker != primary {
                    continue;
                }
                let prepublication = match open_state_regular_file(&state_path)? {
                    Some(mut state) => {
                        let mut live = [0u8; CLEANUP_MARKER_MAGIC_LEN];
                        match state.read_exact(&mut live) {
                            Ok(()) => {}
                            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => continue,
                            Err(err) => return Err(err),
                        }
                        &live[..] != CURRENT_STATE_MAGIC
                    }
                    None => true,
                };
                if prepublication {
                    match fs::remove_file(&marker) {
                        Ok(()) => reconciled = true,
                        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                        Err(err) => return Err(wrap_cleanup_entry_error(err)),
                    }
                }
                continue;
            }
            let parsed = parsed.expect("parsed marker checked above");
            if marker != primary && !self.cleanup_marker_owned_by_slot(slot, &parsed) {
                continue;
            }
            let prepublication = match open_state_regular_file(&state_path)? {
                Some(mut state) => {
                    if !self.marker_matches_state_identity(
                        &state_path,
                        true,
                        parsed.state_identity,
                        parsed.folded_identity,
                    ) {
                        continue;
                    }
                    let mut live = [0u8; CLEANUP_MARKER_MAGIC_LEN];
                    match state.read_exact(&mut live) {
                        Ok(()) => {}
                        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => continue,
                        Err(err) => return Err(err),
                    }
                    live[..] != parsed.magic[..]
                }
                None => {
                    if !self.marker_matches_state_identity(
                        &state_path,
                        false,
                        parsed.state_identity,
                        parsed.folded_identity,
                    ) {
                        continue;
                    }
                    // Without directory sync, surviving sidecars cannot be
                    // removed durably; keep the marker rather than retiring it
                    // and leaving orphan sidecars for a later checkpoint.
                    if [self.thumb_path(slot), self.meta_path(slot)]
                        .iter()
                        .any(|path| fs::symlink_metadata(path).is_ok())
                    {
                        continue;
                    }
                    true
                }
            };
            if prepublication {
                match fs::remove_file(&marker) {
                    Ok(()) => reconciled = true,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(wrap_cleanup_entry_error(err)),
                }
            }
        }
        Ok(reconciled)
    }

    /// Retires an untrusted marker entry when the live state is a readable
    /// legacy (pre-publish) checkpoint.
    ///
    /// An interrupted takeover before publication can leave a full save
    /// directory where the successor can acquire writer locks and rename
    /// metadata but cannot complete exit recovery: the successor ignores the
    /// previous owner's marker, ordinary saves refuse legacy state, and a new
    /// takeover refuses to install a marker over the existing entry. When the
    /// live state file is readable and its header is not the current published
    /// format, publication definitely did not happen for a current-format
    /// checkpoint, so removing only the untrusted marker entry (never sidecars,
    /// and never following a symlink) unblocks the successor.
    ///
    /// An untrusted entry over an absent, unreadable or current-format state
    /// is left untouched and reported as not pending. A non-regular directory
    /// entry is also left untouched. A `PermissionDenied` marker unlink (for
    /// example a read-only or sticky directory) leaves the ignored marker in
    /// place and reports not pending instead of blocking rename or save.
    fn discard_untrusted_marker_over_legacy_state<F>(
        &self,
        slot: u8,
        marker: &Path,
        sync: &F,
    ) -> io::Result<bool>
    where
        F: Fn(&Path) -> io::Result<()>,
    {
        if !self.remove_untrusted_marker_over_legacy_state(slot, marker)? {
            return Ok(false);
        }
        sync(marker)?;
        Ok(true)
    }

    /// Removes only an untrusted marker entry when the live state is a
    /// readable legacy checkpoint, without syncing the directory.
    ///
    /// Used both by the normal reconciliation path (which syncs afterwards)
    /// and by the platform-without-directory-sync path (which must not sync).
    /// Sidecars, the legacy state and directories are never touched; an
    /// absent, unreadable or current-format state keeps the marker.
    fn remove_untrusted_marker_over_legacy_state(
        &self,
        slot: u8,
        marker: &Path,
    ) -> io::Result<bool> {
        let state_path = self.state_path(slot);
        let mut live = [0u8; CLEANUP_MARKER_MAGIC_LEN];
        match open_state_regular_file(&state_path) {
            Ok(Some(mut file)) => {
                if file.read_exact(&mut live).is_err() {
                    return Ok(false);
                }
            }
            Ok(None) | Err(_) => return Ok(false),
        }
        if &live[..] == CURRENT_STATE_MAGIC {
            return Ok(false);
        }
        let metadata = match fs::symlink_metadata(marker) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(err),
        };
        if metadata.file_type().is_dir() {
            return Ok(false);
        }
        match fs::remove_file(marker) {
            Ok(()) => Ok(true),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) =>
            {
                Ok(false)
            }
            Err(err) => Err(err),
        }
    }

    /// Restores a tombstone unlinked before a failed directory sync and
    /// returns the sync error (or a combined error when recreation fails).
    fn restore_failed_tombstone_sync(
        &self,
        slot: u8,
        tombstone: &Path,
        bytes: &[u8],
        sync_err: io::Error,
    ) -> io::Error {
        match self.restore_cleanup_marker(slot, tombstone, bytes) {
            Ok(()) => sync_err,
            Err(restore_err) => io::Error::new(
                sync_err.kind(),
                format!(
                    "directory sync after tombstone removal failed ({sync_err}) and tombstone recreation failed ({restore_err})"
                ),
            ),
        }
    }

    /// Completes a prior marker retirement recorded by a trusted tombstone.
    ///
    /// Syncs the parent directory first so the earlier marker-to-tombstone
    /// retirement is durable, removes the tombstone and syncs again. A sync
    /// failure keeps the tombstone (restoring it after removal) and returns an
    /// error so no save proceeds until retirement is durable.
    fn clear_retirement_tombstone<F>(&self, slot: u8, tombstone: &Path, sync: &F) -> io::Result<()>
    where
        F: Fn(&Path) -> io::Result<()>,
    {
        sync(tombstone)?;
        let bytes = read_regular_file_bounded(tombstone, RETIREMENT_PENDING_RECORD_MAX_LEN)?
            .unwrap_or_default();
        let removed = match fs::remove_file(tombstone) {
            Ok(()) => true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(wrap_cleanup_entry_error(err)),
        };
        if let Err(err) = sync(tombstone) {
            if removed {
                return Err(self.restore_failed_tombstone_sync(slot, tombstone, &bytes, err));
            }
            return Err(err);
        }
        Ok(())
    }

    /// Retires a trusted cleanup marker durably through a sibling tombstone.
    ///
    /// Installs the tombstone at the primary `.retiring` name, or the next
    /// fixed alternate name when an entry already occupies it without
    /// removing that entry; after all fixed names are occupied it uses an
    /// unpredictable random suffix so a shared-directory participant cannot
    /// reserve the finite namespace and block retirement. The tombstone is
    /// installed without overwriting an existing entry: by hard link where
    /// supported, otherwise by copying the complete marker into a new
    /// `create_new` tombstone file and syncing it before unlinking the marker
    /// (an `AlreadyExists` race retries the next name and write/sync failure
    /// removes the new tombstone). Then the marker is unlinked, the parent
    /// directory is synced, the tombstone is removed and synced again. A
    /// failure after the tombstone exists leaves it in place and returns an
    /// error so the next reconciliation clears it before a save.
    fn retire_cleanup_marker<F>(&self, slot: u8, marker: &Path, sync: &F) -> io::Result<()>
    where
        F: Fn(&Path) -> io::Result<()>,
    {
        self.retire_cleanup_marker_with_link(slot, marker, sync, &|from, to| {
            fs::hard_link(from, to)
        })
    }

    /// Retirement implementation with an injectable hard-link step so tests
    /// can exercise the no-hard-link fallback.
    fn retire_cleanup_marker_with_link<F, H>(
        &self,
        slot: u8,
        marker: &Path,
        sync: &F,
        hard_link: &H,
    ) -> io::Result<()>
    where
        F: Fn(&Path) -> io::Result<()>,
        H: Fn(&Path, &Path) -> io::Result<()>,
    {
        // tombstone names are derived from the explicit marker path so a
        // marker resolved before its state disappeared retires under the same
        // sibling identity.
        match fs::symlink_metadata(marker) {
            Ok(metadata)
                if metadata.file_type().is_file() && !metadata.file_type().is_symlink() => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("cleanup marker is not a regular file: {}", marker.display()),
                ));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        }
        for attempt in 0..RETIREMENT_TOMBSTONE_ATTEMPTS {
            let tombstone = retirement_tombstone_path_for_marker(marker, attempt);
            if self.install_retirement_tombstone(slot, marker, &tombstone, sync, hard_link)? {
                return Ok(());
            }
        }
        'pending_record: for record_attempt in 0..RETIREMENT_PENDING_RECORD_ATTEMPTS {
            let pending_record =
                retirement_pending_record_path_for_marker_attempt(marker, record_attempt);
            if fs::symlink_metadata(&pending_record).is_ok() {
                continue;
            }
            for tombstone_attempt in 0..RETIREMENT_TOMBSTONE_FALLBACK_ATTEMPTS {
                let tombstone =
                    retirement_tombstone_fallback_path_for_marker(marker, tombstone_attempt);
                match self.install_fallback_retirement_tombstone(
                    slot,
                    marker,
                    &tombstone,
                    &pending_record,
                    sync,
                    hard_link,
                )? {
                    FallbackRetirementOutcome::Installed => return Ok(()),
                    FallbackRetirementOutcome::TombstoneOccupied => {}
                    FallbackRetirementOutcome::PendingRecordOccupied => continue 'pending_record,
                }
            }
        }
        Err(retirement_namespace_exhausted_error(marker))
    }

    /// Installs an unpredictable fallback tombstone and records its name in a
    /// deterministic pending-retirement record before unlinking the marker.
    ///
    /// The record makes the fallback tombstone discoverable without listing
    /// the parent directory, so a write+execute-only directory still blocks a
    /// fresh save until the pending retirement is confirmed durable. Returns
    /// `TombstoneOccupied` when the random tombstone name is already occupied
    /// so the caller can try the next attempt; `PendingRecordOccupied` when the
    /// pending-record name is already taken without overwriting it; the record
    /// is removed again in those cases. Any other failure returns an error with
    /// the marker left in place or the record left for reconciliation to clear.
    fn install_fallback_retirement_tombstone<F, H>(
        &self,
        slot: u8,
        marker: &Path,
        tombstone: &Path,
        pending_record: &Path,
        sync: &F,
        hard_link: &H,
    ) -> io::Result<FallbackRetirementOutcome>
    where
        F: Fn(&Path) -> io::Result<()>,
        H: Fn(&Path, &Path) -> io::Result<()>,
    {
        if fs::symlink_metadata(tombstone).is_ok() {
            return Ok(FallbackRetirementOutcome::TombstoneOccupied);
        }
        let Some(marker_bytes) = read_cleanup_marker_for_retirement(marker)? else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("cleanup marker disappeared: {}", marker.display()),
            ));
        };
        let Some(tombstone_name) = tombstone.file_name().and_then(|name| name.to_str()) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "fallback tombstone has a non-UTF-8 name: {}",
                    tombstone.display()
                ),
            ));
        };
        let mut record_bytes = marker_bytes.clone();
        record_bytes.extend_from_slice(tombstone_name.as_bytes());
        let mut record_file = match Self::create_marker_file_new(pending_record) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                return Ok(FallbackRetirementOutcome::PendingRecordOccupied);
            }
            Err(err) => return Err(wrap_cleanup_entry_error(err)),
        };
        if let Err(err) = record_file
            .write_all(&record_bytes)
            .and_then(|()| record_file.sync_all())
        {
            drop(record_file);
            let _ = fs::remove_file(pending_record);
            return Err(err);
        }
        drop(record_file);
        // Install the fallback tombstone without overwriting any entry.
        match hard_link(marker, tombstone) {
            Ok(()) => match fs::remove_file(marker) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => {
                    let _ = fs::remove_file(tombstone);
                    let _ = fs::remove_file(pending_record);
                    return Err(wrap_cleanup_entry_error(err));
                }
            },
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(pending_record);
                return Ok(FallbackRetirementOutcome::TombstoneOccupied);
            }
            Err(_) => {
                let mut file = match Self::create_marker_file_new(tombstone) {
                    Ok(file) => file,
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                        let _ = fs::remove_file(pending_record);
                        return Ok(FallbackRetirementOutcome::TombstoneOccupied);
                    }
                    Err(err) => {
                        let _ = fs::remove_file(pending_record);
                        return Err(wrap_cleanup_entry_error(err));
                    }
                };
                if let Err(err) = file.write_all(&marker_bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(tombstone);
                    let _ = fs::remove_file(pending_record);
                    return Err(err);
                }
                drop(file);
                if let Err(err) = fs::remove_file(marker) {
                    if err.kind() != io::ErrorKind::NotFound {
                        let _ = fs::remove_file(tombstone);
                        let _ = fs::remove_file(pending_record);
                        return Err(wrap_cleanup_entry_error(err));
                    }
                }
            }
        }
        sync(marker)?;
        let bytes = read_regular_file_bounded(tombstone, RETIREMENT_PENDING_RECORD_MAX_LEN)?
            .unwrap_or_default();
        let removed = match fs::remove_file(tombstone) {
            Ok(()) => true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(wrap_cleanup_entry_error(err)),
        };
        if let Err(err) = sync(tombstone) {
            if removed {
                return Err(self.restore_failed_tombstone_sync(slot, tombstone, &bytes, err));
            }
            return Err(err);
        }
        let record_removed = match fs::remove_file(pending_record) {
            Ok(()) => true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(wrap_cleanup_entry_error(err)),
        };
        if let Err(err) = sync(pending_record) {
            if record_removed {
                return Err(match self.restore_cleanup_marker(slot, pending_record, &record_bytes)
                {
                    Ok(()) => err,
                    Err(restore_err) => io::Error::new(
                        err.kind(),
                        format!(
                            "directory sync after pending retirement record removal failed ({err}) and record recreation failed ({restore_err})"
                        ),
                    ),
                });
            }
            return Err(err);
        }
        Ok(FallbackRetirementOutcome::Installed)
    }

    /// Installs the marker at one no-overwrite tombstone candidate and
    /// completes the durable retirement sequence, returning `false` when the
    /// candidate is occupied so the caller can try the next name.
    fn install_retirement_tombstone<F, H>(
        &self,
        slot: u8,
        marker: &Path,
        tombstone: &Path,
        sync: &F,
        hard_link: &H,
    ) -> io::Result<bool>
    where
        F: Fn(&Path) -> io::Result<()>,
        H: Fn(&Path, &Path) -> io::Result<()>,
    {
        // An entry already at this name belongs to another principal or is an
        // interrupted retirement. Never remove or overwrite it.
        if fs::symlink_metadata(tombstone).is_ok() {
            return Ok(false);
        }
        // A hard link atomically refuses an existing target and does not
        // follow a final symlink, giving a no-overwrite rename when links are
        // available. On filesystems without links, copy the complete marker
        // into a new tombstone created exclusively at the candidate name,
        // then unlink the marker; never rename over an existing entry.
        match hard_link(marker, tombstone) {
            Ok(()) => match fs::remove_file(marker) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => {
                    let _ = fs::remove_file(tombstone);
                    return Err(wrap_cleanup_entry_error(err));
                }
            },
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            Err(_) => {
                let Some(bytes) = read_cleanup_marker_for_retirement(marker)? else {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("cleanup marker disappeared: {}", marker.display()),
                    ));
                };
                let mut file = match Self::create_marker_file_new(tombstone) {
                    Ok(file) => file,
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
                    Err(err) => return Err(wrap_cleanup_entry_error(err)),
                };
                if let Err(err) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(tombstone);
                    return Err(err);
                }
                drop(file);
                if let Err(err) = fs::remove_file(marker) {
                    if err.kind() != io::ErrorKind::NotFound {
                        let _ = fs::remove_file(tombstone);
                        return Err(wrap_cleanup_entry_error(err));
                    }
                }
            }
        }
        sync(marker)?;
        let bytes = read_regular_file_bounded(tombstone, RETIREMENT_PENDING_RECORD_MAX_LEN)?
            .unwrap_or_default();
        let removed = match fs::remove_file(tombstone) {
            Ok(()) => true,
            Err(err) if err.kind() == io::ErrorKind::NotFound => false,
            Err(err) => return Err(wrap_cleanup_entry_error(err)),
        };
        if let Err(err) = sync(tombstone) {
            if removed {
                return Err(self.restore_failed_tombstone_sync(slot, tombstone, &bytes, err));
            }
            return Err(err);
        }
        Ok(true)
    }
    /// Retires a trusted cleanup marker durably through its tombstone
    /// protocol using the platform directory sync.
    ///
    /// Used by the exit-checkpoint takeover after sidecars are published, so
    /// a failed directory sync leaves a tombstone that blocks the next save
    /// from writing fresh sidecars until the retirement is confirmed durable.
    ///
    /// # Errors
    ///
    /// Returns any filesystem error from tombstone installation, marker
    /// removal or directory sync. A missing marker is a no-op.
    pub(crate) fn retire_cleanup_marker_durable(&self, slot: u8, marker: &Path) -> io::Result<()> {
        self.retire_cleanup_marker(slot, marker, &sync_parent_dir)
    }

    /// Recovers a trusted but incomplete/malformed marker without deleting any
    /// sidecars.
    fn reconcile_incomplete_marker<F>(&self, slot: u8, marker: &Path, sync: &F) -> io::Result<bool>
    where
        F: Fn(&Path) -> io::Result<()>,
    {
        let state_path = self.state_path(slot);
        let mut live = [0u8; CLEANUP_MARKER_MAGIC_LEN];
        if let Some(mut file) = open_state_regular_file(&state_path)? {
            match file.read_exact(&mut live) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => {
                    // A short/truncated state header is an interrupted ordinary
                    // save; defer with the trusted malformed marker retained so
                    // the writer can rewrite the header and retry later.
                    return Ok(false);
                }
                Err(err) => return Err(err),
            }
            if &live[..] == CURRENT_STATE_MAGIC {
                // A malformed marker over a current-format state cannot
                // safely authorize anything and does not describe a pending
                // legacy cleanup. Ignore it regardless of any backup sibling
                // names so ordinary saves/shutdown still proceed, leaving the
                // marker and sidecars untouched and never attempting
                // retirement from a name-only backup check.
                return Ok(false);
            }
        }
        match self.retire_cleanup_marker(slot, marker, sync) {
            Ok(()) => Ok(true),
            Err(err) if is_retirement_namespace_exhausted(&err) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Whether the trusted cleanup marker or tombstone at `path` records the
    /// identity of `slot`'s current state spelling.
    ///
    /// Mirrors reconciliation's identity guard: when the state exists the
    /// recorded identity must equal the canonical stored basename hash; when
    /// the state is missing it must equal the caller's raw basename hash.
    /// Untrusted, malformed, or other-spelling entries return `false` and
    /// must be left untouched.
    fn read_cleanup_entry(&self, path: &Path) -> io::Result<CleanupEntryState> {
        let mut open_entry = open_regular_file;
        self.read_cleanup_entry_with(path, &mut open_entry)
    }

    fn read_cleanup_entry_with<O>(
        &self,
        path: &Path,
        open_entry: &mut O,
    ) -> io::Result<CleanupEntryState>
    where
        O: FnMut(&Path) -> io::Result<Option<fs::File>>,
    {
        if !marker_entry_trusted(path)? {
            return Ok(CleanupEntryState::Untrusted);
        }
        let Some(file) = open_entry(path)? else {
            return Ok(CleanupEntryState::Untrusted);
        };
        if !marker_file_trusted(path, &file, &file.metadata()?) {
            return Ok(CleanupEntryState::Untrusted);
        }
        let mut limited = file.take((CLEANUP_MARKER_LEN + 512) as u64);
        let mut bytes = Vec::new();
        limited.read_to_end(&mut bytes)?;
        let parsed = if bytes.len() == CLEANUP_MARKER_LEN {
            parse_cleanup_marker(&bytes)
        } else {
            parse_retirement_pending_record(path, &bytes).map(|(parsed, _)| parsed)
        };
        Ok(match parsed {
            Some(parsed) => CleanupEntryState::Parsed(parsed),
            None => CleanupEntryState::Malformed,
        })
    }

    /// Whether a parsed cleanup record's recorded identity belongs to `slot`
    /// for its current state spelling.
    fn cleanup_marker_owned_by_slot(&self, slot: u8, parsed: &CleanupMarker) -> bool {
        let state_path = self.state_path(slot);
        let state_regular = matches!(
            fs::symlink_metadata(&state_path),
            Ok(metadata) if metadata.file_type().is_file()
        );
        self.marker_matches_state_identity(
            &state_path,
            state_regular,
            parsed.state_identity,
            parsed.folded_identity,
        )
    }

    /// Whether a marker's recorded state identity names the slot's live state.
    ///
    /// Missing states compare only the caller's raw spelling unless the marker
    /// recorded a folded identity on a case-insensitive filesystem, in which
    /// case the folded basename must match so the same mixed-case slot still
    /// owns its marker after the state disappears while case-distinct slots
    /// stay isolated. Existing states accept the canonical stored basename
    /// identity, plus the pre-publication stored casing when a case-changing
    /// publish rename left a marker keyed by the old spelling and the
    /// filesystem treats the case aliases as the same file.
    fn marker_matches_state_identity(
        &self,
        state_path: &Path,
        state_regular: bool,
        parsed_identity: u64,
        parsed_folded_identity: bool,
    ) -> bool {
        marker_state_identity_matches(
            state_path,
            state_regular,
            parsed_identity,
            parsed_folded_identity,
            state_basename_case_insensitive(state_path),
        )
    }

    fn cleanup_entry_owned_by_slot(&self, slot: u8, path: &Path) -> io::Result<bool> {
        let CleanupEntryState::Parsed(parsed) = self.read_cleanup_entry(path)? else {
            return Ok(false);
        };
        Ok(self.cleanup_marker_owned_by_slot(slot, &parsed))
    }

    /// Reconciliation classification that treats an unreadable entry as
    /// untrusted/not-owned when marker ownership cannot be verified from
    /// metadata, while preserving genuine read errors for owned Unix markers.
    fn read_cleanup_entry_for_reconcile_platform(
        &self,
        path: &Path,
        ownership_verifiable: bool,
    ) -> io::Result<CleanupEntryState> {
        let mut open_entry = open_regular_file;
        match self.read_cleanup_entry_with(path, &mut open_entry) {
            Ok(state) => Ok(state),
            Err(_) if !ownership_verifiable => Ok(CleanupEntryState::Untrusted),
            Err(err) => Err(err),
        }
    }

    fn cleanup_entry_owned_by_slot_for_reconcile_platform(
        &self,
        slot: u8,
        path: &Path,
        ownership_verifiable: bool,
    ) -> io::Result<bool> {
        let CleanupEntryState::Parsed(parsed) =
            self.read_cleanup_entry_for_reconcile_platform(path, ownership_verifiable)?
        else {
            return Ok(false);
        };
        Ok(self.cleanup_marker_owned_by_slot(slot, &parsed))
    }

    /// Owned-check for slot deletion: unreadable, malformed or untrusted
    /// candidates are treated as not owned and left untouched so a foreign
    /// cleanup record can never block deleting the slot's own data.
    fn cleanup_entry_owned_by_slot_for_delete<O>(
        &self,
        slot: u8,
        path: &Path,
        open_entry: &mut O,
    ) -> bool
    where
        O: FnMut(&Path) -> io::Result<Option<fs::File>>,
    {
        match self.read_cleanup_entry_with(path, open_entry) {
            Ok(CleanupEntryState::Parsed(parsed)) => {
                self.cleanup_marker_owned_by_slot(slot, &parsed)
            }
            Ok(CleanupEntryState::Untrusted | CleanupEntryState::Malformed) | Err(_) => false,
        }
    }

    /// Reads a slot's metadata, falling back to the default name.
    ///
    /// When a pending cleanup marker shows the live state was replaced by a
    /// current-format checkpoint but sidecar cleanup was interrupted, legacy
    /// sidecars are ignored so the app does not present mixed metadata.
    #[must_use]
    pub fn read_meta(&self, slot: u8) -> SlotMeta {
        let mut meta = if self.pending_cleanup_hides_meta(slot) {
            SlotMeta {
                name: String::new(),
                frame: 0,
                saved_unix: 0,
            }
        } else {
            read_regular_file(&self.meta_path(slot))
                .ok()
                .flatten()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .map(|text| SlotMeta::from_text(&text))
                .unwrap_or(SlotMeta {
                    name: String::new(),
                    frame: 0,
                    saved_unix: 0,
                })
        };
        if meta.name.is_empty() {
            meta.name = default_slot_name(slot);
        }
        meta
    }

    /// Writes a slot's metadata, normalising the name.
    ///
    /// # Errors
    ///
    /// Returns the filesystem error when the sidecar cannot be written.
    pub fn write_meta(&self, slot: u8, meta: &SlotMeta) -> io::Result<()> {
        let mut meta = meta.clone();
        meta.name = sanitize_slot_name(&meta.name).unwrap_or_else(|| default_slot_name(slot));
        write_slot_sidecar(&self.meta_path(slot), meta.to_text().as_bytes())
    }

    /// Current information for one slot.
    #[must_use]
    pub fn info(&self, slot: u8) -> SlotInfo {
        let state = self.state_path(slot);
        let exists = state.is_file();
        let bytes = fs::metadata(&state).map_or(0, |meta| meta.len());
        let meta = self.read_meta(slot);
        let saved_unix = if meta.saved_unix > 0 {
            meta.saved_unix
        } else {
            fs::metadata(&state)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |duration| duration.as_secs())
        };
        SlotInfo {
            slot,
            exists,
            name: if exists {
                meta.name
            } else {
                default_slot_name(slot)
            },
            frame: meta.frame,
            saved_unix,
            bytes,
            has_thumb: !self.pending_cleanup_hides_thumb(slot)
                && fs::symlink_metadata(self.thumb_path(slot))
                    .map(|metadata| metadata.file_type().is_file())
                    .unwrap_or(false),
        }
    }

    /// Information for every frontend slot.
    #[must_use]
    pub fn list(&self) -> Vec<SlotInfo> {
        (0..SLOT_COUNT).map(|slot| self.info(slot)).collect()
    }

    /// Removes a state, both sidecars and any pending cleanup marker or
    /// retirement tombstone. Missing files are ignored.
    ///
    /// Ordering keeps the recoverable cleanup record until it is no longer
    /// needed: owned marker/tombstone paths are resolved while the state still
    /// exists, both sidecars are unlinked first, then the state is unlinked.
    /// A sidecar removal failure aborts before the state or marker changes. An
    /// interruption after sidecars are removed leaves the state and marker, so
    /// no orphan sidecars can attach to a later checkpoint with an absent
    /// state. Only after the state and sidecars are confirmed gone is the
    /// state/sidecar removal synced and the owned marker/tombstone retired
    /// through the durable tombstone sequence (sync before and after removal).
    /// A crash or failure before that keeps the marker so the slot never
    /// presents legacy sidecars without the marker that authorizes their
    /// cleanup. A slot with no owned cleanup record does not sync the parent
    /// directory.
    ///
    /// Once the state and both sidecars are unlinked the deletion itself
    /// succeeded; a later directory-sync or cleanup-retirement failure leaves
    /// the trusted marker/tombstone for reconciliation or a retry and returns
    /// `Ok` (the diagnostic is available through
    /// `delete_with_diagnostic`). On platforms without directory sync the
    /// cleanup record is not retired (removal cannot be confirmed durable) and
    /// a pending-cleanup diagnostic is returned while the marker keeps hiding
    /// matching legacy sidecars; reconciliation keeps the same semantics. A
    /// state or sidecar unlink failure still returns that error with the
    /// cleanup record intact.
    ///
    /// Unreadable, malformed, untrusted or foreign cleanup candidates are
    /// treated as not owned and left untouched; they never block deletion.
    ///
    /// # Errors
    ///
    /// Returns any filesystem error other than "not found" from the state or
    /// sidecar unlinks.
    pub fn delete(&self, slot: u8) -> io::Result<()> {
        self.delete_with_sync(slot, sync_parent_dir).map(|_| ())
    }

    /// Deletes a slot and returns a diagnostic when the live data was removed
    /// but its cleanup record could not yet be retired durably.
    pub(crate) fn delete_with_diagnostic(&self, slot: u8) -> io::Result<Option<String>> {
        self.delete_with_sync(slot, sync_parent_dir)
    }

    /// Delete implementation with an injectable directory sync so tests can
    /// exercise durability failures without changing on-disk ownership.
    ///
    /// Returns a pending-cleanup diagnostic when the state and sidecars were
    /// removed but cleanup-record retirement did not finish.
    fn delete_with_sync<F>(&self, slot: u8, sync: F) -> io::Result<Option<String>>
    where
        F: Fn(&Path) -> io::Result<()>,
    {
        self.delete_with_sync_and_open(slot, sync, open_regular_file, directory_sync_supported())
    }

    /// Delete implementation with injectable directory sync and cleanup-entry
    /// open steps so tests can exercise unreadable foreign candidates.
    fn delete_with_sync_and_open<F, O>(
        &self,
        slot: u8,
        sync: F,
        mut open_entry: O,
        dir_sync_supported: bool,
    ) -> io::Result<Option<String>>
    where
        F: Fn(&Path) -> io::Result<()>,
        O: FnMut(&Path) -> io::Result<Option<fs::File>>,
    {
        // Resolve marker and tombstone ownership while the state file still
        // exists so a mixed-case state keeps its canonical marker identity.
        // Untrusted, unreadable or differently-spelled entries are left
        // untouched and never block deletion. Also probe the raw caller-spelling
        // identity so a retry after a partial delete (state already gone) finds
        // the marker left under its canonical creation path. Keep the resolved
        // paths and use them after the state disappears.
        let state = self.state_path(slot);
        let candidate_markers = self.cleanup_marker_candidates(slot);
        let mut owned_markers = Vec::new();
        let mut owned_tombstones = Vec::new();
        for candidate in &candidate_markers {
            if self.cleanup_entry_owned_by_slot_for_delete(slot, candidate, &mut open_entry)
                && !owned_markers.contains(candidate)
            {
                owned_markers.push(candidate.clone());
            }
            for tombstone in retirement_tombstone_candidates_for_marker(candidate) {
                if self.cleanup_entry_owned_by_slot_for_delete(slot, &tombstone, &mut open_entry)
                    && !owned_tombstones.contains(&tombstone)
                {
                    owned_tombstones.push(tombstone);
                }
            }
        }
        let thumb = self.thumb_path(slot);
        let meta = self.meta_path(slot);

        // Remove sidecars before the state. A sidecar removal failure aborts
        // with the state and cleanup record intact, and an interruption after
        // sidecar removal still has the state to prevent orphan sidecars from
        // attaching to a later checkpoint with an absent state.
        for path in [&thumb, &meta] {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        match fs::remove_file(&state) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        // Retire cleanup records only after the state and both sidecars are
        // confirmed absent.
        for path in [&state, &thumb, &meta] {
            match fs::symlink_metadata(path) {
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("slot data still present after delete: {}", path.display()),
                    ));
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }

        let has_cleanup_record = !owned_markers.is_empty() || !owned_tombstones.is_empty();
        let mut pending_cleanup: Option<String> = None;
        if has_cleanup_record && !dir_sync_supported {
            // Directory edits cannot be confirmed durable here, so keep the
            // owned cleanup records pending (the marker keeps hiding matching
            // legacy sidecars) instead of reporting a durable retirement.
            pending_cleanup = Some(format!(
                "slot {slot} data deleted; cleanup record retirement pending (directory sync unsupported)"
            ));
        } else if has_cleanup_record {
            // Make the state and sidecar removals durable before retiring the
            // cleanup record, so power loss cannot restore a state or legacy
            // sidecar after its marker is gone. If this sync fails we must not
            // retire the marker: keep the cleanup record for reconciliation or
            // a retry and report the pending retirement rather than treating
            // the already-completed data deletion as failed.
            match sync(&state) {
                Ok(()) => {
                    for marker in &owned_markers {
                        if let Err(err) = self.retire_cleanup_marker(slot, marker, &sync) {
                            if pending_cleanup.is_none() {
                                pending_cleanup = Some(format!(
                                    "slot {slot} data deleted; cleanup marker retirement pending ({}): {err}",
                                    marker.display()
                                ));
                            }
                        }
                    }
                    for tombstone in &owned_tombstones {
                        if let Err(err) = self.clear_retirement_tombstone(slot, tombstone, &sync) {
                            if pending_cleanup.is_none() {
                                pending_cleanup = Some(format!(
                                    "slot {slot} data deleted; cleanup tombstone retirement pending ({}): {err}",
                                    tombstone.display()
                                ));
                            }
                        }
                    }
                }
                Err(err) => {
                    pending_cleanup = Some(format!(
                        "slot {slot} data deleted; pending cleanup retirement (directory sync {}): {err}",
                        state.display()
                    ));
                }
            }
        }
        Ok(pending_cleanup)
    }

    /// Deletes thumbnail and metadata sidecars whose state file is missing.
    ///
    /// Returns the number of removed files. Slots with a state are untouched.
    ///
    /// # Errors
    ///
    /// Returns any filesystem error other than "not found".
    pub fn prune_orphans(&self) -> io::Result<usize> {
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return Ok(0);
        };
        let prefix = format!("{}.slot", self.prefix);
        let mut pruned = 0;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix(&prefix) else {
                continue;
            };
            let Some((slot, kind)) = rest.split_once('.') else {
                continue;
            };
            if kind != "thumb" && kind != "meta" {
                continue;
            }
            let Ok(slot) = slot.parse::<u8>() else {
                continue;
            };
            if !self.state_path(slot).is_file() {
                match fs::remove_file(entry.path()) {
                    Ok(()) => pruned += 1,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
            }
        }
        Ok(pruned)
    }

    /// Deletes every frontend slot.
    ///
    /// Pending-cleanup diagnostics from deleted slots are discarded; callers
    /// that need them use `clear_with_diagnostics`.
    ///
    /// # Errors
    ///
    /// Returns the first filesystem error.
    #[allow(dead_code)]
    pub fn clear(&self) -> io::Result<()> {
        for slot in 0..SLOT_COUNT {
            self.delete(slot)?;
        }
        Ok(())
    }

    /// Deletes every frontend slot and returns the first pending-cleanup
    /// diagnostic when a slot's live data was removed but its cleanup record
    /// could not yet be retired durably.
    pub(crate) fn clear_with_diagnostics(&self) -> io::Result<Option<String>> {
        self.clear_with_sync(sync_parent_dir)
    }

    /// Clear implementation with an injectable directory sync so tests can
    /// exercise durability failures without changing on-disk ownership.
    fn clear_with_sync<F>(&self, sync: F) -> io::Result<Option<String>>
    where
        F: Fn(&Path) -> io::Result<()>,
    {
        let mut diagnostic = None;
        for slot in 0..SLOT_COUNT {
            if let Some(found) = self.delete_with_sync(slot, &sync)? {
                if diagnostic.is_none() {
                    diagnostic = Some(found);
                }
            }
        }
        Ok(diagnostic)
    }
}

/// Human-readable file size for the slot list.
#[must_use]
pub fn size_label(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (KIB * KIB))
    } else if bytes >= 1024 {
        format!("{:.0} KiB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Unix seconds now, used for new metadata.
#[must_use]
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
impl SlotStore {
    /// Reconciliation used by tests: on platforms with directory sync this
    /// exercises the public path (asserting real Linux cleanup), while on
    /// platforms without it this uses the injectable supported-sync path so
    /// the cleanup algorithm is still covered independent of the host.
    fn reconcile_cleanup_marker_in_test(&self, slot: u8) -> io::Result<bool> {
        if directory_sync_supported() {
            self.reconcile_cleanup_marker(slot)
        } else {
            self.reconcile_cleanup_marker_with_sync(slot, |_| Ok(()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> (PathBuf, SlotStore) {
        let dir = std::env::temp_dir().join(format!("unko-slots-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let store = SlotStore::new(&dir, "Contra (USA)-deadbeef", "nes_accuracy_core");
        (dir, store)
    }

    /// Writes a cleanup marker or tombstone fixture through the production
    /// restricted creation helper so it carries owner-only permissions/DACL on
    /// every platform.
    fn write_restricted_fixture(path: &Path, bytes: &[u8]) {
        let mut file = SlotStore::create_marker_file_new(path).expect("restricted fixture create");
        file.write_all(bytes).expect("restricted fixture write");
        file.sync_all().expect("restricted fixture sync");
    }

    /// A restricted marker created under umask `0477` or `0577` lands
    /// `0o200` (owner write only): `0o600 & !0477 == 0o200`, which the owner
    /// read/write trust check rejects. Restoring `0o600` through the open
    /// handle makes the created marker trusted again without adding any
    /// group/other bits.
    #[cfg(unix)]
    #[test]
    fn marker_creation_restores_owner_access_under_restrictive_umask() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, _store) = temp_store("marker-umask-restore");
        let marker = dir.join("marker");
        let file = create_restricted_new(&marker).expect("restricted create");
        // Simulate the post-umask mode left by `0o600` under umask `0477`.
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o200))
            .expect("simulate umask-narrowed creation mode");
        let narrowed = fs::symlink_metadata(&marker).expect("narrowed marker metadata");
        assert_eq!(narrowed.permissions().mode() & 0o777, 0o200);
        assert!(
            !marker_metadata_trusted(&marker, &narrowed),
            "write-only marker must be untrusted before the restore"
        );
        assert!(!marker_entry_trusted(&marker).expect("narrowed marker trust"));

        restore_restricted_owner_access(&file).expect("restore owner read+write");

        let restored = file.metadata().expect("open-handle metadata");
        assert_eq!(
            restored.permissions().mode() & 0o777,
            0o600,
            "restore must leave owner read+write only"
        );
        assert!(
            marker_metadata_trusted(&marker, &restored),
            "restored marker must pass the metadata trust check"
        );
        assert!(marker_entry_trusted(&marker).expect("restored marker trust"));
        drop(file);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Sets a fixture file's modification time to `secs_ago` seconds before
    /// now so marker/sidecar authorship ordering is deterministic even on
    /// filesystems with coarse timestamp resolution.
    fn set_modified_before(path: &Path, secs_ago: u64) {
        let time = SystemTime::now()
            .checked_sub(std::time::Duration::from_secs(secs_ago))
            .expect("timestamp in the past");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open fixture for mtime");
        file.set_modified(time).expect("set fixture mtime");
    }

    /// Asserts the platform-specific cleanup-record result of a public
    /// delete that removed slot data while a cleanup marker existed.
    fn assert_public_delete_retirement(
        diagnostic: Option<String>,
        marker_exists: bool,
        context: &str,
    ) {
        if directory_sync_supported() {
            assert_eq!(diagnostic, None, "{context}: unexpected pending diagnostic");
            assert!(
                !marker_exists,
                "{context}: marker must retire on a directory-sync platform"
            );
        } else {
            let diagnostic = diagnostic.expect("{context}: missing pending diagnostic");
            assert!(
                diagnostic.contains("cleanup record retirement pending"),
                "{context}: diagnostic: {diagnostic}"
            );
            assert!(
                marker_exists,
                "{context}: marker must remain pending without directory sync"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn write_slot_sidecar_uses_restrictive_temp_and_preserves_old_mode() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-atomic-policy");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).expect("permissive dir");

        let observed = std::cell::Cell::new(None);
        write_slot_sidecar_with_observer(&meta, b"new meta", &|temp| {
            let metadata = fs::symlink_metadata(temp).expect("temp metadata");
            observed.set(Some((
                metadata.permissions().mode() & 0o777,
                metadata.len(),
            )));
        })
        .expect("atomic sidecar write");

        assert_eq!(
            observed.get(),
            Some((0o600, 0)),
            "temp must be restrictive and empty before contents are written"
        );
        assert_eq!(fs::read(&meta).expect("meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("meta metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640, "replacement must preserve old sidecar mode");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "temp file must be removed after rename"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_temp_is_staged_in_owner_only_private_dir() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-private-stage");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).expect("permissive dir");

        let observed = std::cell::RefCell::new(None);
        write_slot_sidecar_with_observer(&meta, b"new meta", &|temp| {
            let parent = temp.parent().expect("temp parent").to_path_buf();
            let parent_mode = fs::metadata(&parent)
                .expect("stage metadata")
                .permissions()
                .mode()
                & 0o777;
            *observed.borrow_mut() = Some((parent, parent_mode));
        })
        .expect("atomic sidecar write");

        let observed = observed.borrow();
        let (parent, parent_mode) = observed.as_ref().expect("observer ran");
        assert_ne!(
            parent, &dir,
            "sidecar temp must be staged in a private directory, not the slot directory"
        );
        assert_eq!(
            parent.parent(),
            Some(dir.as_path()),
            "staging dir must be a sibling in the slot directory"
        );
        assert_eq!(*parent_mode, 0o700, "staging dir must be owner-only");
        assert_eq!(
            parent_mode & 0o077,
            0,
            "staging dir must deny group/other access"
        );
        assert_eq!(fs::read(&meta).expect("meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("meta metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640, "replacement must preserve old sidecar mode");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "staging dir and temp must be removed after rename"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_stage_dir_stays_owner_only_with_parent_default_acl() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-private-stage-acl");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).expect("permissive dir");
        let status = std::process::Command::new("setfacl")
            .arg("-d")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&dir)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");

        let observed_mode = std::cell::Cell::new(None);
        write_slot_sidecar_with_observer(&meta, b"new meta", &|temp| {
            let parent = temp.parent().expect("temp parent");
            let mode = fs::metadata(parent)
                .expect("stage metadata")
                .permissions()
                .mode()
                & 0o777;
            observed_mode.set(Some(mode));
        })
        .expect("atomic sidecar write");

        assert_eq!(
            observed_mode.get(),
            Some(0o700),
            "staging dir must stay owner-only despite the parent default ACL"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "staging dir and temp must be removed after rename"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_stage_dir_is_removed_on_refusal_and_failure() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-private-stage-cleanup");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");

        let err = write_slot_sidecar_with_observer(&meta, b"new meta", &|_temp| {
            fs::set_permissions(&meta, fs::Permissions::from_mode(0o600))
                .expect("tighten live sidecar mode");
        })
        .expect_err("policy change after capture must refuse replacement");
        assert!(
            err.to_string().contains("changed before replacement"),
            "err: {err}"
        );
        assert_eq!(fs::read(&meta).expect("live"), b"old meta");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "refusal must remove the staging dir and temp"
        );

        let failing = |_file: &fs::File| Err(io::Error::other("injected sidecar policy failure"));
        let err = write_slot_sidecar_with_hooks(&meta, b"new meta", &|_| {}, Some(&failing))
            .expect_err("injected policy failure must fail the write");
        assert!(
            err.to_string().contains("injected sidecar policy failure"),
            "err: {err}"
        );
        assert_eq!(fs::read(&meta).expect("live"), b"old meta");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "write failure must remove the staging dir and temp"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_stage_dir_without_read_permission_succeeds() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-stage-no-read");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        let attempts = std::cell::Cell::new(0u32);
        let hook = |stage_dir: &Path| {
            attempts.set(attempts.get() + 1);
            // Emulate a restrictive umask (0477) narrowing the 0o700 staging
            // directory to owner write+execute without owner read.
            fs::set_permissions(stage_dir, fs::Permissions::from_mode(0o300))
                .expect("chmod staging dir 0300");
            let mode = fs::metadata(stage_dir)
                .expect("stage metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o300, "hook must leave the staging dir 0300");
        };

        write_slot_sidecar_with_stage_dir_hook(&meta, b"new meta", &hook)
            .expect("staging dir without read permission must still be usable");
        assert_eq!(
            attempts.get(),
            1,
            "staging must succeed on the first attempt without retrying"
        );
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("meta metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640, "replacement must preserve old sidecar mode");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "staging dir and temp must be removed after rename"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn new_sidecar_stage_dir_without_read_permission_succeeds() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("new-sidecar-stage-no-read");
        let probe = dir.join("ordinary-probe");
        fs::write(&probe, b"ordinary").expect("ordinary probe");
        let ordinary_mode = fs::metadata(&probe)
            .expect("ordinary metadata")
            .permissions()
            .mode()
            & 0o777;
        let _ = fs::remove_file(&probe);
        let meta = store.meta_path(0);
        let attempts = std::cell::Cell::new(0u32);
        let hook = |stage_dir: &Path| {
            attempts.set(attempts.get() + 1);
            fs::set_permissions(stage_dir, fs::Permissions::from_mode(0o300))
                .expect("chmod staging dir 0300");
        };

        write_slot_sidecar_with_stage_dir_hook(&meta, b"new meta", &hook)
            .expect("new sidecar staging dir without read permission must still be usable");
        assert_eq!(
            attempts.get(),
            1,
            "staging must succeed on the first attempt without retrying"
        );
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("new sidecar metadata")
            .permissions()
            .mode()
            & 0o777;
        if ordinary_mode != 0o600 {
            assert_eq!(
                mode, ordinary_mode,
                "new sidecar must use ordinary new-file creation mode"
            );
        } else {
            assert_eq!(mode, 0o600);
        }
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "probe, staging dir and temp must be cleaned up"
        );
        let _ = fs::remove_dir_all(dir);
    }

    /// Verifies that a staging directory narrowed by a restrictive umask
    /// below owner write+search (umask 0577 leaves 0o200, umask 0477 leaves
    /// 0o300) is still usable: the verified owner-only descriptor is used to
    /// restore owner write/search before the staged temp is created, so a new
    /// sidecar and an existing sidecar both succeed, the published result is
    /// intact, the staging directory is removed and no group/other bits are
    /// ever left on it.
    ///
    /// The hook sets the mode the kernel would have applied under that umask
    /// rather than changing the process-global umask, which would race other
    /// tests in this parallel test binary.
    #[cfg(target_os = "linux")]
    fn assert_restrictive_umask_stage_dir_mode(mode: u32, name: &str) {
        use std::os::unix::fs::PermissionsExt;

        // New sidecar: no existing sidecar, so no in-place fallback exists
        // and a failed temp create would lose the sidecar.
        let (dir, store) = temp_store(&format!("umask-{name}-new-sidecar"));
        let probe = dir.join("ordinary-probe");
        fs::write(&probe, b"ordinary").expect("ordinary probe");
        let ordinary_mode = fs::metadata(&probe)
            .expect("ordinary metadata")
            .permissions()
            .mode()
            & 0o777;
        let _ = fs::remove_file(&probe);
        let meta = store.meta_path(0);
        let attempts = std::cell::Cell::new(0u32);
        let hooked: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
        let hook = |stage_dir: &Path| {
            attempts.set(attempts.get() + 1);
            fs::set_permissions(stage_dir, fs::Permissions::from_mode(mode))
                .expect("chmod staging dir to post-umask mode");
            assert_eq!(
                fs::metadata(stage_dir)
                    .expect("stage metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                mode,
                "hook must leave the staging dir {mode:o}"
            );
            *hooked.borrow_mut() = Some(stage_dir.to_path_buf());
        };

        write_slot_sidecar_with_stage_dir_hook(&meta, b"new meta", &hook)
            .unwrap_or_else(|err| panic!("new sidecar must stage under umask {name}: {err}"));
        assert_eq!(
            attempts.get(),
            1,
            "staging must succeed on the first attempt without retrying"
        );
        assert_eq!(fs::read(&meta).expect("new sidecar"), b"new meta");
        let published_mode = fs::metadata(&meta)
            .expect("new sidecar metadata")
            .permissions()
            .mode()
            & 0o777;
        if ordinary_mode != 0o600 {
            assert_eq!(
                published_mode, ordinary_mode,
                "new sidecar must use ordinary new-file creation mode"
            );
        } else {
            assert_eq!(published_mode, 0o600);
        }
        assert!(
            !hooked.borrow().as_ref().expect("hook ran").exists(),
            "staging dir must be removed after publishing the new sidecar"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "probe, staging dir and temp must be cleaned up"
        );
        let _ = fs::remove_dir_all(&dir);

        // Existing sidecar: the replacement must keep the source mode and
        // never leave group/other bits on the staging directory.
        let (dir, store) = temp_store(&format!("umask-{name}-existing-sidecar"));
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        let attempts = std::cell::Cell::new(0u32);
        let hooked: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
        let hook = |stage_dir: &Path| {
            attempts.set(attempts.get() + 1);
            fs::set_permissions(stage_dir, fs::Permissions::from_mode(mode))
                .expect("chmod staging dir to post-umask mode");
            *hooked.borrow_mut() = Some(stage_dir.to_path_buf());
        };

        write_slot_sidecar_with_stage_dir_hook(&meta, b"new meta", &hook)
            .unwrap_or_else(|err| panic!("existing sidecar must stage under umask {name}: {err}"));
        assert_eq!(
            attempts.get(),
            1,
            "existing sidecar must not retry under umask {name}"
        );
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        assert_eq!(
            fs::metadata(&meta)
                .expect("meta metadata")
                .permissions()
                .mode()
                & 0o777,
            0o640,
            "replacement must preserve the existing sidecar mode"
        );
        assert!(
            !hooked.borrow().as_ref().expect("hook ran").exists(),
            "staging dir must be removed after replacing the existing sidecar"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "staging dir and temp must be cleaned up"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_staging_restores_owner_write_search_under_umask_0577() {
        // 0o700 & !0577 == 0o200: owner write only, no owner search.
        assert_restrictive_umask_stage_dir_mode(0o200, "0577");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_staging_restores_owner_write_search_under_umask_0477() {
        // 0o700 & !0477 == 0o300: owner write+search, no owner read.
        assert_restrictive_umask_stage_dir_mode(0o300, "0477");
    }

    /// A staging directory created inside a setgid save directory inherits
    /// `S_ISGID`. The owner write/search repair must preserve that inherited
    /// setgid bit while adding only owner write+search: `0o2200 -> 0o2300`.
    /// The directory belongs to the caller's own group here, which is the case
    /// where Linux keeps `S_ISGID` on chmod; a foreign-group directory needs
    /// `CAP_FSETID` and is not asserted.
    #[cfg(target_os = "linux")]
    #[test]
    fn open_verified_stage_dir_preserves_inherited_setgid() {
        use std::os::unix::fs::PermissionsExt;

        let base = std::env::temp_dir().join(format!("unko-stage-setgid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("base dir");
        let stage = base.join("stage");
        fs::create_dir(&stage).expect("stage dir");
        fs::set_permissions(&stage, fs::Permissions::from_mode(0o2200))
            .expect("chmod setgid stage dir");
        let dir =
            anchored_stage::open_verified_stage_dir(&stage).expect("setgid stage dir must open");
        let got = dir
            .metadata()
            .expect("pinned stage metadata")
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(
            got, 0o2300,
            "inherited setgid must be preserved with owner write+search"
        );
        drop(dir);
        fs::set_permissions(&stage, fs::Permissions::from_mode(0o700))
            .expect("restore for cleanup");
        let _ = fs::remove_dir_all(&base);
    }

    /// Checks the mode computation of `open_verified_stage_dir` for each
    /// possible post-umask narrowing of the created `0o700` staging
    /// directory: only the missing owner write+search bits are added
    /// (`(mode & 0o700) | 0o300`), owner read removed by the umask stays
    /// removed, owner read retained by the umask stays, and no group/other
    /// bits are ever added.
    #[cfg(target_os = "linux")]
    #[test]
    fn open_verified_stage_dir_restores_only_owner_write_search() {
        use std::os::unix::fs::PermissionsExt;

        let base =
            std::env::temp_dir().join(format!("unko-stage-mode-compute-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("base dir");
        for created in [0o000u32, 0o100, 0o200, 0o300, 0o500, 0o600, 0o700] {
            let stage = base.join(format!("stage-{created:o}"));
            fs::create_dir(&stage).expect("stage dir");
            fs::set_permissions(&stage, fs::Permissions::from_mode(created))
                .expect("chmod created stage dir");
            let dir = anchored_stage::open_verified_stage_dir(&stage)
                .unwrap_or_else(|err| panic!("stage dir mode {created:o} must open: {err}"));
            let got = dir
                .metadata()
                .expect("pinned stage metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(
                got,
                (created & 0o700) | 0o300,
                "stage dir created {created:o} must end with owner write+search only"
            );
            drop(dir);
            fs::set_permissions(&stage, fs::Permissions::from_mode(0o700))
                .expect("restore for cleanup");
        }
        let _ = fs::remove_dir_all(&base);
    }

    /// Apple targets authorize the `O_SEARCH` open with owner search, so a
    /// stage directory narrowed by a restrictive umask to `0o200` or `0o000`
    /// must have its owner write/search bits restored through the parent
    /// directory before that open. macOS/iOS runtime is not exercised on the
    /// Linux test host; this test compiles for the Apple targets only.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    #[test]
    fn open_verified_stage_dir_restores_apple_stage_before_search_open() {
        use std::os::unix::fs::PermissionsExt;

        let base =
            std::env::temp_dir().join(format!("unko-apple-stage-mode-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("base dir");
        for created in [0o000u32, 0o100, 0o200, 0o300, 0o500, 0o600, 0o700] {
            let stage = base.join(format!("stage-{created:o}"));
            fs::create_dir(&stage).expect("stage dir");
            fs::set_permissions(&stage, fs::Permissions::from_mode(created))
                .expect("chmod created stage dir");
            let dir = anchored_stage::open_verified_stage_dir(&stage)
                .unwrap_or_else(|err| panic!("stage dir mode {created:o} must open: {err}"));
            let got = dir
                .metadata()
                .expect("pinned stage metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(
                got,
                (created & 0o700) | 0o300,
                "stage dir created {created:o} must end with owner write+search only"
            );
            assert_eq!(got & 0o077, 0, "no group/other bits may be added");
            drop(dir);
            fs::set_permissions(&stage, fs::Permissions::from_mode(0o700))
                .expect("restore for cleanup");

            // A private directory replaced by a group-accessible directory is
            // rejected and the group-accessible directory is left untouched.
            let group = base.join(format!("group-{created:o}"));
            fs::create_dir(&group).expect("group dir");
            fs::set_permissions(&group, fs::Permissions::from_mode(0o755))
                .expect("chmod group dir");
            let err = match anchored_stage::open_verified_stage_dir(&group) {
                Ok(_) => panic!("group-accessible stage dir must be rejected"),
                Err(err) => err,
            };
            assert!(anchored_stage::is_unusable_error(&err), "{err}");
            assert_eq!(
                fs::metadata(&group)
                    .expect("group metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o755,
                "a group-accessible directory must not be chmod'ed"
            );
            let _ = fs::remove_dir_all(&group);
        }
        // A symlink at the stage-directory path is never followed or chmod'ed.
        let target = base.join("symlink-target");
        fs::create_dir(&target).expect("symlink target");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o200))
            .expect("chmod symlink target");
        let link = base.join("stage-link");
        std::os::unix::fs::symlink(&target, &link).expect("symlink stage dir");
        let err = match anchored_stage::open_verified_stage_dir(&link) {
            Ok(_) => panic!("symlinked stage dir must be rejected"),
            Err(err) => err,
        };
        assert!(anchored_stage::is_unusable_error(&err), "{err}");
        assert_eq!(
            fs::symlink_metadata(&link)
                .expect("link metadata")
                .file_type()
                .is_symlink(),
            true,
            "the symlink must be left in place"
        );
        assert_eq!(
            fs::metadata(&target)
                .expect("target metadata")
                .permissions()
                .mode()
                & 0o777,
            0o200,
            "the symlink target must not be chmod'ed"
        );
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).expect("restore target");
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_stage_dir_replacement_between_mkdir_and_temp_create_is_retried_safely() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-stage-dir-race");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        let target = dir.join("replacement-target");
        fs::create_dir(&target).expect("replacement target");

        let attempts = std::cell::Cell::new(0u32);
        let hook = |stage_dir: &Path| {
            let attempt = attempts.get();
            attempts.set(attempt + 1);
            match attempt {
                0 => {
                    // Replace the staging directory with a symlink to another
                    // directory: a temp created through the path would land in
                    // the target.
                    fs::remove_dir(stage_dir).expect("remove staging dir");
                    std::os::unix::fs::symlink(&target, stage_dir)
                        .expect("symlink staging dir to target");
                }
                1 => {
                    // Replace it with a group-accessible directory.
                    fs::remove_dir(stage_dir).expect("remove staging dir");
                    fs::create_dir(stage_dir).expect("replacement staging dir");
                    fs::set_permissions(stage_dir, fs::Permissions::from_mode(0o755))
                        .expect("group-accessible staging dir");
                }
                _ => {}
            }
        };

        write_slot_sidecar_with_stage_dir_hook(&meta, b"new meta", &hook)
            .expect("stage-dir replacement must be retried safely");

        assert!(
            attempts.get() >= 3,
            "hook must have sabotaged two attempts, saw {}",
            attempts.get()
        );
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        assert_eq!(
            fs::read_dir(&target).expect("read target").count(),
            0,
            "temp must never be created in the replacement target"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "staging dirs and temps must be cleaned up after retry"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_publish_uses_pinned_stage_dir_after_path_replacement() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-publish-stage-dir-race");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).expect("permissive dir");

        let observed = std::cell::RefCell::new(None);
        let observe_temp = |temp: &Path| {
            let parent = temp.parent().expect("temp parent").to_path_buf();
            let name = temp.file_name().expect("temp file name").to_os_string();
            *observed.borrow_mut() = Some((parent, name));
        };
        let pre_rename = |live: &Path| {
            assert_eq!(live, meta.as_path());
            let (stage_dir, temp_name) = observed.borrow().clone().expect("observed temp");
            let moved_aside = dir.join("moved-stage-dir");
            fs::rename(&stage_dir, &moved_aside).expect("move original staging dir aside");
            fs::create_dir(&stage_dir).expect("replacement staging dir");
            fs::write(stage_dir.join(&temp_name), b"malicious meta")
                .expect("malicious replacement temp");
        };

        write_slot_sidecar_with_hooks_and_acl_and_pre_rename(
            &meta,
            b"new meta",
            &observe_temp,
            None,
            None,
            None,
            &pre_rename,
        )
        .expect("sidecar publish must stay bound to the pinned staging directory");

        assert_eq!(
            fs::read(&meta).expect("published meta"),
            b"new meta",
            "published sidecar must be the staged bytes, not a replaced staging entry"
        );
        let mode = fs::metadata(&meta)
            .expect("meta metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640, "published sidecar must keep the staged mode");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn sidecar_late_policy_change_before_rename_is_adopted() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-late-policy");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        let late = |live: &Path| {
            assert_eq!(live, meta.as_path());
            fs::set_permissions(live, fs::Permissions::from_mode(0o600))
                .expect("tighten live sidecar mode before rename");
        };

        write_slot_sidecar_with_hooks_and_acl_and_pre_rename(
            &meta,
            b"new meta",
            &|_| {},
            None,
            None,
            None,
            &late,
        )
        .expect("late live policy change must be adopted after publish");

        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("meta metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o600,
            "late live policy change must be adopted onto the published sidecar"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "staging dir and temp must be removed after rename"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn sidecar_late_policy_adoption_rejects_replaced_published_inode() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-late-policy-replaced-inode");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        let late = |live: &Path| {
            assert_eq!(live, meta.as_path());
            fs::set_permissions(live, fs::Permissions::from_mode(0o600))
                .expect("tighten live sidecar mode before rename");
        };
        let substitute = dir.join("substitute-sidecar");
        let replace_published = |live: &Path| {
            assert_eq!(live, meta.as_path());
            fs::write(&substitute, b"substitute meta").expect("substitute contents");
            fs::set_permissions(&substitute, fs::Permissions::from_mode(0o640))
                .expect("substitute mode");
            fs::rename(&substitute, live).expect("replace published sidecar");
        };

        let err =
            write_slot_sidecar_with_rename_hooks(&meta, b"new meta", &late, &replace_published)
                .expect_err("replacing the published sidecar must refuse late policy adoption");

        assert!(
            err.to_string().contains(
                "published sidecar policy changed concurrently; refusing to overwrite it"
            ),
            "err: {err}"
        );
        assert_eq!(
            fs::read(&meta).expect("substitute contents"),
            b"substitute meta",
            "substitute published sidecar contents must be untouched"
        );
        let mode = fs::metadata(&meta)
            .expect("substitute metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o640,
            "substitute published sidecar policy must be untouched"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_late_acl_change_before_rename_is_adopted() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-late-acl");
        let probe = dir.join("acl-probe");
        fs::write(&probe, b"probe").expect("probe");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&probe)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let _ = fs::remove_file(&probe);

        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");

        let expected = dir.join("expected-acl");
        fs::write(&expected, b"expected").expect("expected fixture");
        fs::set_permissions(&expected, fs::Permissions::from_mode(0o640)).expect("expected mode");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&expected)
            .status();
        assert!(
            matches!(status, Ok(status) if status.success()),
            "setfacl must apply to the expected fixture"
        );
        let expected_acl = linux_acl::read_access_acl(&expected).expect("read expected ACL");
        let expected_mode = fs::metadata(&expected)
            .expect("expected metadata")
            .permissions()
            .mode()
            & 0o777;
        let _ = fs::remove_file(&expected);

        let late = |live: &Path| {
            assert_eq!(live, meta.as_path());
            let status = std::process::Command::new("setfacl")
                .arg("-m")
                .arg("u:12345:r--")
                .arg(live)
                .status();
            assert!(
                matches!(status, Ok(status) if status.success()),
                "setfacl must apply in the pre-rename window"
            );
        };
        write_slot_sidecar_with_hooks_and_acl_and_pre_rename(
            &meta,
            b"new meta",
            &|_| {},
            None,
            None,
            None,
            &late,
        )
        .expect("late live ACL change must be adopted after publish");

        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        assert_eq!(
            linux_acl::read_access_acl(&meta).expect("read replacement ACL"),
            expected_acl,
            "late live access ACL must be adopted onto the published sidecar"
        );
        let mode = fs::metadata(&meta)
            .expect("meta metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, expected_mode,
            "late live mode must be adopted onto the published sidecar"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn write_slot_sidecar_preserves_posix_access_acl() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-acl-copy");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&meta)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let Some(before_acl) = linux_acl::read_access_acl(&meta).expect("read source ACL") else {
            let _ = fs::remove_dir_all(dir);
            return;
        };
        let before_mode = fs::metadata(&meta)
            .expect("source metadata")
            .permissions()
            .mode()
            & 0o777;

        write_slot_sidecar(&meta, b"new meta").expect("replace sidecar with ACL copy");
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        assert_eq!(
            linux_acl::read_access_acl(&meta).expect("read replacement ACL"),
            Some(before_acl),
            "POSIX access ACL xattr must be preserved on the replacement inode"
        );
        let after_mode = fs::metadata(&meta)
            .expect("replacement metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(after_mode, before_mode, "ACL mask/mode must be preserved");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_acl_write_uses_open_temp_descriptor_after_symlink_swap() {
        let (dir, store) = temp_store("sidecar-acl-temp-fd");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&meta)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let Some(source_acl) = linux_acl::read_access_acl(&meta).expect("read source ACL") else {
            let _ = fs::remove_dir_all(dir);
            return;
        };
        let victim = dir.join("victim");
        fs::write(&victim, b"victim").expect("victim");
        let original_link = dir.join("original-temp");
        let swapped = std::cell::Cell::new(false);
        let observe_temp = |temp: &Path| {
            if !swapped.replace(true) {
                fs::hard_link(temp, &original_link).expect("link original temp inode");
                fs::remove_file(temp).expect("unlink temp path");
                std::os::unix::fs::symlink(&victim, temp).expect("symlink temp to victim");
            }
        };
        let err = write_slot_sidecar_with_hooks_and_acl(
            &meta,
            b"new meta",
            &observe_temp,
            None,
            None,
            None,
        )
        .expect_err("replaced staged temp entry must not be published");
        assert!(
            err.to_string().contains("replaced before publication"),
            "err: {err}"
        );
        assert!(
            swapped.get(),
            "observe hook must have swapped the temp path"
        );
        assert_eq!(
            fs::read(&meta).expect("live sidecar untouched"),
            b"old meta",
            "refused publish must leave the live sidecar untouched"
        );
        assert_eq!(
            linux_acl::read_access_acl(&original_link).expect("read open temp ACL"),
            Some(source_acl),
            "ACL must be applied through the open temp descriptor"
        );
        assert_eq!(
            linux_acl::read_access_acl(&victim).expect("read symlink target ACL"),
            None,
            "symlink target must not receive the sidecar ACL"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn existing_sidecar_without_acl_drops_inherited_default_acl_entries() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-acl-no-source-acl");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("mode 0640");
        let status = std::process::Command::new("setfacl")
            .arg("-d")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&dir)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let probe = dir.join("ordinary-probe");
        fs::write(&probe, b"ordinary").expect("ordinary probe");
        let probe_acl = linux_acl::read_access_acl(&probe).expect("read probe ACL");
        let _ = fs::remove_file(&probe);
        if probe_acl.is_none() {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        assert_eq!(
            linux_acl::read_access_acl(&meta).expect("read source ACL"),
            None,
            "source sidecar fixture must have no access ACL"
        );

        write_slot_sidecar(&meta, b"new meta").expect("replace sidecar without source ACL");
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("replacement metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640, "source mode must still be restored");
        assert_eq!(
            linux_acl::read_access_acl(&meta).expect("read replacement ACL"),
            None,
            "inherited default ACL named-user entry must not survive on the replacement"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_acl_copy_keeps_temp_restrictive_until_source_mode_is_restored() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-acl-order");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("mode 0640");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("g::---,m::r--")
            .arg(&meta)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let Some(source_acl) = linux_acl::read_access_acl(&meta).expect("read source ACL") else {
            let _ = fs::remove_dir_all(dir);
            return;
        };
        let source_mode = fs::metadata(&meta)
            .expect("source metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(source_mode, 0o640, "fixture mode must be 0640");

        let observed_temp_mode = std::cell::Cell::new(None);
        let write_hook = |file: &fs::File, acl: &[u8]| -> io::Result<()> {
            let mode = file.metadata()?.permissions().mode() & 0o777;
            observed_temp_mode.set(Some(mode));
            linux_acl::write_access_acl_fd(file, acl)
        };
        write_slot_sidecar_with_hooks_and_acl(
            &meta,
            b"new meta",
            &|_| {},
            None,
            None,
            Some(&write_hook),
        )
        .expect("replace sidecar with restrictive temp before ACL copy");
        assert_eq!(
            observed_temp_mode.get(),
            Some(0o600),
            "temp must stay owner-only until the ACL copy and final mode restore"
        );
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let after_mode = fs::metadata(&meta)
            .expect("replacement metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            after_mode, source_mode,
            "final source mode must be restored last"
        );
        assert_eq!(
            linux_acl::read_access_acl(&meta).expect("read replacement ACL"),
            Some(source_acl),
            "source ACL must be preserved after mode restore"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_path_swap_after_capture_refuses_replacement() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-acl-source-handle");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("mode 0640");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&meta)
            .status();
        let source_acl = matches!(status, Ok(status) if status.success())
            .then(|| linux_acl::read_access_acl(&meta).expect("read source ACL"))
            .flatten();

        let replacement = dir.join("replacement-meta");
        fs::write(&replacement, b"substituted meta").expect("replacement meta");
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o600))
            .expect("replacement mode 0600");
        let replacement_acl = if source_acl.is_some() {
            let status = std::process::Command::new("setfacl")
                .arg("-m")
                .arg("u:12346:r--")
                .arg(&replacement)
                .status();
            assert!(
                matches!(status, Ok(status) if status.success()),
                "setfacl must work on the replacement fixture"
            );
            linux_acl::read_access_acl(&replacement).expect("read replacement ACL")
        } else {
            None
        };
        let replacement_mode = fs::metadata(&replacement)
            .expect("replacement metadata")
            .permissions()
            .mode()
            & 0o777;

        let swapped = std::cell::Cell::new(false);
        let read_hook = |file: &fs::File| -> io::Result<Option<Vec<u8>>> {
            if !swapped.replace(true) {
                // Atomically replace the sidecar path with a different inode
                // after the source handle has been captured. The ACL read
                // still comes from the captured handle, but the replacement
                // must be refused because the live path changed.
                fs::rename(&replacement, &meta)?;
            }
            linux_acl::read_access_acl_fd(file)
        };

        let err = write_slot_sidecar_with_hooks_and_acl(
            &meta,
            b"new meta",
            &|_| {},
            None,
            Some(&read_hook),
            None,
        )
        .expect_err("a path swap after capture must refuse replacement");
        assert!(
            err.to_string().contains("changed before replacement"),
            "err: {err}"
        );
        assert!(swapped.get(), "read hook must have swapped the path");
        assert_eq!(
            fs::read(&meta).expect("swapped live sidecar"),
            b"substituted meta",
            "swapped live sidecar contents must be preserved"
        );
        let after_mode = fs::metadata(&meta)
            .expect("replacement metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            after_mode, replacement_mode,
            "swapped live sidecar mode must be preserved"
        );
        assert_eq!(
            linux_acl::read_access_acl(&meta).expect("read live ACL"),
            replacement_acl,
            "swapped live sidecar ACL must be preserved"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "staged temp must be removed when replacement is refused"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_policy_change_after_capture_refuses_replacement() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-policy-change");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("mode 0640");

        let tightened = std::cell::Cell::new(false);
        let observe = |_temp: &Path| {
            fs::set_permissions(&meta, fs::Permissions::from_mode(0o600))
                .expect("tighten live sidecar mode");
            tightened.set(true);
        };
        let err = write_slot_sidecar_with_observer(&meta, b"new meta", &observe)
            .expect_err("policy change after capture must refuse replacement");
        assert!(
            err.to_string().contains("changed before replacement"),
            "err: {err}"
        );
        assert!(tightened.get(), "hook must have tightened the live sidecar");
        assert_eq!(
            fs::read(&meta).expect("live sidecar"),
            b"old meta",
            "live sidecar contents must be preserved"
        );
        let mode = fs::metadata(&meta)
            .expect("live metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "tightened live mode must be preserved");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "staged temp must be removed when replacement is refused"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_capture_propagates_non_not_found_metadata_error() {
        let (dir, _store) = temp_store("sidecar-capture-error");
        let blocker = dir.join("blocker");
        fs::write(&blocker, b"regular").expect("blocker");
        let nested = blocker.join("meta");

        let err = ExistingSidecarPolicy::capture(&nested)
            .expect_err("non-NotFound metadata error must propagate");
        assert_eq!(
            err.kind(),
            io::ErrorKind::NotADirectory,
            "unexpected capture error: {err}"
        );
        let write_err = write_slot_sidecar(&nested, b"new meta")
            .expect_err("write must fail on a non-NotFound metadata error");
        assert!(!write_err.to_string().is_empty());
        assert_eq!(fs::read(&blocker).expect("blocker"), b"regular");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "no sidecar temp may be created"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_acl_read_failure_falls_back_in_place_and_preserves_acl() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-acl-read-fallback");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&meta)
            .status();
        let before_acl = matches!(status, Ok(status) if status.success())
            .then(|| linux_acl::read_access_acl(&meta).expect("read source ACL"))
            .flatten();
        let before_mode = fs::metadata(&meta)
            .expect("source metadata")
            .permissions()
            .mode()
            & 0o777;
        let read_hook = |_: &fs::File| -> io::Result<Option<Vec<u8>>> {
            Err(io::Error::other("injected ACL read failure"))
        };
        let write_hook = |_: &fs::File, _: &[u8]| -> io::Result<()> {
            panic!("ACL write hook must not run on read failure")
        };

        write_slot_sidecar_with_hooks_and_acl(
            &meta,
            b"new meta",
            &|_| {},
            None,
            Some(&read_hook),
            Some(&write_hook),
        )
        .expect("ACL read failure must fall back in place");
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let after_mode = fs::metadata(&meta)
            .expect("new metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            after_mode, before_mode,
            "in-place fallback must preserve mode"
        );
        if let Some(before) = before_acl {
            assert_eq!(
                linux_acl::read_access_acl(&meta).expect("read new ACL"),
                Some(before),
                "in-place fallback must preserve ACL"
            );
        }
        let linked = store.meta_path(1);
        fs::write(&linked, b"linked old").expect("linked old");
        let backup = dir.join("linked.backup");
        fs::hard_link(&linked, &backup).expect("hard link backup");
        let err = write_slot_sidecar_with_hooks_and_acl(
            &linked,
            b"new linked",
            &|_| {},
            None,
            Some(&read_hook),
            Some(&write_hook),
        )
        .expect_err("hard-linked sidecar must refuse ACL read fallback");
        assert!(err.to_string().contains("injected ACL read failure"));
        assert_eq!(fs::read(&linked).expect("linked live"), b"linked old");
        assert_eq!(fs::read(&backup).expect("linked backup"), b"linked old");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "temp files must be cleaned up"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_in_place_fallback_refuses_replaced_sidecar_identity() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-in-place-identity");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("mode 0640");

        let replacement = dir.join("replacement-meta");
        fs::write(&replacement, b"replacement meta payload").expect("replacement meta");
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o600))
            .expect("replacement mode 0600");
        let replacement_acl = {
            let status = std::process::Command::new("setfacl")
                .arg("-m")
                .arg("u:12346:r--")
                .arg(&replacement)
                .status();
            matches!(status, Ok(status) if status.success())
                .then(|| linux_acl::read_access_acl(&replacement).expect("read replacement ACL"))
                .flatten()
        };
        let replacement_mode = fs::metadata(&replacement)
            .expect("replacement metadata")
            .permissions()
            .mode()
            & 0o777;
        let swapped = std::cell::Cell::new(false);
        let read_hook = |file: &fs::File| -> io::Result<Option<Vec<u8>>> {
            if !swapped.replace(true) {
                // Atomically replace the sidecar path with a different inode
                // after the policy captured the original, then force the
                // in-place fallback through an ACL read failure.
                fs::rename(&replacement, &meta)?;
                return Err(io::Error::other("injected ACL read failure"));
            }
            linux_acl::read_access_acl_fd(file)
        };

        let err = write_slot_sidecar_with_hooks_and_acl(
            &meta,
            b"new meta",
            &|_| {},
            None,
            Some(&read_hook),
            None,
        )
        .expect_err("in-place fallback must refuse a replaced sidecar inode");
        assert!(
            err.to_string().contains("changed before replacement"),
            "err: {err}"
        );
        assert!(swapped.get(), "read hook must have swapped the path");
        assert_eq!(
            fs::read(&meta).expect("replacement stays live"),
            b"replacement meta payload",
            "replacement contents must not be truncated"
        );
        let mode = fs::metadata(&meta)
            .expect("replacement metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, replacement_mode, "replacement mode must be preserved");
        assert_eq!(
            linux_acl::read_access_acl(&meta).expect("read replacement ACL"),
            replacement_acl,
            "replacement ACL must be preserved"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "no sidecar temp may remain"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sidecar_acl_apply_failure_falls_back_in_place_and_preserves_acl() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-acl-apply-fallback");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&meta)
            .status();
        let before_acl = matches!(status, Ok(status) if status.success())
            .then(|| linux_acl::read_access_acl(&meta).expect("read source ACL"))
            .flatten();
        let before_mode = fs::metadata(&meta)
            .expect("source metadata")
            .permissions()
            .mode()
            & 0o777;
        let read_hook =
            |_: &fs::File| -> io::Result<Option<Vec<u8>>> { Ok(Some(vec![1, 2, 3, 4])) };
        let write_hook = |_: &fs::File, _: &[u8]| -> io::Result<()> {
            Err(io::Error::other("injected ACL apply failure"))
        };

        write_slot_sidecar_with_hooks_and_acl(
            &meta,
            b"new meta",
            &|_| {},
            None,
            Some(&read_hook),
            Some(&write_hook),
        )
        .expect("ACL apply failure must fall back in place");
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let after_mode = fs::metadata(&meta)
            .expect("new metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            after_mode, before_mode,
            "in-place fallback must preserve mode"
        );
        if let Some(before) = before_acl {
            assert_eq!(
                linux_acl::read_access_acl(&meta).expect("read new ACL"),
                Some(before),
                "in-place fallback must preserve ACL"
            );
        }
        let linked = store.meta_path(1);
        fs::write(&linked, b"linked old").expect("linked old");
        let backup = dir.join("linked.backup");
        fs::hard_link(&linked, &backup).expect("hard link backup");
        let err = write_slot_sidecar_with_hooks_and_acl(
            &linked,
            b"new linked",
            &|_| {},
            None,
            Some(&read_hook),
            Some(&write_hook),
        )
        .expect_err("hard-linked sidecar must refuse ACL apply fallback");
        assert!(err.to_string().contains("injected ACL apply failure"));
        assert_eq!(fs::read(&linked).expect("linked live"), b"linked old");
        assert_eq!(fs::read(&backup).expect("linked backup"), b"linked old");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "temp files must be cleaned up"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn new_sidecar_matches_ordinary_new_file_mode() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-new-policy");
        let probe = dir.join("ordinary-probe");
        fs::write(&probe, b"ordinary").expect("ordinary probe");
        let ordinary_mode = fs::metadata(&probe)
            .expect("ordinary metadata")
            .permissions()
            .mode()
            & 0o777;
        let _ = fs::remove_file(&probe);
        let meta = store.meta_path(0);
        write_slot_sidecar(&meta, b"new meta").expect("write new sidecar");
        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("new sidecar metadata")
            .permissions()
            .mode()
            & 0o777;
        if ordinary_mode != 0o600 {
            assert_eq!(
                mode, ordinary_mode,
                "new sidecar must use ordinary new-file creation mode"
            );
        } else {
            // Process umask is already owner-only; policy match is trivially safe.
            assert_eq!(mode, 0o600);
        }
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "probe and temp files must be cleaned up"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn new_sidecar_falls_back_to_random_probe_names_when_fixed_probes_occupied() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-probe-fallback");
        let ordinary_probe = dir.join("ordinary-probe");
        fs::write(&ordinary_probe, b"ordinary").expect("ordinary probe");
        let ordinary_mode = fs::metadata(&ordinary_probe)
            .expect("ordinary metadata")
            .permissions()
            .mode()
            & 0o777;
        let _ = fs::remove_file(&ordinary_probe);
        let meta = store.meta_path(0);
        let hash = raw_basename_hash(&meta);
        let mut occupied = Vec::new();
        for attempt in 0..64u32 {
            let path = dir.join(format!(".unko-sidecar-{hash:016x}.probe{attempt}"));
            fs::write(&path, format!("occupied {attempt}")).expect("occupy probe name");
            occupied.push(path);
        }

        write_slot_sidecar(&meta, b"new meta")
            .expect("new sidecar must fall back past occupied probe names");

        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("new sidecar metadata")
            .permissions()
            .mode()
            & 0o777;
        if ordinary_mode != 0o600 {
            assert_eq!(
                mode, ordinary_mode,
                "new sidecar must use ordinary new-file creation mode"
            );
        } else {
            assert_eq!(mode, 0o600);
        }
        for (attempt, path) in occupied.iter().enumerate() {
            assert_eq!(
                fs::read(path).expect("occupied probe contents"),
                format!("occupied {attempt}").as_bytes(),
                "occupied probe entry must stay untouched"
            );
        }
        let mut entries: Vec<String> = fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".unko-sidecar-"))
            .collect();
        entries.sort();
        let mut expected: Vec<String> = occupied
            .iter()
            .map(|path| {
                path.file_name()
                    .expect("occupied probe name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        expected.sort();
        assert_eq!(
            entries, expected,
            "fallback probe and staging entries must be cleaned up"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_update_falls_back_to_random_stage_names_when_fixed_stages_occupied() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-stage-fallback");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        let hash = raw_basename_hash(&meta);
        let mut occupied = Vec::new();
        for attempt in 0..64u32 {
            let path = dir.join(format!(".unko-sidecar-{hash:016x}.stage{attempt}"));
            fs::create_dir(&path).expect("occupy stage name");
            occupied.push(path);
        }

        write_slot_sidecar(&meta, b"new meta")
            .expect("sidecar update must fall back past occupied stage names");

        assert_eq!(fs::read(&meta).expect("new meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("new sidecar metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640, "replacement must preserve old sidecar mode");
        for path in &occupied {
            assert!(path.is_dir(), "occupied stage entry must remain");
            assert_eq!(
                fs::read_dir(path).expect("read occupied stage dir").count(),
                0,
                "occupied stage directory must stay empty"
            );
        }
        let mut entries: Vec<String> = fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".unko-sidecar-"))
            .collect();
        entries.sort();
        let mut expected: Vec<String> = occupied
            .iter()
            .map(|path| {
                path.file_name()
                    .expect("occupied stage name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        expected.sort();
        assert_eq!(
            entries, expected,
            "fallback staging dir and temp must be cleaned up"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn new_sidecar_inherits_directory_default_acl_policy() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-new-default-acl");
        let status = std::process::Command::new("setfacl")
            .arg("-d")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&dir)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let probe = dir.join("ordinary-probe");
        fs::write(&probe, b"ordinary").expect("ordinary probe");
        let Some(ordinary_acl) = linux_acl::read_access_acl(&probe).expect("read probe ACL") else {
            let _ = fs::remove_file(&probe);
            let _ = fs::remove_dir_all(dir);
            return;
        };
        let ordinary_mode = fs::metadata(&probe)
            .expect("probe metadata")
            .permissions()
            .mode()
            & 0o777;
        let _ = fs::remove_file(&probe);

        let meta = store.meta_path(0);
        write_slot_sidecar(&meta, b"new meta").expect("write new sidecar");
        let mode = fs::metadata(&meta)
            .expect("new metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, ordinary_mode,
            "new sidecar mode must match ordinary new-file default-ACL mode"
        );
        assert_eq!(
            linux_acl::read_access_acl(&meta).expect("read new sidecar ACL"),
            Some(ordinary_acl),
            "new sidecar must inherit directory default ACL policy"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "probe and temp files must be cleaned up"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn sidecar_fingerprint_matches_checks_length_before_content() {
        let (dir, _store) = temp_store("sidecar-fingerprint-match");
        let path = dir.join("sidecar");
        fs::write(&path, b"good").expect("write sidecar");
        let expected = SidecarFingerprint {
            len: 4,
            hash: fnv1a_hash(b"good"),
        };
        assert!(sidecar_fingerprint_matches(&path, expected).expect("matching sidecar"));

        let short = dir.join("short");
        fs::write(&short, b"goo").expect("write short");
        assert!(!sidecar_fingerprint_matches(&short, expected).expect("short mismatch"));
        assert_eq!(
            fs::read(&short).expect("short bytes"),
            b"goo",
            "mismatched sidecar bytes must remain untouched"
        );

        let other = dir.join("other");
        fs::write(&other, b"evil").expect("write other");
        assert!(!sidecar_fingerprint_matches(&other, expected).expect("content mismatch"));
        assert_eq!(fs::read(&other).expect("other bytes"), b"evil");

        assert!(
            !sidecar_fingerprint_matches(&dir.join("absent"), expected).expect("absent sidecar"),
            "a missing sidecar does not match"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn sidecar_fingerprint_rejects_oversized_sidecar() {
        let (dir, store) = temp_store("sidecar-fingerprint-oversized");
        let thumb = store.thumb_path(0);
        let normal = b"legacy thumbnail".to_vec();
        fs::write(&thumb, &normal).expect("normal thumb");
        let fp = sidecar_fingerprint(&thumb)
            .expect("normal sidecar fingerprint")
            .expect("normal sidecar present");
        assert_eq!(fp.len, normal.len() as u64);
        assert_eq!(fp.hash, fnv1a_hash(&normal));

        {
            let file = fs::File::create(&thumb).expect("oversized thumb");
            file.set_len(SIDECAR_FINGERPRINT_MAX_BYTES + 1)
                .expect("set sparse oversized length");
        }
        let err = sidecar_fingerprint(&thumb).expect_err("oversized sidecar must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let message = err.to_string();
        assert!(
            message.contains("too large") && message.contains("fingerprint limit"),
            "error must name the size bound: {message}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn sidecar_fingerprint_matches_rejects_oversized_expected() {
        let (dir, _store) = temp_store("sidecar-fingerprint-expected-oversized");
        let path = dir.join("oversized");
        let oversized_len = SIDECAR_FINGERPRINT_MAX_BYTES + 1;
        {
            let file = fs::File::create(&path).expect("oversized sidecar");
            file.set_len(oversized_len).expect("set sparse length");
        }
        let expected = SidecarFingerprint {
            len: oversized_len,
            hash: fnv1a_hash(&vec![0u8; oversized_len as usize]),
        };
        assert!(
            !sidecar_fingerprint_matches(&path, expected)
                .expect("oversized expected fingerprint must not error"),
            "a marker demanding an oversized read must not match"
        );
        let _ = fs::remove_dir_all(dir);
    }

    struct CountingReader {
        inner: std::io::Cursor<Vec<u8>>,
        bytes_read: std::cell::Cell<usize>,
    }

    impl Read for CountingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let read = self.inner.read(buf)?;
            self.bytes_read.set(self.bytes_read.get() + read);
            Ok(read)
        }
    }

    #[test]
    fn reader_fingerprint_matches_bounds_reads_after_expected_length() {
        let expected = SidecarFingerprint {
            len: 4,
            hash: fnv1a_hash(b"good"),
        };
        let mut grown = CountingReader {
            inner: std::io::Cursor::new(b"goodXYZ12345678".to_vec()),
            bytes_read: std::cell::Cell::new(0),
        };
        assert!(
            !reader_fingerprint_matches(&mut grown, expected).expect("grown mismatch"),
            "a grown sidecar must not match"
        );
        assert_eq!(
            grown.bytes_read.get(),
            5,
            "must read at most expected.len + 1 bytes"
        );

        let mut exact = CountingReader {
            inner: std::io::Cursor::new(b"good".to_vec()),
            bytes_read: std::cell::Cell::new(0),
        };
        assert!(reader_fingerprint_matches(&mut exact, expected).expect("exact match"));
        assert_eq!(exact.bytes_read.get(), 4);
    }

    struct EndlessReader {
        bytes_read: std::cell::Cell<usize>,
    }

    impl Read for EndlessReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let limit = SIDECAR_FINGERPRINT_MAX_BYTES as usize;
            let read = self.bytes_read.get();
            assert!(
                read <= limit,
                "reader_fingerprint must not read beyond limit + 1 bytes"
            );
            let want = buf.len().min(limit + 1 - read);
            for byte in &mut buf[..want] {
                *byte = 0;
            }
            self.bytes_read.set(read + want);
            Ok(want)
        }
    }

    #[test]
    fn reader_fingerprint_bounds_reads_at_sidecar_limit() {
        let mut endless = EndlessReader {
            bytes_read: std::cell::Cell::new(0),
        };
        let err = reader_fingerprint(&mut endless).expect_err("oversized stream must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let message = err.to_string();
        assert!(
            message.contains("too large") && message.contains("fingerprint limit"),
            "error must name the size bound: {message}"
        );
        assert_eq!(
            endless.bytes_read.get(),
            SIDECAR_FINGERPRINT_MAX_BYTES as usize + 1,
            "reader_fingerprint must read at most limit + 1 bytes"
        );
    }

    #[cfg(unix)]
    #[test]
    fn has_thumb_ignores_symlink_to_regular_file() {
        use std::os::unix::fs::symlink;

        let (dir, store) = temp_store("has-thumb-symlink");
        fs::write(store.state_path(0), b"state").expect("state");
        let victim = dir.join("victim-thumb");
        fs::write(&victim, b"victim thumb bytes").expect("victim thumb");
        symlink(&victim, store.thumb_path(0)).expect("symlink thumb");

        let info = store.info(0);
        assert!(
            !info.has_thumb,
            "symlink thumbnail must not be reported as present"
        );
        assert!(info.exists);
        assert!(victim.exists(), "symlink target must remain untouched");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn sidecar_ownership_policy_failure_falls_back_in_place_for_single_link() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("sidecar-ownership-fallback");
        let meta = store.meta_path(0);
        fs::write(&meta, b"old meta").expect("old meta");
        fs::set_permissions(&meta, fs::Permissions::from_mode(0o640)).expect("old mode");
        let deny = |_: &fs::File| {
            Err(wrap_sidecar_ownership_error(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulated fchown denial",
            )))
        };

        write_slot_sidecar_with_hooks(&meta, b"new meta", &|_| {}, Some(&deny))
            .expect("single-link sidecar must fall back in place after fchown denial");
        assert_eq!(fs::read(&meta).expect("meta"), b"new meta");
        let mode = fs::metadata(&meta)
            .expect("meta metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640, "in-place fallback must preserve mode");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "restrictive temp must be removed before fallback"
        );

        let linked = store.meta_path(1);
        fs::write(&linked, b"linked old").expect("linked old");
        let backup = dir.join("linked.backup");
        fs::hard_link(&linked, &backup).expect("hard link backup");
        let err = write_slot_sidecar_with_hooks(&linked, b"new linked", &|_| {}, Some(&deny))
            .expect_err("hard-linked sidecar must refuse in-place fallback");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&linked).expect("linked live"), b"linked old");
        assert_eq!(fs::read(&backup).expect("linked backup"), b"linked old");
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .contains(".unko-sidecar-")
                }),
            "restrictive temp must be removed on hard-link refusal"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_in_place_sidecar_write_restores_and_reports_possible_corruption() {
        let (dir, store) = temp_store("sidecar-in-place-rollback");
        let meta = store.meta_path(0);
        let original = b"original metadata payload".to_vec();
        fs::write(&meta, &original).expect("original meta");

        let captured = ExistingSidecarPolicy::capture(&meta).expect("capture policy");
        let identity = InPlaceSidecarIdentity::from_policy(&captured);
        let err = write_slot_sidecar_in_place_with_writer(
            &meta,
            b"replacement contents",
            &identity,
            |file, bytes| {
                file.write_all(&bytes[..4])?;
                Err(io::Error::other("injected in-place write failure"))
            },
        )
        .expect_err("injected in-place write failure must be reported");
        let message = err.to_string();
        assert!(
            message.contains("sidecar may be corrupted or incomplete"),
            "error must report corruption possibility: {message}"
        );
        assert!(
            message.contains("previous contents restored best-effort"),
            "error must describe restoration attempt: {message}"
        );
        assert_eq!(
            fs::read(&meta).expect("restored meta"),
            original,
            "restore must seek to offset 0 and restore original length"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn oversized_in_place_sidecar_is_not_snapshotted() {
        let (dir, store) = temp_store("sidecar-in-place-oversized");
        let meta = store.meta_path(0);
        let oversized_len = IN_PLACE_SIDECAR_SNAPSHOT_MAX_BYTES as u64 + 1;
        {
            let file = fs::File::create(&meta).expect("oversized meta");
            file.set_len(oversized_len).expect("set oversized length");
        }
        let captured = ExistingSidecarPolicy::capture(&meta).expect("capture policy");
        let identity = InPlaceSidecarIdentity::from_policy(&captured);
        write_slot_sidecar_in_place_with_writer(
            &meta,
            b"replacement contents",
            &identity,
            |file, bytes| file.write_all(bytes),
        )
        .expect("oversized in-place rewrite must succeed");
        assert_eq!(
            fs::read(&meta).expect("rewritten meta"),
            b"replacement contents"
        );

        {
            let file = fs::File::create(&meta).expect("oversized meta again");
            file.set_len(oversized_len).expect("set oversized length");
        }
        let captured = ExistingSidecarPolicy::capture(&meta).expect("capture policy");
        let identity = InPlaceSidecarIdentity::from_policy(&captured);
        let err = write_slot_sidecar_in_place_with_writer(
            &meta,
            b"replacement contents",
            &identity,
            |file, bytes| {
                file.write_all(&bytes[..4])?;
                Err(io::Error::other(
                    "injected oversized in-place write failure",
                ))
            },
        )
        .expect_err("injected oversized in-place write failure must be reported");
        let message = err.to_string();
        assert!(
            message.contains("previous contents could not be saved for restoration"),
            "oversized snapshot skip must be reported: {message}"
        );
        assert!(
            message.contains("sidecar may be corrupted or incomplete"),
            "error must report corruption possibility: {message}"
        );
        assert_eq!(
            fs::read(&meta).expect("partial meta"),
            b"repl",
            "oversized previous contents must not be restored"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn names_are_defaulted_trimmed_and_limited() {
        assert_eq!(default_slot_name(3), "Slot 3");
        assert_eq!(
            sanitize_slot_name("  before   boss  "),
            Some("before boss".into())
        );
        assert_eq!(sanitize_slot_name("a\tb\nc"), Some("a b c".into()));
        assert_eq!(sanitize_slot_name("  \t "), None);
        assert_eq!(
            sanitize_slot_name(&"x".repeat(60))
                .expect("name")
                .chars()
                .count(),
            40
        );
        assert_eq!(
            sanitize_slot_name("ends   ").as_deref(),
            Some("ends"),
            "trailing whitespace must not survive"
        );
    }

    #[test]
    fn metadata_round_trips_and_tolerates_junk() {
        let meta = SlotMeta {
            name: "Before boss".into(),
            frame: 12_345,
            saved_unix: 1_760_000_000,
        };
        assert_eq!(SlotMeta::from_text(&meta.to_text()), meta);
        let parsed = SlotMeta::from_text(
            "# comment\ngarbage\nname=  Two   words \nframe=nope\nsaved=42\nunknown=1\n",
        );
        assert_eq!(parsed.name, "Two words");
        assert_eq!(parsed.frame, 0);
        assert_eq!(parsed.saved_unix, 42);
    }

    #[test]
    fn list_reports_state_metadata_and_thumbnail() {
        let (dir, store) = temp_store("list");
        fs::write(store.state_path(2), vec![0u8; 1234]).expect("state");
        fs::write(store.thumb_path(2), vec![0u8; 64 * 60 * 4]).expect("thumb");
        store
            .write_meta(
                2,
                &SlotMeta {
                    name: "  Mid-game  ".into(),
                    frame: 99,
                    saved_unix: 1_700_000_000,
                },
            )
            .expect("meta");
        let slots = store.list();
        assert_eq!(slots.len(), usize::from(SLOT_COUNT));
        let slot = &slots[2];
        assert!(slot.exists);
        assert_eq!(slot.name, "Mid-game");
        assert_eq!(slot.frame, 99);
        assert_eq!(slot.saved_unix, 1_700_000_000);
        assert_eq!(slot.bytes, 1234);
        assert!(slot.has_thumb);
        assert!(!slots[0].exists);
        assert_eq!(slots[0].name, "Slot 0");
        assert_eq!(slots[0].bytes, 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_removes_all_three_files() {
        let (dir, store) = temp_store("delete");
        fs::write(store.state_path(1), b"state").expect("state");
        fs::write(store.thumb_path(1), b"thumb").expect("thumb");
        fs::write(store.meta_path(1), b"meta").expect("meta");
        store.delete(1).expect("delete");
        assert!(!store.state_path(1).exists());
        assert!(!store.thumb_path(1).exists());
        assert!(!store.meta_path(1).exists());
        // A second delete is a no-op.
        store.delete(1).expect("repeat delete");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_keeps_mixed_case_marker_until_sidecar_failure_retries() {
        let dir =
            std::env::temp_dir().join(format!("unko-delete-mixed-case-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let store = SlotStore::new(&dir, "Game.nes", "Core");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        assert!(marker.exists(), "canonical mixed-case marker exists");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        fs::create_dir(store.thumb_path(0)).expect("blocking thumb dir");

        store
            .delete(0)
            .expect_err("thumb directory must fail the first delete");
        assert!(
            store.state_path(0).exists(),
            "state must stay when sidecar removal fails"
        );
        assert!(
            marker.exists(),
            "recoverable marker must stay after a partial delete failure"
        );
        assert!(store.meta_path(0).exists(), "sidecars stay until retried");

        fs::remove_dir(store.thumb_path(0)).expect("remove blocking dir");
        let diagnostic = store.delete_with_diagnostic(0).expect("retry delete");
        assert_public_delete_retirement(
            diagnostic,
            marker.exists(),
            "mixed-case marker retry delete",
        );
        if directory_sync_supported() {
            assert!(!marker.exists());
            let fallback_marker = store.cleanup_marker_path(0);
            assert!(!fallback_marker.exists());
        }
        assert!(!store.meta_path(0).exists());
        assert!(!store.has_retirement_tombstone(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reconcile_finds_mixed_case_marker_after_state_disappears() {
        let dir =
            std::env::temp_dir().join(format!("unko-reconcile-mixed-case-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let store = SlotStore::new(&dir, "Game.nes", "Core");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        assert!(
            marker.exists(),
            "mixed-case marker exists under its raw hash"
        );

        fs::remove_file(store.state_path(0)).expect("state disappears");
        let calls = std::cell::Cell::new(0u32);
        assert!(
            store
                .reconcile_cleanup_marker_with_sync(0, |_| {
                    calls.set(calls.get() + 1);
                    Ok(())
                })
                .expect("reconcile must find the raw-basename marker"),
            "mixed-case marker must still be retired after the state disappears"
        );
        assert!(!marker.exists(), "marker must be retired");
        assert!(
            calls.get() >= 2,
            "durable marker retirement must sync the directory, got {}",
            calls.get()
        );
        assert!(
            !store.thumb_path(0).exists() && !store.meta_path(0).exists(),
            "absent-state reconciliation must remove matching legacy sidecars"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reconcile_missing_case_alias_does_not_consume_other_marker_or_tombstone() {
        let dir = std::env::temp_dir().join(format!("unko-reconcile-alias-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let lower = SlotStore::new(&dir, "game.nes", "core");
        let upper = SlotStore::new(&dir, "Game.nes", "Core");
        fs::write(lower.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(lower.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(lower.meta_path(0), b"name=Legacy\n").expect("meta");
        lower
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = lower.cleanup_marker_path(0);
        let tombstone = lower.cleanup_retirement_tombstone_path(0);
        lower
            .restore_cleanup_marker(0, &tombstone, &fs::read(&marker).expect("marker bytes"))
            .expect("trusted tombstone");

        if fs::symlink_metadata(upper.state_path(0)).is_err() {
            let calls = std::cell::Cell::new(0u32);
            assert!(
                !upper
                    .reconcile_cleanup_marker_with_sync(0, |_| {
                        calls.set(calls.get() + 1);
                        Ok(())
                    })
                    .expect("missing alias reconcile"),
                "a differently-cased missing alias must not consume another slot's records"
            );
            assert_eq!(calls.get(), 0, "unowned alias must not sync the directory");
            assert!(marker.exists(), "other slot's marker must stay");
            assert!(tombstone.exists(), "other slot's tombstone must stay");
            assert!(lower.thumb_path(0).exists());
            assert!(lower.meta_path(0).exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_removes_sidecars_before_state_unlink_failure() {
        let (dir, store) = temp_store("delete-state-fail");
        fs::create_dir(store.state_path(0)).expect("state directory");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        store
            .delete(0)
            .expect_err("state directory must fail removal after sidecars");
        assert!(store.state_path(0).is_dir());
        assert!(
            marker.exists(),
            "marker must remain while state unlink fails"
        );
        assert!(
            !store.thumb_path(0).exists() && !store.meta_path(0).exists(),
            "sidecars must be removed before state"
        );

        fs::remove_dir(store.state_path(0)).expect("remove state dir");
        let diagnostic = store.delete_with_diagnostic(0).expect("retry delete");
        assert_public_delete_retirement(diagnostic, marker.exists(), "state unlink retry delete");
        assert!(!store.state_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_sidecar_failure_keeps_state_and_marker() {
        let (dir, store) = temp_store("delete-sidecar-fail");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::create_dir(store.thumb_path(0)).expect("blocking thumb dir");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        store
            .delete_with_sync_and_open(
                0,
                |_| panic!("sidecar removal failure must abort before sync"),
                open_regular_file,
                true,
            )
            .expect_err("blocking thumb directory must fail delete");
        assert!(store.state_path(0).exists(), "state must remain intact");
        assert!(marker.exists(), "marker must remain intact");
        assert!(store.thumb_path(0).is_dir());
        assert!(store.meta_path(0).exists(), "meta must remain untouched");
        assert!(!store.has_retirement_tombstone(0));

        fs::remove_dir(store.thumb_path(0)).expect("remove blocking dir");
        let diagnostic = store
            .delete_with_sync_and_open(0, |_| Ok(()), open_regular_file, true)
            .expect("retry delete");
        assert_eq!(diagnostic, None);
        assert!(!store.state_path(0).exists());
        assert!(!marker.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_with_marker_retires_cleanup_record_durably() {
        let (dir, store) = temp_store("delete-marker-durable");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        // Fail the durable sync that must follow state/sidecar removal. The
        // live data is already gone, so deletion succeeds with a pending
        // cleanup diagnostic and the marker stays so a crash cannot leave
        // sidecars without it.
        let diagnostic = store
            .delete_with_sync_and_open(
                0,
                |_| Err(io::Error::other("delete dir sync failed")),
                open_regular_file,
                true,
            )
            .expect("data deletion must not be reported as failed")
            .expect("pending cleanup diagnostic");
        assert!(
            diagnostic.contains("pending cleanup retirement"),
            "diagnostic: {diagnostic}"
        );
        assert!(!store.state_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(
            marker.exists(),
            "marker must stay until retirement is durable"
        );
        assert!(!store.has_retirement_tombstone(0));

        // Retry with working sync retires the marker through the tombstone
        // protocol and leaves no tombstone behind.
        let diagnostic = store
            .delete_with_sync_and_open(0, |_| Ok(()), open_regular_file, true)
            .expect("retry delete");
        assert_eq!(diagnostic, None);
        assert!(!marker.exists());
        assert!(!store.has_retirement_tombstone(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_without_directory_sync_keeps_cleanup_marker_pending() {
        let (dir, store) = temp_store("delete-no-dir-sync");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        let diagnostic = store
            .delete_with_sync_and_open(0, |_| Ok(()), open_regular_file, false)
            .expect("data deletion must not be reported as failed")
            .expect("pending cleanup diagnostic");
        assert!(
            diagnostic.contains("directory sync unsupported"),
            "diagnostic: {diagnostic}"
        );
        assert!(!store.state_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(
            marker.exists(),
            "marker must stay pending when deletion durability cannot be confirmed"
        );
        assert!(store.has_pending_cleanup_work(0));
        assert!(!store.has_retirement_tombstone(0));

        // On a directory-sync platform the retry retires the marker durably.
        let diagnostic = store
            .delete_with_sync_and_open(0, |_| Ok(()), open_regular_file, true)
            .expect("retry delete");
        assert_eq!(diagnostic, None);
        assert!(!marker.exists());
        assert!(!store.has_retirement_tombstone(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_ignores_unreadable_cleanup_candidate_and_removes_owned_record() {
        use std::cell::Cell;

        let (dir, store) = temp_store("delete-unreadable-cleanup");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let marker_bytes = fs::read(&marker).expect("marker bytes");
        let owned_tombstone = store.cleanup_retirement_tombstone_path(0);
        write_restricted_fixture(&owned_tombstone, &marker_bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&owned_tombstone, fs::Permissions::from_mode(0o600))
                .expect("chmod tombstone");
        }

        // The marker still looks trusted, but opening it fails like a foreign
        // unreadable cleanup record. That must not block deleting the slot's
        // data or retiring its owned tombstone; the unreadable record stays.
        let injected = Cell::new(false);
        let diagnostic = store
            .delete_with_sync_and_open(
                0,
                |_| Ok(()),
                |path| {
                    if path == marker {
                        injected.set(true);
                        Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "unreadable foreign cleanup marker",
                        ))
                    } else {
                        open_regular_file(path)
                    }
                },
                true,
            )
            .expect("unreadable cleanup candidate must not block delete");
        assert!(injected.get(), "marker open error must be exercised");
        assert_eq!(diagnostic, None);
        assert!(!store.state_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(!owned_tombstone.exists(), "owned tombstone must be retired");
        assert!(
            marker.exists(),
            "unreadable foreign marker must be left untouched"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_final_tombstone_sync_failure_leaves_tombstone_for_reconcile() {
        let dir = std::env::temp_dir().join(format!(
            "unko-slots-tombstone-durable-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let store = SlotStore::new(&dir, "game.nes", "nes_accuracy_core");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        // Let the post-unlink data sync and marker retirement sync succeed,
        // then fail the sync after the tombstone is removed. The restored
        // trusted tombstone must remain and block later writes until cleared.
        let calls = std::cell::Cell::new(0u32);
        let diagnostic = store
            .delete_with_sync_and_open(
                0,
                |_| {
                    calls.set(calls.get() + 1);
                    if calls.get() == 3 {
                        Err(io::Error::other("tombstone dir sync failed"))
                    } else {
                        Ok(())
                    }
                },
                open_regular_file,
                true,
            )
            .expect("data deletion must not be reported as failed")
            .expect("pending cleanup diagnostic");
        assert_eq!(
            calls.get(),
            3,
            "data sync, marker retirement sync, then failing post-tombstone sync"
        );
        assert!(
            diagnostic.contains("cleanup marker retirement pending"),
            "diagnostic: {diagnostic}"
        );
        assert!(!store.state_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(!marker.exists());
        assert!(
            store.has_retirement_tombstone(0),
            "tombstone must remain after the failed final sync"
        );

        // Reconciliation clears the durable retirement tombstone.
        store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile clears tombstone");
        assert!(!store.has_retirement_tombstone(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_without_cleanup_record_does_not_sync_parent_dir() {
        let (dir, store) = temp_store("delete-no-marker-no-sync");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"thumb").expect("thumb");
        fs::write(store.meta_path(0), b"meta").expect("meta");
        store
            .delete_with_sync(0, |_| panic!("ordinary delete must not sync the directory"))
            .expect("ordinary delete");
        assert!(!store.state_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_removes_only_orphaned_sidecars() {
        let (dir, store) = temp_store("prune");
        // Complete slot 1.
        fs::write(store.state_path(1), b"state").expect("state1");
        fs::write(store.thumb_path(1), b"thumb").expect("thumb1");
        fs::write(store.meta_path(1), b"meta").expect("meta1");
        // Slot 2 has sidecars but no state.
        fs::write(store.thumb_path(2), b"thumb").expect("thumb2");
        fs::write(store.meta_path(2), b"meta").expect("meta2");
        // Slot 3 has a state but no sidecars (not an orphan).
        fs::write(store.state_path(3), b"state").expect("state3");
        assert_eq!(store.prune_orphans().expect("prune"), 2);
        assert!(store.state_path(1).exists());
        assert!(store.thumb_path(1).exists());
        assert!(store.meta_path(1).exists());
        assert!(!store.thumb_path(2).exists());
        assert!(!store.meta_path(2).exists());
        assert!(store.state_path(3).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn size_labels_use_readable_units() {
        assert_eq!(size_label(0), "0 B");
        assert_eq!(size_label(999), "999 B");
        assert_eq!(size_label(2048), "2 KiB");
        assert_eq!(size_label(417_054), "407 KiB");
        assert_eq!(size_label(2 * 1024 * 1024), "2.0 MiB");
    }

    #[test]
    fn clear_removes_every_frontend_slot() {
        let (dir, store) = temp_store("clear");
        for slot in [0u8, 5, 9] {
            fs::write(store.state_path(slot), b"state").expect("state");
            fs::write(store.thumb_path(slot), b"thumb").expect("thumb");
        }
        store.clear().expect("clear");
        for slot in 0..SLOT_COUNT {
            assert!(!store.state_path(slot).exists());
            assert!(!store.thumb_path(slot).exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn clear_reports_pending_cleanup_diagnostic_after_removing_slots() {
        let (dir, store) = temp_store("clear-diagnostic");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        let diagnostic = store
            .clear_with_sync(|_| Err(io::Error::other("clear dir sync failed")))
            .expect("data deletion must still succeed")
            .expect("pending cleanup diagnostic");
        if directory_sync_supported() {
            assert!(
                diagnostic.contains("pending cleanup retirement"),
                "diagnostic: {diagnostic}"
            );
        } else {
            assert!(
                diagnostic.contains("cleanup record retirement pending"),
                "diagnostic: {diagnostic}"
            );
        }
        assert!(!store.state_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(
            marker.exists(),
            "marker must stay until retirement is durable"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_reconciles_published_state_and_hides_legacy_sidecars() {
        let (dir, store) = temp_store("marker-published");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        assert!(store.has_cleanup_marker(0));

        // Mixed legacy sidecars are not presented while cleanup is pending.
        let meta = store.read_meta(0);
        assert_eq!(meta.name, "Slot 0");
        assert_eq!(meta.frame, 0);
        let info = store.info(0);
        assert!(info.exists);
        assert_eq!(info.name, "Slot 0");
        assert_eq!(info.frame, 0);
        assert!(!info.has_thumb, "legacy thumbnail must be hidden");

        // Reconciliation removes the sidecars and marker, keeping the state.
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(store.state_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(!store.has_cleanup_marker(0));
        assert!(!store.reconcile_cleanup_marker_in_test(0).expect("repeat"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_before_publish_discards_marker_and_keeps_legacy_slot() {
        let (dir, store) = temp_store("marker-pre-publish");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");

        // The live state still has the legacy magic, so the marker belongs to
        // an interrupted pre-publish attempt; sidecars match the live state.
        let info = store.info(0);
        assert_eq!(info.name, "Legacy name");
        assert_eq!(info.frame, 44);
        assert!(info.has_thumb);

        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST24 legacy"
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert!(store.meta_path(0).exists());
        assert!(!store.has_cleanup_marker(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_path_is_bounded_and_delete_removes_it() {
        let dir = std::env::temp_dir().join(format!("unko-marker-long-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let stem = "a".repeat(220);
        let store = SlotStore::new(&dir, &stem, "nes_accuracy_core");
        fs::write(store.state_path(0), b"state").expect("state");
        let marker = store.cleanup_marker_path(0);
        assert_eq!(marker.parent(), Some(dir.as_path()));
        let name = marker
            .file_name()
            .expect("marker name")
            .to_string_lossy()
            .into_owned();
        assert!(name.len() < 40, "marker basename must be bounded: {name}");
        assert!(name.ends_with(".cleanup"));
        assert_ne!(
            store.cleanup_marker_path(0),
            store.cleanup_marker_path(1),
            "slots must have distinct marker paths"
        );
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        assert!(marker.exists());
        let diagnostic = store.delete_with_diagnostic(0).expect("delete");
        assert_public_delete_retirement(diagnostic, marker.exists(), "bounded marker delete");
        assert!(!store.state_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_creation_refuses_existing_regular_file_without_truncation() {
        let (dir, store) = temp_store("marker-existing-file");
        let marker = store.cleanup_marker_path(0);
        fs::write(&marker, b"existing marker bytes").expect("marker");
        let err = store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect_err("existing marker must be refused");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(
            err.to_string()
                .contains("pending cleanup marker already exists"),
            "err: {err}"
        );
        assert_eq!(
            fs::read(&marker).expect("marker"),
            b"existing marker bytes",
            "existing marker must not be truncated or overwritten"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_marker_creation_refuses_symlink_without_truncating_target() {
        use std::os::unix::fs::symlink;
        let (dir, store) = temp_store("marker-symlink");
        let victim = dir.join("victim");
        fs::write(&victim, b"victim bytes that must survive").expect("victim");
        let marker = store.cleanup_marker_path(0);
        symlink(&victim, &marker).expect("symlink marker");
        let err = store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect_err("symlink marker must be refused");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read(&victim).expect("victim"),
            b"victim bytes that must survive",
            "symlink target must not be truncated"
        );
        assert!(
            fs::symlink_metadata(&marker)
                .expect("marker")
                .file_type()
                .is_symlink(),
            "marker entry must remain the original symlink"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_marker_untrusted_install_is_removed_and_rejected() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, store) = temp_store("marker-untrusted-install");
        let err = store
            .write_cleanup_marker_with_installer(
                0,
                b"UNKOST25",
                b"UNKOST25 checkpoint",
                |temp, path| {
                    fs::hard_link(temp, path)?;
                    fs::set_permissions(path, fs::Permissions::from_mode(0o644))?;
                    Ok(())
                },
            )
            .expect_err("permissive marker must be rejected after install");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            err.to_string()
                .contains("pending cleanup marker is not trusted after install"),
            "err: {err}"
        );
        assert!(
            !store.cleanup_marker_path(0).exists(),
            "untrusted marker must be removed after install"
        );
        assert!(!has_marker_temp(&dir), "staged temp must be removed");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_non_regular_state_is_unreadable_and_keeps_marker() {
        let (dir, store) = temp_store("marker-non-regular-state");
        fs::create_dir(store.state_path(0)).expect("state dir");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");

        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));
        assert_eq!(store.read_meta(0).name, "Slot 0");
        assert!(!store.info(0).has_thumb);

        let err = store
            .reconcile_cleanup_marker_in_test(0)
            .expect_err("non-regular state must fail reconciliation");
        #[cfg(unix)]
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        #[cfg(windows)]
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        #[cfg(not(any(unix, windows)))]
        assert!(!matches!(err.kind(), io::ErrorKind::NotFound));
        assert!(
            store.has_cleanup_marker(0),
            "marker must be kept while the state is not a regular file"
        );
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_short_state_header_defers_and_keeps_hidden_sidecars() {
        let (dir, store) = temp_store("marker-short-state");
        fs::write(store.state_path(0), b"UNK").expect("short state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");

        // Pending cleanup with an unreadable state hides mixed sidecars.
        let meta = store.read_meta(0);
        assert_eq!(meta.name, "Slot 0");
        assert_eq!(meta.frame, 0);
        let info = store.info(0);
        assert_eq!(info.name, "Slot 0");
        assert!(!info.has_thumb, "legacy thumbnail must be hidden");

        let outcome = store
            .reconcile_cleanup_marker_in_test(0)
            .expect("short state header must defer reconciliation, not error");
        assert!(!outcome, "short state must defer without retiring marker");
        assert!(
            store.has_cleanup_marker(0),
            "marker must be kept for the interrupted short state"
        );
        assert!(
            store.pending_cleanup_hides_thumb(0) && store.pending_cleanup_hides_meta(0),
            "retained marker must keep hiding legacy sidecars"
        );
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());

        // Once the state header is readable and published, reconciliation
        // removes the legacy sidecars and the marker.
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(store.state_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(!store.has_cleanup_marker(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_absent_state_removes_matching_sidecars_before_retiring_marker() {
        let (dir, store) = temp_store("marker-absent-state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(!store.state_path(0).exists());
        assert!(!store.has_cleanup_marker(0));
        assert!(
            !store.thumb_path(0).exists() && !store.meta_path(0).exists(),
            "absent-state reconciliation must not leave legacy sidecars behind"
        );

        // A surviving unmatched sidecar keeps the marker so a later checkpoint
        // cannot inherit it.
        fs::write(store.thumb_path(1), b"legacy thumb").expect("thumb 1");
        fs::write(store.meta_path(1), b"name=Legacy\n").expect("meta 1");
        store
            .write_cleanup_marker(1, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker 1");
        set_modified_before(&store.thumb_path(1), 120);
        set_modified_before(&store.meta_path(1), 120);
        set_modified_before(&store.cleanup_marker_path(1), 60);
        fs::write(store.thumb_path(1), b"successor thumb").expect("new thumb 1");
        assert!(!store
            .reconcile_cleanup_marker_in_test(1)
            .expect("reconcile with surviving sidecar"));
        assert!(store.has_cleanup_marker(1), "marker must remain pending");
        assert_eq!(
            fs::read(store.thumb_path(1)).expect("thumb 1"),
            b"successor thumb"
        );
        assert!(!store.meta_path(1).exists());
        let _ = fs::remove_dir_all(dir);
    }

    fn has_marker_temp(dir: &Path) -> bool {
        fs::read_dir(dir).expect("read temp dir").any(|entry| {
            entry
                .expect("temp entry")
                .file_name()
                .to_string_lossy()
                .contains(".cleanup.tmp")
        })
    }

    #[test]
    fn cleanup_marker_staging_installs_complete_owner_only_marker_and_removes_temp() {
        let (dir, store) = temp_store("marker-staging");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let marker_bytes = fs::read(&marker).expect("marker");
        assert_eq!(
            marker_bytes.len(),
            CLEANUP_MARKER_LEN,
            "marker must be a complete marker"
        );
        assert!(marker_bytes.starts_with(b"UNKOST25"));
        assert!(
            !has_marker_temp(&dir),
            "staging temp must be removed on success"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&marker)
                .expect("marker metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "marker must be owner-only");
        }

        // Refusing an existing marker must also clean up its staged temp.
        let err = store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect_err("existing marker must be refused");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(fs::read(&marker).expect("marker").starts_with(b"UNKOST25"));
        assert!(
            !has_marker_temp(&dir),
            "staging temp must be removed on refusal"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn malformed_marker_truncated_state_defers_without_dir_sync() {
        let (dir, store) = temp_store("malformed-marker-short-state");
        fs::write(store.state_path(0), b"UNK").expect("truncated state");
        store
            .write_cleanup_marker(0, b"UNK", b"UNKOST25 partial")
            .expect("malformed marker");
        let marker = store.cleanup_marker_path(0);

        assert!(!store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                0,
                |_| Ok(()),
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                false,
            )
            .expect("malformed marker with truncated state must defer"));
        assert!(marker.exists(), "malformed marker must remain");
        assert_eq!(
            fs::read(store.state_path(0)).expect("truncated state"),
            b"UNK"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_malformed_legacy_or_absent_state_removes_only_marker() {
        let (dir, store) = temp_store("marker-malformed-legacy");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"", b"UNKOST25 checkpoint")
            .expect("zero-byte marker");
        assert_eq!(store.read_meta(0).name, "Legacy");
        assert!(store.info(0).has_thumb);
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST24 legacy"
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );

        // Absent state with a short marker: pre-publish attempt, keep sidecars.
        fs::write(store.thumb_path(1), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(1), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(1, b"UNK", b"UNKOST25 checkpoint")
            .expect("short marker");
        assert!(store
            .reconcile_cleanup_marker_in_test(1)
            .expect("reconcile"));
        assert!(!store.has_cleanup_marker(1));
        assert!(!store.state_path(1).exists());
        assert_eq!(
            fs::read(store.thumb_path(1)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(1)).expect("meta"),
            b"name=Legacy\n"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_malformed_current_state_without_backup_is_ignored() {
        let (dir, store) = temp_store("marker-malformed-current");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNK", b"UNKOST25 checkpoint")
            .expect("short marker");

        assert!(
            !store
                .reconcile_cleanup_marker_in_test(0)
                .expect("malformed marker over current-format state without backup is ignored"),
            "ignored malformed marker is not a pending cleanup"
        );
        assert!(store.has_cleanup_marker(0));
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 checkpoint"
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );

        // A backup-looking sibling name does not make a malformed marker
        // authoritative or trigger retirement: keep ignoring it and leave
        // the marker, sidecars and sibling untouched.
        let mut backup = store.state_path(0).into_os_string();
        backup.push(".legacy");
        let backup_path = PathBuf::from(backup);
        fs::write(&backup_path, b"UNKOST24 legacy").expect("backup");
        assert!(
            !store.reconcile_cleanup_marker_in_test(0).expect(
                "malformed marker over current-format state with backup-looking sibling is ignored"
            ),
            "malformed marker must not retire based on a sibling name"
        );
        assert!(store.has_cleanup_marker(0));
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 checkpoint"
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );
        assert_eq!(fs::read(&backup_path).expect("backup"), b"UNKOST24 legacy");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_non_regular_entry_is_not_trusted() {
        let (dir, store) = temp_store("marker-non-regular");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        fs::create_dir(store.cleanup_marker_path(0)).expect("marker dir");
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(store.read_meta(0).name, "Legacy");
        assert!(store.info(0).has_thumb);
        assert!(
            !store
                .reconcile_cleanup_marker_in_test(0)
                .expect("untrusted marker must be ignored"),
            "untrusted non-regular marker is not a trusted pending cleanup"
        );
        assert!(store.cleanup_marker_path(0).is_dir());
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_direct_create_fallback_when_hard_link_unsupported() {
        let (dir, store) = temp_store("marker-fallback");
        fn unsupported(_: &Path, _: &Path) -> io::Result<()> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "hard links unsupported",
            ))
        }
        store
            .write_cleanup_marker_with_installer(
                0,
                b"UNKOST25",
                b"UNKOST25 checkpoint",
                unsupported,
            )
            .expect("direct-create fallback must install the marker");
        let marker = store.cleanup_marker_path(0);
        let fallback_bytes = fs::read(&marker).expect("marker");
        assert_eq!(fallback_bytes.len(), CLEANUP_MARKER_LEN);
        assert!(fallback_bytes.starts_with(b"UNKOST25"));
        assert!(!has_marker_temp(&dir), "staged temp must be removed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&marker)
                .expect("marker metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "fallback marker must be owner-only");
        }

        // The fallback still refuses an existing entry without truncating it.
        let err = store
            .write_cleanup_marker_with_installer(0, b"OTHER", b"UNKOST25 checkpoint", unsupported)
            .expect_err("existing marker must be refused by the fallback");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(
            err.to_string()
                .contains("pending cleanup marker already exists"),
            "err: {err}"
        );
        assert!(
            fs::read(&marker).expect("marker").starts_with(b"UNKOST25"),
            "existing marker must not be truncated by the fallback"
        );
        assert!(
            !has_marker_temp(&dir),
            "staged temp must be removed on refusal"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_marker_untrusted_symlink_or_mode_is_ignored_and_untouched() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let (dir, store) = temp_store("marker-untrusted");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");

        let victim = dir.join("victim");
        fs::write(&victim, b"UNKOST25").expect("victim");
        let marker = store.cleanup_marker_path(0);
        symlink(&victim, &marker).expect("symlink marker");
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(store.read_meta(0).name, "Legacy");
        assert!(store.info(0).has_thumb);
        assert!(
            !store
                .reconcile_cleanup_marker_in_test(0)
                .expect("untrusted symlink marker must be ignored"),
            "untrusted symlink marker is not a trusted pending cleanup"
        );
        assert!(fs::symlink_metadata(&marker)
            .expect("marker")
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(&victim).expect("victim"), b"UNKOST25");
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        fs::remove_file(&marker).expect("remove symlink");

        // Group/world-readable marker mode is not owner-only and is untrusted.
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o644)).expect("chmod marker");
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(store.read_meta(0).name, "Legacy");
        assert!(store.info(0).has_thumb);
        assert!(
            !store
                .reconcile_cleanup_marker_in_test(0)
                .expect("untrusted permissive marker must be ignored"),
            "untrusted permissive marker is not a trusted pending cleanup"
        );
        assert!(marker.exists());
        assert!(fs::read(&marker).expect("marker").starts_with(b"UNKOST25"));
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_unreadable_unverifiable_candidate_is_ignored() {
        let (dir, store) = temp_store("marker-unreadable-unverifiable");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let marker_bytes = fs::read(&marker).expect("marker bytes");

        // Simulate a platform where metadata cannot verify ownership (such as
        // Windows): an unreadable regular marker is foreign/indeterminate, so
        // reconciliation ignores it and leaves it and the sidecars untouched
        // instead of blocking save, rename or shutdown.
        let outcome = store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                0,
                |_| Ok(()),
                |_| {
                    Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "unreadable foreign cleanup marker",
                    ))
                },
                false,
                true,
            )
            .expect("unverifiable unreadable marker must not error");
        assert!(!outcome);
        assert!(marker.exists());
        assert_eq!(fs::read(&marker).expect("marker bytes"), marker_bytes);
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 checkpoint"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_marker_unreadable_owner_mode_and_open_race_are_ignored() {
        use std::cell::Cell;
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("marker-open-denied");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        // Owner-only mode 000 is not trusted (owner read/write missing); it
        // must be rejected from metadata without opening contents.
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o000)).expect("chmod 000");
        assert!(!store.has_cleanup_marker(0));
        let opened = Cell::new(false);
        assert!(!store
            .reconcile_cleanup_marker_with_sync_and_open(
                0,
                |_| Ok(()),
                |path| {
                    opened.set(true);
                    open_regular_file(path)
                },
            )
            .expect("untrusted mode 000 marker must be ignored"));
        assert!(!opened.get(), "untrusted marker must not be opened");
        assert_eq!(store.read_meta(0).name, "Legacy");
        assert!(store.info(0).has_thumb);
        assert!(marker.exists());
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("chmod 600");

        // A permission-denied open after the metadata still looked trusted is
        // ignored when the entry has since become untrusted.
        let outcome = store
            .reconcile_cleanup_marker_with_sync_and_open(
                0,
                |_| Ok(()),
                |path| {
                    fs::set_permissions(path, fs::Permissions::from_mode(0o644))
                        .expect("chmod 644");
                    Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "simulated foreign owner-only marker",
                    ))
                },
            )
            .expect("race to untrusted marker must not error");
        assert!(!outcome);
        assert!(marker.exists(), "untrusted entry must be left untouched");
        assert_eq!(store.read_meta(0).name, "Legacy");
        assert!(store.info(0).has_thumb);

        // If an entry is still trusted and its open genuinely fails, the
        // error is still reported rather than silently ignored.
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("chmod 600");
        let err = store
            .reconcile_cleanup_marker_with_sync_and_open(
                0,
                |_| Ok(()),
                |_| {
                    Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "own trusted marker unreadable",
                    ))
                },
            )
            .expect_err("trusted marker open error must propagate");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(marker.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_path_hash_folds_ascii_case_for_stem_and_core() {
        let dir = std::env::temp_dir().join(format!("unko-marker-case-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let upper = SlotStore::new(&dir, "Game.nes", "Core");
        let lower = SlotStore::new(&dir, "game.nes", "core");
        assert_eq!(
            upper.cleanup_marker_path(0),
            lower.cleanup_marker_path(0),
            "marker path hash must fold ASCII case in both stem and core id"
        );
        assert_eq!(
            upper.cleanup_marker_temp_path(0, 3),
            lower.cleanup_marker_temp_path(0, 3),
            "marker temp path hash must fold ASCII case too"
        );
        assert_ne!(
            upper.cleanup_marker_path(0),
            upper.cleanup_marker_path(1),
            "slots must stay distinct"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_path_uses_canonical_state_identity() {
        let dir =
            std::env::temp_dir().join(format!("unko-marker-canonical-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let upper = SlotStore::new(&dir, "Game.nes", "Core");
        let lower = SlotStore::new(&dir, "game.nes", "core");
        // Without existing state files the folded fallback still shares.
        assert_eq!(
            upper.cleanup_marker_path(0),
            lower.cleanup_marker_path(0),
            "missing state falls back to the folded basename hash"
        );
        fs::write(upper.state_path(0), b"UNKOST25 checkpoint").expect("upper state");
        fs::write(lower.state_path(0), b"UNKOST25 checkpoint").expect("lower state");
        let same_file = match (
            fs::canonicalize(upper.state_path(0)),
            fs::canonicalize(lower.state_path(0)),
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        let upper_marker = upper.cleanup_marker_path(0);
        let lower_marker = lower.cleanup_marker_path(0);
        if same_file {
            assert_eq!(
                upper_marker, lower_marker,
                "case-insensitive aliases of one state file must share a marker"
            );
            assert_eq!(
                upper.cleanup_marker_temp_path(0, 1),
                lower.cleanup_marker_temp_path(0, 1),
                "case-insensitive aliases must share a marker temp path"
            );
        } else {
            assert_ne!(
                upper_marker, lower_marker,
                "distinct case-sensitive state files must not share a marker"
            );
            assert_ne!(
                upper.cleanup_marker_temp_path(0, 1),
                lower.cleanup_marker_temp_path(0, 1),
                "distinct case-sensitive state files must not share a marker temp"
            );
            upper
                .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
                .expect("upper marker");
            assert!(upper.has_cleanup_marker(0));
            assert!(
                !lower.has_cleanup_marker(0),
                "the upper marker must not be seen by the lower-case slot"
            );
            lower
                .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
                .expect("lower marker");
            assert!(lower.has_cleanup_marker(0));
            assert!(upper_marker.exists() && lower_marker.exists());
            lower.delete(0).expect("delete lower");
            assert!(
                upper_marker.exists(),
                "deleting one case-distinct slot must not remove the other marker"
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_missing_case_alias_does_not_retire_other_marker() {
        let dir = std::env::temp_dir().join(format!("unko-marker-alias-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let lower = SlotStore::new(&dir, "game.nes", "core");
        let upper = SlotStore::new(&dir, "Game.nes", "Core");
        fs::write(lower.state_path(0), b"UNKOST25 checkpoint").expect("lower state");
        fs::write(lower.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(lower.meta_path(0), b"name=Legacy\n").expect("meta");
        lower
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = lower.cleanup_marker_path(0);

        // On a case-insensitive filesystem the upper spelling resolves to the
        // existing lower state; the alias scenario needs a missing file.
        if fs::symlink_metadata(upper.state_path(0)).is_err() {
            assert_eq!(
                upper.cleanup_marker_path(0),
                marker,
                "missing case-distinct alias collides at the folded marker path"
            );
            assert!(
                !upper
                    .reconcile_cleanup_marker_in_test(0)
                    .expect("missing alias must not error"),
                "a differently-cased missing alias must not consume the marker"
            );
            assert!(marker.exists(), "marker must stay after alias reconcile");
            assert!(lower.has_cleanup_marker(0));
            assert!(lower.thumb_path(0).exists());
            assert!(lower.meta_path(0).exists());

            // Same-spelling absent state still retires its marker.
            fs::remove_file(lower.state_path(0)).expect("remove lower state");
            assert!(
                lower
                    .reconcile_cleanup_marker_in_test(0)
                    .expect("same-spelling absent state retires"),
                "same-spelling absent state must retire the marker"
            );
            assert!(!marker.exists());

            // A marker created for a missing spelling is retired by the same
            // spelling.
            upper
                .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
                .expect("missing marker");
            let upper_marker = upper.cleanup_marker_path(0);
            assert!(
                upper
                    .reconcile_cleanup_marker_in_test(0)
                    .expect("same missing spelling retires"),
                "same-spelling missing state must retire its marker"
            );
            assert!(!upper_marker.exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn marker_state_identity_accepts_previous_spelling_only_for_case_alias() {
        let dir =
            std::env::temp_dir().join(format!("unko-marker-prev-spelling-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let old_store = SlotStore::new(&dir, "game.nes", "core");
        let new_store = SlotStore::new(&dir, "Game.nes", "Core");
        let state_path = new_store.state_path(0);

        fs::write(&state_path, b"UNKOST25 checkpoint").expect("new state");
        let old_identity = raw_basename_hash(&old_store.state_path(0));
        let current_identity = raw_basename_hash(&state_path);
        assert_ne!(old_identity, current_identity);
        // Without a case-insensitive alias the previous spelling is rejected.
        assert!(!marker_state_identity_matches(
            &state_path,
            true,
            old_identity,
            false,
            false
        ));
        // The current canonical spelling still matches regardless.
        assert!(marker_state_identity_matches(
            &state_path,
            true,
            current_identity,
            false,
            false
        ));
        // On a case-insensitive filesystem the folded previous spelling
        // matches the current spelling's folded hash, but an unrelated
        // identity is still rejected.
        assert!(marker_state_identity_matches(
            &state_path,
            true,
            old_identity,
            false,
            true
        ));
        assert!(!marker_state_identity_matches(
            &state_path,
            true,
            old_identity ^ 1,
            false,
            true
        ));
        // A missing state only accepts the caller's raw spelling unless the
        // marker recorded a folded identity.
        let missing = new_store.state_path(1);
        let raw = raw_basename_hash(&missing);
        let folded = path_name_hash(&missing);
        assert!(marker_state_identity_matches(
            &missing, false, raw, false, true
        ));
        assert!(!marker_state_identity_matches(
            &missing, false, folded, false, true
        ));
        assert!(marker_state_identity_matches(
            &missing, false, folded, true, true
        ));
        assert!(!marker_state_identity_matches(
            &missing, false, 0, true, true
        ));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reconcile_follows_marker_across_case_changing_publication() {
        let dir =
            std::env::temp_dir().join(format!("unko-marker-case-publish-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let old_store = SlotStore::new(&dir, "game.nes", "core");
        let new_store = SlotStore::new(&dir, "Game.nes", "Core");
        fs::write(old_store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(old_store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(old_store.meta_path(0), b"name=Legacy\n").expect("meta");
        old_store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let old_marker = old_store.cleanup_marker_path(0);

        let same_file = matches!(
            (
                fs::canonicalize(old_store.state_path(0)),
                fs::canonicalize(new_store.state_path(0)),
            ),
            (Ok(a), Ok(b)) if a == b
        );
        if same_file {
            // Simulate an interrupted case-changing publication: the state is
            // renamed to the new spelling and the process dies before the
            // marker is retargeted.
            fs::rename(old_store.state_path(0), new_store.state_path(0)).expect("case rename");
            assert!(
                old_marker.exists(),
                "marker remains under the pre-publication spelling"
            );
            assert!(
                new_store.has_pending_cleanup_work(0),
                "startup prefilter must find the old-spelling marker"
            );
            assert!(new_store.pending_cleanup_hides_thumb(0));
            assert!(new_store.pending_cleanup_hides_meta(0));
            assert!(new_store
                .reconcile_cleanup_marker_in_test(0)
                .expect("reconcile finds old-spelling marker"));
            assert!(!old_marker.exists());
            assert!(!new_store.thumb_path(0).exists());
            assert!(!new_store.meta_path(0).exists());
        } else {
            // On a case-sensitive filesystem the differently-cased store names
            // a distinct state and must not consume the old marker.
            assert!(
                !new_store
                    .reconcile_cleanup_marker_in_test(0)
                    .expect("case-distinct reconcile"),
                "a case-distinct slot must not adopt another slot's marker"
            );
            assert!(old_marker.exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn marker_state_identity_accepts_mixed_case_rename_identity() {
        let dir = std::env::temp_dir().join(format!("unko-marker-mixed-id-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let old_store = SlotStore::new(&dir, "gAmE.nes", "core");
        let new_store = SlotStore::new(&dir, "GAME.nes", "Core");
        let state_path = new_store.state_path(0);
        fs::write(&state_path, b"UNKOST25 checkpoint").expect("state");
        let old_raw = raw_basename_hash(&old_store.state_path(0));
        let new_raw = raw_basename_hash(&state_path);
        let folded = path_name_hash(&old_store.state_path(0));
        assert_ne!(old_raw, folded, "mixed-case raw hash differs from folded");
        assert_ne!(old_raw, new_raw);
        assert_eq!(folded, path_name_hash(&state_path));
        assert!(!marker_state_identity_matches(
            &state_path,
            true,
            old_raw,
            false,
            true
        ));
        assert!(marker_state_identity_matches(
            &state_path,
            true,
            folded,
            true,
            true
        ));
        assert!(!marker_state_identity_matches(
            &state_path,
            true,
            folded,
            true,
            false
        ));
        for name in ["Game.nes", "gAmE.nes", "GAME.nes", "game.nes"] {
            let variant = SlotStore::new(&dir, name, "Core");
            assert_eq!(path_name_hash(&variant.state_path(0)), folded);
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn marker_state_identity_missing_state_uses_folded_identity_only_when_flagged() {
        let dir =
            std::env::temp_dir().join(format!("unko-marker-missing-folded-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let mixed_store = SlotStore::new(&dir, "Game.nes", "Core");
        let alias_store = SlotStore::new(&dir, "game.nes", "core");
        let mixed = mixed_store.state_path(0);
        let alias = alias_store.state_path(0);
        let folded = path_name_hash(&mixed);
        let mixed_raw = raw_basename_hash(&mixed);
        let alias_raw = raw_basename_hash(&alias);
        assert_eq!(folded, path_name_hash(&alias));
        assert_ne!(mixed_raw, folded);
        assert_ne!(mixed_raw, alias_raw);

        // A case-insensitive marker records the folded identity with the flag
        // set, so the same slot's mixed-case marker still matches after the
        // state disappears under either case spelling.
        assert!(marker_state_identity_matches(
            &mixed, false, folded, true, false
        ));
        assert!(marker_state_identity_matches(
            &alias, false, folded, true, false
        ));

        // A case-sensitive marker records the raw identity without the flag,
        // so a case-distinct missing alias cannot consume it.
        assert!(marker_state_identity_matches(
            &mixed, false, mixed_raw, false, false
        ));
        assert!(!marker_state_identity_matches(
            &alias, false, mixed_raw, false, true
        ));

        // The flag survives marker encoding and old flag layouts still parse.
        let fingerprint = SidecarFingerprint { len: 0, hash: 0 };
        let flagged = encode_cleanup_marker(b"UNKOST25", 0x1234, true, fingerprint, None, None);
        let parsed = parse_cleanup_marker(&flagged).expect("flagged marker parses");
        assert!(parsed.folded_identity);
        assert_eq!(parsed.state_identity, 0x1234);
        let old = encode_cleanup_marker(b"UNKOST25", 0x1234, false, fingerprint, None, None);
        let parsed = parse_cleanup_marker(&old).expect("old marker parses");
        assert!(!parsed.folded_identity);
        let mut unknown_flag = flagged.clone();
        unknown_flag[CLEANUP_MARKER_MAGIC_LEN] |= 0x08;
        assert!(parse_cleanup_marker(&unknown_flag).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reconcile_follows_marker_across_mixed_case_publication() {
        let dir =
            std::env::temp_dir().join(format!("unko-marker-mixed-publish-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let old_store = SlotStore::new(&dir, "gAmE.nes", "core");
        let new_store = SlotStore::new(&dir, "GAME.nes", "Core");
        fs::write(old_store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(old_store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(old_store.meta_path(0), b"name=Legacy\n").expect("meta");
        old_store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let old_marker = old_store.cleanup_marker_path(0);

        let same_file = matches!(
            (
                fs::canonicalize(old_store.state_path(0)),
                fs::canonicalize(new_store.state_path(0)),
            ),
            (Ok(a), Ok(b)) if a == b
        );
        if same_file {
            // On a case-insensitive filesystem the marker uses the folded
            // identity, so a mixed-case publish rename keeps it discoverable
            // even before the marker is retargeted.
            assert_eq!(old_marker, new_store.cleanup_marker_path(0));
            fs::rename(old_store.state_path(0), new_store.state_path(0)).expect("case rename");
            assert!(old_marker.exists());
            assert!(new_store.has_pending_cleanup_work(0));
            assert!(new_store.pending_cleanup_hides_thumb(0));
            assert!(new_store.pending_cleanup_hides_meta(0));
            assert!(new_store
                .reconcile_cleanup_marker_in_test(0)
                .expect("reconcile finds mixed-case marker"));
            assert!(!old_marker.exists());
            assert!(!new_store.thumb_path(0).exists());
            assert!(!new_store.meta_path(0).exists());
        } else {
            assert!(!new_store
                .reconcile_cleanup_marker_in_test(0)
                .expect("case-distinct reconcile"));
            assert!(old_marker.exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn reconcile_without_dir_sync_does_not_retire_case_distinct_slot_marker() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("unko-no-sync-case-marker-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let other = SlotStore::new(&dir, "game.nes", "core");
        let store = SlotStore::new(&dir, "Game.nes", "Core");
        fs::write(other.state_path(0), b"UNKOST25 checkpoint").expect("other state");
        other
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("other marker");
        let other_marker = other.cleanup_marker_path(0);
        fs::set_permissions(&other_marker, fs::Permissions::from_mode(0o644))
            .expect("make other marker untrusted");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("legacy state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");

        let distinct_files = matches!(
            (
                fs::canonicalize(store.state_path(0)),
                fs::canonicalize(other.state_path(0)),
            ),
            (Ok(a), Ok(b)) if a != b
        );
        if distinct_files {
            assert_eq!(
                store.cleanup_marker_path_for_identity(0, path_name_hash(&store.state_path(0))),
                other_marker,
                "slot A folded candidate names slot B's canonical marker"
            );
            assert!(!store
                .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                    0,
                    |_| Ok(()),
                    open_regular_file,
                    cleanup_marker_ownership_verifiable(),
                    false,
                )
                .expect("no-sync reconcile must not error"));
            assert!(
                other_marker.exists(),
                "case-distinct slot A must not retire slot B's marker"
            );
            assert_eq!(
                fs::read(other.state_path(0)).expect("other state"),
                b"UNKOST25 checkpoint"
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn reconcile_without_dir_sync_discards_same_slot_folded_prepublication_marker() {
        let dir =
            std::env::temp_dir().join(format!("unko-no-sync-folded-marker-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let store = SlotStore::new(&dir, "Game.nes", "Core");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        assert_eq!(
            marker,
            store.cleanup_marker_path_for_identity(0, path_name_hash(&store.state_path(0))),
            "missing state marker uses the folded path"
        );
        assert!(store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                0,
                |_| Ok(()),
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                false,
            )
            .expect("same-slot folded marker still retired"));
        assert!(!marker.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn clear_does_not_delete_case_distinct_slot_marker_or_tombstone() {
        let dir =
            std::env::temp_dir().join(format!("unko-clear-case-marker-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let lower = SlotStore::new(&dir, "game.nes", "core");
        let upper = SlotStore::new(&dir, "Game.nes", "Core");
        fs::write(lower.state_path(0), b"UNKOST25 checkpoint").expect("lower state");
        fs::write(lower.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(lower.meta_path(0), b"name=Legacy\n").expect("meta");
        lower
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("lower marker");
        let marker = lower.cleanup_marker_path(0);
        let tombstone = lower.cleanup_retirement_tombstone_path(0);
        lower
            .restore_cleanup_marker(0, &tombstone, &fs::read(&marker).expect("marker bytes"))
            .expect("trusted tombstone");
        assert!(lower.has_retirement_tombstone(0));

        // On a case-sensitive filesystem the upper spelling has no state, so
        // its folded marker path collides with the lower slot's marker path.
        if fs::symlink_metadata(upper.state_path(0)).is_err() {
            assert_eq!(upper.cleanup_marker_path(0), marker);
            upper.clear().expect("clear upper");
            assert!(
                marker.exists(),
                "clear of a missing case alias must not remove another slot's marker"
            );
            assert!(
                tombstone.exists(),
                "clear of a missing case alias must not remove another slot's tombstone"
            );
            assert!(lower.state_path(0).exists());
            assert!(lower.thumb_path(0).exists());
            assert!(lower.meta_path(0).exists());

            // Same-spelling delete still removes its own data and retires its
            // marker and tombstone where directory sync is supported.
            let diagnostic = lower
                .delete_with_diagnostic(0)
                .expect("same-spelling delete");
            assert_public_delete_retirement(diagnostic, marker.exists(), "same-spelling delete");
            if directory_sync_supported() {
                assert!(!marker.exists());
                assert!(!tombstone.exists());
            } else {
                assert!(marker.exists());
                assert!(tombstone.exists());
            }
            assert!(!lower.state_path(0).exists());
            assert!(!lower.thumb_path(0).exists());
            assert!(!lower.meta_path(0).exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_marker_untrusted_over_legacy_state_is_retired_without_sidecars() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let (dir, store) = temp_store("marker-untrusted-legacy");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("legacy state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        assert!(!store.has_cleanup_marker(0));

        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("untrusted marker over legacy state must be retired"));
        assert!(!marker.exists(), "stale permissive marker must be removed");
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST24 legacy"
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );
        assert!(!store.reconcile_cleanup_marker_in_test(0).expect("repeat"));

        // A symlink marker over a legacy state is unlinked itself without
        // following or truncating its target.
        fs::write(store.state_path(1), b"UNKOST24 legacy").expect("legacy state 1");
        let victim = dir.join("victim");
        fs::write(&victim, b"victim bytes that must survive").expect("victim");
        let marker1 = store.cleanup_marker_path(1);
        symlink(&victim, &marker1).expect("symlink marker");
        assert!(store
            .reconcile_cleanup_marker_in_test(1)
            .expect("untrusted symlink marker over legacy state must be retired"));
        assert!(
            fs::symlink_metadata(&marker1).is_err(),
            "symlink marker entry must be removed"
        );
        assert_eq!(
            fs::read(&victim).expect("victim"),
            b"victim bytes that must survive",
            "symlink target must not be touched"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_marker_uses_owned_alternate_past_unremovable_untrusted_primary_over_legacy_state() {
        let (dir, store) = temp_store("marker-alternate-untrusted-legacy");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("legacy state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta");
        let primary = store.cleanup_marker_path(0);
        fs::create_dir(&primary).expect("unremovable untrusted primary marker");
        let alternates = store.cleanup_marker_alternate_candidates(0);
        assert!(
            !alternates.is_empty(),
            "mixed-case store must have a free alternate candidate"
        );

        let installed = store
            .write_cleanup_marker_path(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("alternate marker must install past unremovable untrusted primary");
        assert_ne!(installed, primary);
        assert!(alternates.contains(&installed));
        assert!(marker_entry_trusted(&installed).unwrap_or(false));
        assert!(primary.is_dir(), "untrusted primary must stay untouched");
        assert!(
            store.has_cleanup_marker(0),
            "owned alternate marker must be reported"
        );
        assert!(!store.pending_cleanup_hides_thumb(0));
        assert!(!store.pending_cleanup_hides_meta(0));
        assert_eq!(store.read_meta(0).name, "Legacy name");

        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("publish");
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("owned alternate marker must reconcile"));
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(!installed.exists());
        assert!(primary.is_dir(), "untrusted primary must stay untouched");
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 checkpoint"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_marker_refuses_when_untrusted_primary_blocks_the_only_candidate() {
        let dir =
            std::env::temp_dir().join(format!("unko-marker-only-candidate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let store = SlotStore::new(&dir, "game.nes", "core");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("legacy state");
        let primary = store.cleanup_marker_path(0);
        fs::create_dir(&primary).expect("unremovable untrusted primary marker");
        assert!(store.cleanup_marker_alternate_candidates(0).is_empty());
        let err = store
            .write_cleanup_marker_path(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect_err("no free alternate candidate must keep the safe refusal");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(primary.is_dir(), "untrusted primary must stay untouched");
        assert!(!store.has_cleanup_marker(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_marker_untrusted_over_current_state_is_left_in_place() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("marker-untrusted-current");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        assert!(!store.has_cleanup_marker(0));
        assert!(
            !store
                .reconcile_cleanup_marker_in_test(0)
                .expect("untrusted marker over current state stays ignored"),
            "untrusted marker over current-format state is not pending"
        );
        assert!(
            marker.exists(),
            "untrusted marker over current-format state must be left in place"
        );
        assert!(store.thumb_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_reconciliation_keeps_successor_sidecars_and_removes_marker() {
        let (dir, store) = temp_store("marker-successor");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));

        // A successor saves fresh metadata and a thumbnail under the marker.
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Successor".into(),
                    frame: 7,
                    saved_unix: 99,
                },
            )
            .expect("successor meta");
        fs::write(store.thumb_path(0), b"successor thumb").expect("successor thumb");

        // Hidden readers show the successor sidecars, not the legacy ones.
        assert!(!store.pending_cleanup_hides_thumb(0));
        assert!(!store.pending_cleanup_hides_meta(0));
        let meta = store.read_meta(0);
        assert_eq!(meta.name, "Successor");
        assert_eq!(meta.frame, 7);
        let info = store.info(0);
        assert_eq!(info.name, "Successor");
        assert!(info.has_thumb);

        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"successor thumb",
            "reconciliation must leave the successor thumbnail"
        );
        assert!(
            fs::read_to_string(store.meta_path(0))
                .expect("meta")
                .contains("name=Successor"),
            "reconciliation must leave the successor metadata"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_successor_state_removes_identical_legacy_sidecars() {
        let (dir, store) = temp_store("marker-successor-generation");
        fs::write(store.state_path(0), b"UNKOST25 published v1").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 published v1")
            .expect("marker");
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));

        // A successor state-only save changes the state generation and leaves
        // the legacy sidecars untouched (still pre-dating the marker and
        // matching the marker-recorded bytes). They are obsolete legacy
        // sidecars, so reconciliation removes them instead of leaving the
        // successor checkpoint with inherited metadata.
        fs::write(store.state_path(0), b"UNKOST25 published v2").expect("successor state");
        // Same current-format magic: the marker keeps hiding the recorded
        // legacy sidecar identities even though the state fingerprint changed.
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));

        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(!store.has_cleanup_marker(0));
        assert!(
            !store.thumb_path(0).exists(),
            "matching legacy thumbnail must be removed"
        );
        assert!(
            !store.meta_path(0).exists(),
            "matching legacy metadata must be removed"
        );
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 published v2"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_successor_state_removes_legacy_sidecars_and_keeps_changed_ones() {
        let (dir, store) = temp_store("marker-successor-changed-sidecars");

        // Shutdown-written successor checkpoint with no new sidecars: both
        // legacy sidecars still match the marker and must be removed.
        fs::write(store.state_path(0), b"UNKOST25 published v1").expect("state 0");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb 0");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta 0");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 published v1")
            .expect("marker 0");
        fs::write(store.state_path(0), b"UNKOST25 published v2").expect("shutdown state 0");
        // Same current-format magic keeps hiding unchanged recorded legacy
        // sidecars after a state-only successor save.
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile 0"));
        assert!(!store.has_cleanup_marker(0));
        assert!(
            !store.thumb_path(0).exists(),
            "legacy thumb must be removed"
        );
        assert!(!store.meta_path(0).exists(), "legacy meta must be removed");
        assert_eq!(
            fs::read(store.state_path(0)).expect("state 0"),
            b"UNKOST25 published v2"
        );

        // Successor state plus one changed sidecar: remove only the sidecar
        // that still matches the recorded legacy fingerprint.
        fs::write(store.state_path(1), b"UNKOST25 published v1").expect("state 1");
        fs::write(store.thumb_path(1), b"legacy thumb").expect("thumb 1");
        fs::write(store.meta_path(1), b"name=Legacy\n").expect("meta 1");
        store
            .write_cleanup_marker(1, b"UNKOST25", b"UNKOST25 published v1")
            .expect("marker 1");
        fs::write(store.state_path(1), b"UNKOST25 published v2").expect("successor state 1");
        fs::write(store.thumb_path(1), b"successor thumb").expect("successor thumb 1");
        // Changed successor thumbnail is shown, unchanged legacy metadata stays
        // hidden while the marker retains authority.
        assert!(!store.pending_cleanup_hides_thumb(1));
        assert!(store.pending_cleanup_hides_meta(1));
        assert!(store
            .reconcile_cleanup_marker_in_test(1)
            .expect("reconcile 1"));
        assert!(!store.has_cleanup_marker(1));
        assert_eq!(
            fs::read(store.thumb_path(1)).expect("successor thumb 1"),
            b"successor thumb",
            "changed successor thumbnail must survive"
        );
        assert!(
            !store.meta_path(1).exists(),
            "matching legacy metadata must be removed"
        );
        assert_eq!(
            fs::read(store.state_path(1)).expect("state 1"),
            b"UNKOST25 published v2"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_previous_format_is_incomplete_and_keeps_sidecars() {
        let (dir, store) = temp_store("marker-previous-format");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        let mut backup = store.state_path(0).into_os_string();
        backup.push(".legacy");
        let backup_path = PathBuf::from(backup);
        fs::write(&backup_path, b"UNKOST24 legacy").expect("backup");
        // The previous 49-byte marker (magic, flags, identity, thumb, meta).
        let mut marker_bytes = Vec::new();
        marker_bytes.extend_from_slice(b"UNKOST25");
        marker_bytes.push(0x03);
        marker_bytes.extend_from_slice(&[0u8; 40]);
        assert_eq!(marker_bytes.len(), 49);
        let marker = store.cleanup_marker_path(0);
        write_restricted_fixture(&marker, &marker_bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("chmod marker");
        }
        assert!(!store.pending_cleanup_hides_thumb(0));
        assert!(
            !store
                .reconcile_cleanup_marker_in_test(0)
                .expect("reconcile"),
            "malformed marker over current-format state is ignored"
        );
        assert!(store.has_cleanup_marker(0));
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        assert!(backup_path.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_oversized_trusted_marker_is_rejected_without_deleting_sidecars() {
        let (dir, store) = temp_store("marker-oversized");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        let marker = store.cleanup_marker_path(0);
        write_restricted_fixture(&marker, &vec![0xAA; CLEANUP_MARKER_LEN + 4096]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("chmod marker");
        }
        assert!(!store.pending_cleanup_hides_thumb(0));
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(!marker.exists());
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );

        // Repeat with hard-link installation failing so retirement uses the
        // bounded copy fallback: the oversized marker must still retire with
        // a fixed malformed tombstone payload, never report a disappeared
        // marker, and leave the sidecars untouched.
        write_restricted_fixture(&marker, &vec![0xAA; CLEANUP_MARKER_LEN + 4096]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("chmod marker");
        }
        let no_hard_links = |_: &Path, _: &Path| {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "hard links unsupported",
            ))
        };
        store
            .retire_cleanup_marker_with_link(0, &marker, &|_| Ok(()), &no_hard_links)
            .expect("copy-fallback retirement of oversized marker");
        assert!(
            !marker.exists(),
            "oversized marker must retire on copy fallback"
        );
        assert!(!store.has_retirement_tombstone(0));
        assert!(!store.has_pending_cleanup_work(0));
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );

        // A failed sync after copy-fallback installation leaves the bounded
        // malformed replacement in the tombstone, not attacker-sized bytes or
        // anything that parses as an owned cleanup marker; reconciliation
        // clears it without touching sidecars.
        write_restricted_fixture(&marker, &vec![0xAA; CLEANUP_MARKER_LEN + 4096]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("chmod marker");
        }
        store
            .retire_cleanup_marker_with_link(
                0,
                &marker,
                &|_| Err(io::Error::other("sync fail after copy")),
                &no_hard_links,
            )
            .expect_err("failed sync must leave bounded tombstone");
        let interrupted_tombstone = store.cleanup_retirement_tombstone_path(0);
        let tombstone_bytes = fs::read(&interrupted_tombstone).expect("bounded tombstone");
        assert_eq!(tombstone_bytes.len(), CLEANUP_MARKER_LEN);
        assert_eq!(tombstone_bytes, MALFORMED_OVERSIZED_MARKER_PAYLOAD);
        assert!(parse_cleanup_marker(&tombstone_bytes).is_none());
        assert!(!marker.exists());
        assert!(!store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile clears bounded malformed tombstone"));
        assert!(!interrupted_tombstone.exists());
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );

        // The random fallback path must apply the same bounded replacement
        // when every fixed tombstone name is occupied.
        write_restricted_fixture(&marker, &vec![0xAA; CLEANUP_MARKER_LEN + 4096]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("chmod marker");
        }
        let occupied: Vec<PathBuf> = (0..RETIREMENT_TOMBSTONE_ATTEMPTS)
            .map(|attempt| {
                let path = store.cleanup_retirement_tombstone_path_attempt(0, attempt);
                fs::create_dir(&path).expect("occupy tombstone name");
                path
            })
            .collect();
        let pending = retirement_pending_record_path_for_marker(&marker);
        store
            .retire_cleanup_marker_with_link(
                0,
                &marker,
                &|_| Err(io::Error::other("sync fail after random copy")),
                &no_hard_links,
            )
            .expect_err("failed sync must leave random pending retirement");
        assert!(!marker.exists());
        assert!(pending.exists());
        let pending_bytes = fs::read(&pending).expect("bounded pending record");
        assert!(pending_bytes.len() <= RETIREMENT_PENDING_RECORD_MAX_LEN);
        assert_eq!(
            &pending_bytes[..CLEANUP_MARKER_LEN],
            &MALFORMED_OVERSIZED_MARKER_PAYLOAD[..]
        );
        assert!(parse_retirement_pending_record(&pending, &pending_bytes).is_none());
        let fallback_tombstone = parse_retirement_pending_record_target(&pending, &pending_bytes)
            .expect("malformed pending record must still name its bounded tombstone");
        assert_eq!(
            fs::read(&fallback_tombstone).expect("bounded fallback tombstone"),
            MALFORMED_OVERSIZED_MARKER_PAYLOAD
        );
        assert!(!store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile clears malformed random pending retirement"));
        assert!(!pending.exists());
        assert!(!store.has_retirement_tombstone(0));
        assert!(!store.has_pending_cleanup_work(0));
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );

        write_restricted_fixture(&marker, &vec![0xAA; CLEANUP_MARKER_LEN + 4096]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("chmod marker");
        }
        store
            .retire_cleanup_marker_with_link(0, &marker, &|_| Ok(()), &no_hard_links)
            .expect("copy-fallback random retirement of oversized marker");
        assert!(
            !marker.exists(),
            "oversized marker must retire through random fallback"
        );
        assert!(!store.has_retirement_tombstone(0));
        assert!(!store.has_pending_cleanup_work(0));
        for path in &occupied {
            assert!(path.is_dir(), "occupied tombstone name must stay untouched");
        }
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_reconciliation_handles_mixed_changed_and_legacy_sidecars() {
        let (dir, store) = temp_store("marker-mixed");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");

        // Only the thumbnail changes; the metadata is still the legacy one.
        fs::write(store.thumb_path(0), b"successor thumb").expect("successor thumb");
        assert!(!store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));
        let info = store.info(0);
        assert!(info.has_thumb, "changed thumbnail must be shown");
        assert_eq!(
            info.name, "Slot 0",
            "unchanged legacy metadata stays hidden"
        );
        assert_eq!(store.read_meta(0).name, "Slot 0");

        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"successor thumb",
            "changed sidecar must survive"
        );
        assert!(
            !store.meta_path(0).exists(),
            "unchanged legacy metadata must be removed"
        );

        // The symmetric case: only metadata changes, legacy thumbnail remains.
        fs::write(store.state_path(1), b"UNKOST25 checkpoint").expect("state1");
        fs::write(store.thumb_path(1), b"legacy thumb").expect("thumb1");
        fs::write(store.meta_path(1), b"name=Legacy\n").expect("meta1");
        store
            .write_cleanup_marker(1, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker1");
        store
            .write_meta(
                1,
                &SlotMeta {
                    name: "New".into(),
                    frame: 1,
                    saved_unix: 2,
                },
            )
            .expect("successor meta1");
        assert!(store.pending_cleanup_hides_thumb(1));
        assert!(!store.pending_cleanup_hides_meta(1));
        assert_eq!(store.info(1).name, "New");
        assert!(store
            .reconcile_cleanup_marker_in_test(1)
            .expect("reconcile1"));
        assert!(!store.thumb_path(1).exists());
        assert!(fs::read_to_string(store.meta_path(1))
            .expect("meta1")
            .contains("name=New"));
        assert!(!store.has_cleanup_marker(1));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_absent_sidecar_is_not_removed_after_successor_creates_it() {
        let (dir, store) = temp_store("marker-absent-sidecar");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        // Cloning successor sidecars after marker creation.
        fs::write(store.thumb_path(0), b"new thumb").expect("new thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "New".into(),
                    frame: 1,
                    saved_unix: 2,
                },
            )
            .expect("new meta");
        assert!(!store.pending_cleanup_hides_thumb(0));
        assert!(!store.pending_cleanup_hides_meta(0));
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(fs::read(store.thumb_path(0)).expect("thumb"), b"new thumb");
        assert!(store.meta_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_older_eight_byte_marker_is_conservative() {
        let (dir, store) = temp_store("marker-old-format");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        let mut backup = store.state_path(0).into_os_string();
        backup.push(".legacy");
        let backup_path = PathBuf::from(backup);
        fs::write(&backup_path, b"UNKOST24 legacy").expect("backup");
        // An older marker recorded only the eight-byte magic.
        let old_marker = store.cleanup_marker_path(0);
        write_restricted_fixture(&old_marker, b"UNKOST25");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&old_marker, fs::Permissions::from_mode(0o600))
                .expect("chmod old marker");
        }
        assert!(!store.pending_cleanup_hides_thumb(0));
        assert!(!store.pending_cleanup_hides_meta(0));
        assert_eq!(store.read_meta(0).name, "Legacy");
        assert!(store.info(0).has_thumb);
        assert!(
            !store
                .reconcile_cleanup_marker_in_test(0)
                .expect("reconcile"),
            "malformed marker over current-format state is ignored"
        );
        assert!(store.has_cleanup_marker(0));
        assert!(backup_path.exists());
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn untrusted_tombstones_do_not_block_marker_retirement() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let (dir, store) = temp_store("marker-untrusted-tombstone");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        // Occupy the primary tombstone name with a permissive regular file,
        // the first alternate with a symlink and the second with a directory.
        // None of these is trusted, so none may be removed or block
        // retirement.
        let primary = store.cleanup_retirement_tombstone_path(0);
        fs::write(&primary, b"foreign tombstone").expect("primary tombstone");
        fs::set_permissions(&primary, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        let alt1 = store.cleanup_retirement_tombstone_path_attempt(0, 1);
        let victim = dir.join("tombstone-victim");
        fs::write(&victim, b"victim bytes").expect("victim");
        symlink(&victim, &alt1).expect("alt symlink");
        let alt2 = store.cleanup_retirement_tombstone_path_attempt(0, 2);
        fs::create_dir(&alt2).expect("alt directory");

        assert!(
            !store.has_retirement_tombstone(0),
            "untrusted tombstone entries are not trusted"
        );
        assert!(
            store
                .reconcile_cleanup_marker_in_test(0)
                .expect("reconcile"),
            "marker retirement must proceed past untrusted tombstones"
        );
        assert!(!marker.exists(), "marker retired through another name");
        assert!(!store.has_cleanup_marker(0));
        assert!(!store.thumb_path(0).exists());
        assert_eq!(
            fs::read(&primary).expect("primary tombstone"),
            b"foreign tombstone",
            "untrusted primary tombstone must remain untouched"
        );
        assert!(
            fs::symlink_metadata(&alt1)
                .expect("alt1")
                .file_type()
                .is_symlink(),
            "untrusted symlink tombstone must remain untouched"
        );
        assert_eq!(fs::read(&victim).expect("victim"), b"victim bytes");
        assert!(alt2.is_dir(), "untrusted directory tombstone remains");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn full_untrusted_fixed_tombstone_namespace_does_not_block_retirement() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("marker-full-untrusted-tombstones");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        // A shared-directory participant can reserve every fixed candidate
        // name with untrusted entries. None may be removed or overwritten, yet
        // the trusted marker must still retire through the random fallback.
        let mut untrusted = Vec::new();
        for attempt in 0..RETIREMENT_TOMBSTONE_ATTEMPTS {
            let path = store.cleanup_retirement_tombstone_path_attempt(0, attempt);
            fs::write(&path, format!("foreign-{attempt}")).expect("untried tombstone");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod 644");
            untrusted.push((path, format!("foreign-{attempt}")));
        }
        let occupied_pending = retirement_pending_record_path_for_marker(&marker);
        fs::write(&occupied_pending, b"foreign pending").expect("occupied pending record");
        fs::set_permissions(&occupied_pending, fs::Permissions::from_mode(0o644))
            .expect("chmod pending record");
        let occupied_pending_alt = retirement_pending_record_path_for_marker_attempt(&marker, 1);
        fs::create_dir(&occupied_pending_alt).expect("occupied alternate pending record");
        assert!(!store.has_retirement_tombstone(0));

        assert!(
            store
                .reconcile_cleanup_marker_in_test(0)
                .expect("reconcile must retire past the full fixed namespace"),
            "trusted marker must retire despite reserved fixed names"
        );
        assert!(!marker.exists(), "marker must be retired");
        assert!(!store.has_cleanup_marker(0));
        assert!(!store.has_retirement_tombstone(0));
        assert!(!store.has_pending_cleanup_work(0));
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        for (path, expected) in &untrusted {
            assert_eq!(
                fs::read(path).expect("untrusted tombstone"),
                expected.as_bytes(),
                "untrusted entry must remain untouched"
            );
        }
        assert_eq!(
            fs::read(&occupied_pending).expect("untrusted pending record"),
            b"foreign pending",
            "untaken pending record must remain untouched"
        );
        assert!(
            occupied_pending_alt.is_dir(),
            "untrusted alternate pending record must remain untouched"
        );
        assert!(
            !retirement_pending_record_path_for_marker_attempt(&marker, 2).exists(),
            "allocated pending record must be cleared after retirement"
        );
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("dir")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".retiring.r"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "random fallback tombstone must be cleared"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn random_fallback_tombstone_is_discovered_and_cleared() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("marker-random-tombstone");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let mut untrusted = Vec::new();
        for attempt in 0..RETIREMENT_TOMBSTONE_ATTEMPTS {
            let path = store.cleanup_retirement_tombstone_path_attempt(0, attempt);
            fs::write(&path, format!("foreign-{attempt}")).expect("tombstone");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod 644");
            untrusted.push(path);
        }

        let err = store
            .retire_cleanup_marker_with_link(
                0,
                &marker,
                &|_| Err(io::Error::other("retirement directory sync failed")),
                &|from, to| fs::hard_link(from, to),
            )
            .expect_err("failing retirement sync must be reported");
        assert_eq!(err.kind(), io::ErrorKind::Other);
        assert!(!marker.exists(), "marker moved to the random tombstone");
        assert!(
            store.has_retirement_tombstone(0),
            "random fallback tombstone must be discovered"
        );
        assert!(store.has_pending_cleanup_work(0));

        // Reconciliation discovers the random tombstone, syncs it and clears
        // it without touching the pre-existing untrusted fixed entries.
        assert!(
            !store
                .reconcile_cleanup_marker_in_test(0)
                .expect("reconcile clears random tombstone"),
            "tombstone-only reconcile has no pending marker"
        );
        assert!(!store.has_retirement_tombstone(0));
        assert!(!store.has_pending_cleanup_work(0));
        for (attempt, path) in untrusted.iter().enumerate() {
            assert_eq!(
                fs::read(path).expect("untrusted tombstone"),
                format!("foreign-{attempt}").as_bytes()
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn pending_cleanup_prefilter_reuses_directory_snapshot_across_slots() {
        let (dir, store) = temp_store("prefilter-snapshot");

        // Slot 0: marker created while the state existed, then state removed
        // so prefilter must find the alternate marker identity.
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state 0");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker 0");
        fs::remove_file(store.state_path(0)).expect("remove state 0");

        // Slot 1: ordinary marker beside live state.
        fs::write(store.state_path(1), b"UNKOST25 checkpoint").expect("state 1");
        store
            .write_cleanup_marker(1, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker 1");

        // Slot 2: random fallback pending retirement whose fixed tombstone
        // namespace is occupied; discovered through pending record and listing.
        fs::write(store.state_path(2), b"UNKOST25 checkpoint").expect("state 2");
        store
            .write_cleanup_marker(2, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker 2");
        let marker2 = store.cleanup_marker_path(2);
        for attempt in 0..RETIREMENT_TOMBSTONE_ATTEMPTS {
            let path = store.cleanup_retirement_tombstone_path_attempt(2, attempt);
            fs::write(&path, format!("foreign-{attempt}")).expect("tombstone 2");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
                    .expect("chmod tombstone 2");
            }
        }
        store
            .retire_cleanup_marker_with_link(
                2,
                &marker2,
                &|_| Err(io::Error::other("retirement sync failed")),
                &|from, to| fs::hard_link(from, to),
            )
            .expect_err("random fallback retirement sync must fail");

        let snapshot = DirectoryEntrySnapshot::scan(&dir);
        assert!(snapshot.names.is_some(), "readable directory snapshot");
        let flags = store.pending_cleanup_work_flags();
        for slot in 0..SLOT_COUNT {
            assert_eq!(
                flags[usize::from(slot)],
                store.has_pending_cleanup_work(slot),
                "snapshot prefilter must match direct prefilter for slot {slot}"
            );
            assert_eq!(
                flags[usize::from(slot)],
                store.has_pending_cleanup_work_with_snapshot(slot, &snapshot)
            );
        }
        assert!([flags[0], flags[1], flags[2], flags[3]] == [true, true, true, false]);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn pending_cleanup_prefilter_unreadable_directory_keeps_pending_record_lookup() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("prefilter-unreadable");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        for attempt in 0..RETIREMENT_TOMBSTONE_ATTEMPTS {
            let path = store.cleanup_retirement_tombstone_path_attempt(0, attempt);
            fs::write(&path, format!("foreign-{attempt}")).expect("tombstone");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        }
        store
            .retire_cleanup_marker_with_link(
                0,
                &marker,
                &|_| Err(io::Error::other("retirement sync failed")),
                &|from, to| fs::hard_link(from, to),
            )
            .expect_err("random fallback retirement sync must fail");
        assert!(store.has_pending_cleanup_work(0));

        let original_mode = fs::metadata(&dir)
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o300)).expect("chmod dir");
        if fs::read_dir(&dir).is_ok() {
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(dir);
            return;
        }

        let snapshot = DirectoryEntrySnapshot::scan(&dir);
        assert!(snapshot.names.is_none(), "listing must be unavailable");
        assert!(
            store.has_pending_cleanup_work_with_snapshot(0, &snapshot),
            "pending record must still be found when snapshot cannot list"
        );
        let flags = store.pending_cleanup_work_flags();
        assert!(flags[0]);
        assert!(store.has_pending_cleanup_work(0));

        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn retirement_candidates_handle_large_entry_set_and_keep_order() {
        let (dir, store) = temp_store("tombstone-large-candidates");
        let marker = store.cleanup_marker_path(0);
        let marker_name = marker
            .file_name()
            .and_then(|name| name.to_str())
            .expect("marker name");
        let parent = marker.parent().expect("marker parent").to_path_buf();
        let names: Vec<String> = (0..2500u32)
            .map(|index| format!("{marker_name}.retiring.r{index:016x}"))
            .collect();
        let snapshot = DirectoryEntrySnapshot {
            directory: parent.clone(),
            names: Some(names.clone()),
        };

        let candidates =
            retirement_tombstone_candidates_for_marker_with_snapshot(&marker, Some(&snapshot));
        let unique: HashSet<&PathBuf> = candidates.iter().collect();
        assert_eq!(
            unique.len(),
            candidates.len(),
            "large candidate scan must not duplicate entries"
        );
        assert_eq!(
            candidates.len(),
            RETIREMENT_TOMBSTONE_ATTEMPTS as usize
                + names.len()
                + RETIREMENT_PENDING_RECORD_ATTEMPTS as usize
        );
        let first_dynamic = parent.join(&names[0]);
        let last_dynamic = parent.join(names.last().expect("last dynamic name"));
        let pending = retirement_pending_record_path_for_marker_attempt(&marker, 0);
        let first_pos = candidates
            .iter()
            .position(|path| path == &first_dynamic)
            .expect("first dynamic candidate present");
        let last_pos = candidates
            .iter()
            .position(|path| path == &last_dynamic)
            .expect("last dynamic candidate present");
        let pending_pos = candidates
            .iter()
            .position(|path| path == &pending)
            .expect("primary pending record present");
        assert!(
            first_pos < last_pos && last_pos < pending_pos,
            "discovered fallback tombstones must precede pending records"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn random_fallback_pending_retirement_blocks_without_dir_read() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("marker-random-unreadable");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        for attempt in 0..RETIREMENT_TOMBSTONE_ATTEMPTS {
            let path = store.cleanup_retirement_tombstone_path_attempt(0, attempt);
            fs::write(&path, format!("foreign-{attempt}")).expect("tombstone");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        }

        // Occupy the primary pending-record name with an untrusted entry so
        // retirement must use an alternate deterministic record name.
        let occupied_pending = retirement_pending_record_path_for_marker(&marker);
        fs::write(&occupied_pending, b"foreign pending").expect("foreign pending record");
        fs::set_permissions(&occupied_pending, fs::Permissions::from_mode(0o644))
            .expect("chmod foreign pending");

        // Leave the marker retired into a random-suffix tombstone with only
        // the deterministic pending record naming it.
        store
            .retire_cleanup_marker_with_link(
                0,
                &marker,
                &|_| Err(io::Error::other("retirement directory sync failed")),
                &|from, to| fs::hard_link(from, to),
            )
            .expect_err("failing retirement sync must be reported");
        assert!(!marker.exists(), "marker moved to the random tombstone");
        assert!(store.has_retirement_tombstone(0));
        assert!(store.has_pending_cleanup_work(0));
        let alternate_pending = retirement_pending_record_path_for_marker_attempt(&marker, 1);
        assert!(
            alternate_pending.exists(),
            "alternate pending record must name the fallback tombstone"
        );

        let original_mode = fs::metadata(&dir)
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o300)).expect("chmod dir");
        if fs::read_dir(&dir).is_ok() {
            // Root or CAP_DAC_OVERRIDE can still list the directory.
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(dir);
            return;
        }

        // Discovery must not depend on directory listing: the deterministic
        // pending record names the fallback tombstone, so a failing sync blocks
        // reconciliation instead of silently skipping the pending retirement.
        let blocked = store.reconcile_cleanup_marker_with_sync(0, |_| {
            Err(io::Error::other("directory sync blocked"))
        });
        assert!(blocked.is_err(), "pending retirement must block on sync");
        assert!(store.has_retirement_tombstone(0));
        assert!(store.has_pending_cleanup_work(0));

        // Once the sync succeeds reconciliation clears the fallback tombstone
        // and its pending record even with the directory still unreadable.
        let outcome = store
            .reconcile_cleanup_marker_with_sync(0, |_| Ok(()))
            .expect("retry clears pending retirement");
        assert!(!outcome, "tombstone-only reconcile has no pending marker");
        assert!(!store.has_retirement_tombstone(0));
        assert!(!store.has_pending_cleanup_work(0));
        assert!(
            !alternate_pending.exists(),
            "allocated pending record cleared"
        );
        assert_eq!(
            fs::read(&occupied_pending).expect("foreign pending record"),
            b"foreign pending",
            "untrusted primary pending record must remain untouched"
        );

        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_directory_pending_retirement_defers_and_retains_record() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("marker-unreadable-pending-defer");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"fresh thumb").expect("thumb");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        for attempt in 0..RETIREMENT_TOMBSTONE_ATTEMPTS {
            let path = store.cleanup_retirement_tombstone_path_attempt(0, attempt);
            fs::write(&path, format!("foreign-{attempt}")).expect("tombstone");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        }
        store
            .retire_cleanup_marker_with_link(
                0,
                &marker,
                &|_| Err(io::Error::other("retirement directory sync failed")),
                &|from, to| fs::hard_link(from, to),
            )
            .expect_err("failing retirement sync must be reported");
        assert!(store.has_retirement_tombstone(0));
        assert!(store.has_pending_cleanup_work(0));

        let original_mode = fs::metadata(&dir)
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o300)).expect("chmod dir");
        if fs::read_dir(&dir).is_ok() {
            // Root or CAP_DAC_OVERRIDE can still list the directory.
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(dir);
            return;
        }

        // The parent directory cannot be opened for syncing, so reconciliation
        // must defer like an unsupported directory sync rather than block
        // saves/renames, retaining the pending retirement record and tombstone.
        assert!(!store
            .reconcile_cleanup_marker(0)
            .expect("permission-limited directory sync must defer"));
        assert!(store.has_retirement_tombstone(0));
        assert!(store.has_pending_cleanup_work(0));
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 checkpoint"
        );

        // Known-path writes still work while the record is retained.
        fs::write(store.state_path(0), b"UNKOST25 successor").expect("successor state");
        fs::write(store.thumb_path(0), b"successor thumb").expect("successor thumb");
        let diagnostic = store
            .delete_with_diagnostic(0)
            .expect("cleanup deletion must proceed with a pending diagnostic")
            .expect("pending cleanup diagnostic");
        assert!(
            diagnostic.contains("cleanup record retirement pending")
                || diagnostic.contains("pending cleanup retirement"),
            "diagnostic: {diagnostic}"
        );
        assert!(!store.state_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        let pending = retirement_pending_record_path_for_marker(&marker);
        assert!(pending.exists(), "pending retirement record must remain");
        assert!(
            retirement_tombstone_candidates_for_marker(&marker)
                .into_iter()
                .any(|tombstone| marker_entry_trusted(&tombstone).unwrap_or(false)),
            "random fallback tombstone must remain"
        );
        assert!(store.has_pending_cleanup_work(0));

        // Once directory reads are restored, reconciliation clears the held
        // retirement record and tombstone.
        fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode))
            .expect("restore chmod");
        assert!(!store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile clears retained tombstone"));
        assert!(!pending.exists());
        assert!(
            !retirement_tombstone_candidates_for_marker(&marker)
                .into_iter()
                .any(|tombstone| marker_entry_trusted(&tombstone).unwrap_or(false)),
            "retained tombstone must be cleared after restore"
        );
        assert!(!store.has_pending_cleanup_work(0));

        let _ = fs::remove_dir_all(dir);
    }

    /// Returns true when the directory actually denies entry creation for the
    /// current process, or false when root/CAP_DAC_OVERRIDE still allows it.
    #[cfg(unix)]
    fn directory_denies_creation(dir: &Path) -> bool {
        let probe = dir.join(".unko-write-probe");
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
        {
            Ok(file) => {
                drop(file);
                let _ = fs::remove_file(&probe);
                false
            }
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => true,
            Err(err) => panic!("unexpected directory creation probe error: {err}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn permission_limited_sidecar_cleanup_defers_and_retains_marker_and_sidecars() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("cleanup-entry-permission-sidecar");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        let original_mode = fs::metadata(&dir)
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).expect("chmod 0555");
        if !directory_denies_creation(&dir) {
            // Root or CAP_DAC_OVERRIDE bypasses the permission denial.
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(dir);
            return;
        }

        let outcome = store.reconcile_cleanup_marker(0);
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
        assert!(
            !outcome.expect("permission-limited sidecar cleanup must defer"),
            "deferred cleanup must report no reconciliation"
        );
        assert!(marker.exists(), "trusted marker must remain for retry");
        assert!(
            store.thumb_path(0).exists(),
            "unremoved legacy thumbnail must remain"
        );
        assert!(
            store.meta_path(0).exists(),
            "unremoved legacy metadata must remain"
        );
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 checkpoint"
        );

        // Once directory writes are permitted again, reconciliation completes
        // the retained cleanup.
        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile after restoring directory permissions"));
        assert!(!marker.exists(), "marker must retire after retry");
        assert!(!store.thumb_path(0).exists(), "thumbnail must be removed");
        assert!(!store.meta_path(0).exists(), "metadata must be removed");
        assert!(!store.has_pending_cleanup_work(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn permission_limited_marker_retirement_defers_and_retains_marker() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("cleanup-entry-permission-retire");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        let original_mode = fs::metadata(&dir)
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).expect("chmod 0555");
        if !directory_denies_creation(&dir) {
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(dir);
            return;
        }

        let outcome = store.reconcile_cleanup_marker(0);
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
        assert!(
            !outcome.expect("permission-limited marker retirement must defer"),
            "deferred retirement must report no reconciliation"
        );
        assert!(marker.exists(), "trusted marker must remain for retry");
        assert!(
            !store.has_retirement_tombstone(0),
            "no retirement tombstone may be created"
        );
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 checkpoint"
        );

        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile after restoring directory permissions"));
        assert!(!marker.exists(), "marker must retire after retry");
        assert!(!store.has_pending_cleanup_work(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn permission_limited_tombstone_removal_defers_and_retains_tombstone() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("cleanup-entry-permission-tombstone");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        // Fail the retirement sync so a trusted tombstone is left in place.
        store
            .retire_cleanup_marker_with_link(
                0,
                &marker,
                &|_| Err(io::Error::other("retirement sync failed")),
                &|from, to| fs::hard_link(from, to),
            )
            .expect_err("failing retirement sync must be reported");
        assert!(store.has_retirement_tombstone(0));
        let tombstone = retirement_tombstone_candidates_for_marker(&marker)
            .into_iter()
            .find(|candidate| marker_entry_trusted(candidate).unwrap_or(false))
            .expect("trusted retirement tombstone");

        let original_mode = fs::metadata(&dir)
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).expect("chmod 0555");
        if !directory_denies_creation(&dir) {
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(dir);
            return;
        }

        let outcome = store.reconcile_cleanup_marker(0);
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
        assert!(
            !outcome.expect("permission-limited tombstone removal must defer"),
            "deferred tombstone clearing must report no reconciliation"
        );
        assert!(
            tombstone.exists(),
            "trusted tombstone must remain for retry"
        );
        assert!(store.has_pending_cleanup_work(0));
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST25 checkpoint"
        );

        assert!(!store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile clears tombstone after restoring permissions"));
        assert!(!tombstone.exists(), "tombstone must clear after retry");
        assert!(!store.has_retirement_tombstone(0));
        assert!(!store.has_pending_cleanup_work(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn oversized_pending_retirement_record_is_rejected_without_full_read() {
        let (dir, store) = temp_store("pending-oversized");
        let marker = store.cleanup_marker_path(0);
        let pending = retirement_pending_record_path_for_marker(&marker);
        let marker_name = marker
            .file_name()
            .and_then(|name| name.to_str())
            .expect("name");
        let target = format!("{marker_name}.retiring.r{:016x}", 0x1234);
        let marker_payload = encode_cleanup_marker(
            b"UNKOST25",
            7,
            true,
            SidecarFingerprint { len: 0, hash: 0 },
            None,
            None,
        );
        let mut valid = marker_payload;
        valid.extend_from_slice(target.as_bytes());
        assert_eq!(valid.len(), RETIREMENT_PENDING_RECORD_MAX_LEN);
        write_restricted_fixture(&pending, &valid);
        assert_eq!(
            read_regular_file_bounded(&pending, RETIREMENT_PENDING_RECORD_MAX_LEN)
                .expect("bounded read")
                .as_deref(),
            Some(valid.as_slice())
        );
        assert!(parse_retirement_pending_record(&pending, &valid).is_some());

        // One byte past the maximum valid encoded length is rejected before
        // parsing.
        fs::remove_file(&pending).expect("remove valid record");
        let mut oversized = valid.clone();
        oversized.push(b'0');
        write_restricted_fixture(&pending, &oversized);
        assert!(
            read_regular_file_bounded(&pending, RETIREMENT_PENDING_RECORD_MAX_LEN)
                .expect("bounded read")
                .is_none()
        );

        // An arbitrarily large record is rejected without being fully buffered
        // and candidate discovery ignores its recorded target.
        fs::remove_file(&pending).expect("remove oversized record");
        write_restricted_fixture(
            &pending,
            &vec![0xAA; RETIREMENT_PENDING_RECORD_MAX_LEN + 65536],
        );
        assert!(
            read_regular_file_bounded(&pending, RETIREMENT_PENDING_RECORD_MAX_LEN)
                .expect("bounded read")
                .is_none()
        );
        let candidates = retirement_tombstone_candidates_for_marker(&marker);
        assert!(!candidates.contains(&dir.join(&target)));
        assert!(candidates.contains(&pending));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn oversized_trusted_pending_record_reconciles_with_bounded_clear() {
        let (dir, store) = temp_store("pending-oversized-reconcile");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        let marker = store.cleanup_marker_path(0);
        let pending = retirement_pending_record_path_for_marker(&marker);
        write_restricted_fixture(
            &pending,
            &vec![0xAA; RETIREMENT_PENDING_RECORD_MAX_LEN + 65536],
        );
        assert!(store.has_pending_cleanup_work(0));
        assert!(!store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile clears oversized pending record"));
        assert!(
            !pending.exists(),
            "oversized trusted pending record must be cleared without a full read"
        );
        assert!(!store.has_pending_cleanup_work(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn valid_pending_record_restore_after_failed_sync_preserves_full_bytes() {
        let (dir, store) = temp_store("pending-restore-valid");
        let marker = store.cleanup_marker_path(0);
        let pending = retirement_pending_record_path_for_marker(&marker);
        let marker_name = marker
            .file_name()
            .and_then(|name| name.to_str())
            .expect("name");
        let target = format!("{marker_name}.retiring.r{:016x}", 0x5678);
        let mut valid = encode_cleanup_marker(
            b"UNKOST25",
            7,
            true,
            SidecarFingerprint { len: 0, hash: 0 },
            None,
            None,
        );
        valid.extend_from_slice(target.as_bytes());
        write_restricted_fixture(&pending, &valid);

        let calls = std::cell::Cell::new(0u32);
        let err = store
            .clear_retirement_tombstone(0, &pending, &|_| {
                let call = calls.get() + 1;
                calls.set(call);
                if call == 2 {
                    Err(io::Error::other("post-removal sync failed"))
                } else {
                    Ok(())
                }
            })
            .expect_err("post-removal sync failure");
        assert!(
            err.to_string().contains("post-removal sync failed"),
            "err: {err}"
        );
        assert_eq!(calls.get(), 2);
        assert_eq!(
            fs::read(&pending).expect("restored pending record"),
            valid,
            "complete valid pending record payload must be restored"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn tombstone_read_error_leaves_tombstone_in_place() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("tombstone-read-error");
        let pending = retirement_pending_record_path_for_marker(&store.cleanup_marker_path(0));
        write_restricted_fixture(&pending, b"UNKOST25 payload");
        fs::set_permissions(&pending, fs::Permissions::from_mode(0o000)).expect("chmod 000");
        if fs::File::open(&pending).is_ok() {
            let _ = fs::set_permissions(&pending, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let err = store
            .clear_retirement_tombstone(0, &pending, &|_| Ok(()))
            .expect_err("tombstone read error must be reported");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(pending.exists(), "tombstone must remain after read failure");
        let _ = fs::set_permissions(&pending, fs::Permissions::from_mode(0o600));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_directory_without_cleanup_history_reconciles_without_sync() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("marker-no-history-unreadable");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        let original_mode = fs::metadata(&dir)
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o300)).expect("chmod dir");
        if fs::read_dir(&dir).is_ok() {
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(dir);
            return;
        }

        assert!(!store.has_pending_cleanup_work(0));
        let outcome = store
            .reconcile_cleanup_marker_with_sync(0, |_| {
                panic!("no cleanup history must not sync the parent directory")
            })
            .expect("ordinary reconcile without history");
        assert!(!outcome);

        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(original_mode));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reconcile_clears_trusted_alternate_tombstone_variant() {
        let (dir, store) = temp_store("tombstone-alt-clear");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        let primary = store.cleanup_retirement_tombstone_path(0);
        fs::create_dir(&primary).expect("untrusted primary tombstone dir");
        let alt = store.cleanup_retirement_tombstone_path_attempt(0, 3);
        store
            .restore_cleanup_marker(0, &alt, b"retiring")
            .expect("trusted alternate tombstone");
        assert!(store.has_retirement_tombstone(0));

        let calls = std::cell::Cell::new(0u32);
        let outcome = store
            .reconcile_cleanup_marker_with_sync(0, |_path| {
                calls.set(calls.get() + 1);
                Ok(())
            })
            .expect("reconcile");
        assert!(!outcome, "tombstone-only reconcile has no pending marker");
        assert_eq!(calls.get(), 2, "sync before and after tombstone removal");
        assert!(!alt.exists(), "trusted alternate tombstone must be removed");
        assert!(
            primary.is_dir(),
            "untrusted primary tombstone must remain untouched"
        );
        assert!(!store.has_retirement_tombstone(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reconcile_defers_sidecar_and_marker_cleanup_without_directory_sync() {
        use std::cell::Cell;

        let (dir, store) = temp_store("reconcile-no-dir-sync");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let marker_bytes = fs::read(&marker).expect("marker bytes");

        let calls = Cell::new(0u32);
        let outcome = store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                0,
                |_path| {
                    calls.set(calls.get() + 1);
                    Ok(())
                },
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                false,
            )
            .expect("unsupported directory sync must not error");
        assert!(
            !outcome,
            "unsupported directory sync must report no reconciliation"
        );
        assert_eq!(
            calls.get(),
            0,
            "unsupported directory sync must not touch the directory"
        );
        assert!(marker.exists(), "marker must be retained");
        assert_eq!(fs::read(&marker).expect("marker bytes"), marker_bytes);
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb",
            "legacy thumbnail must be retained"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n",
            "legacy metadata must be retained"
        );
        assert!(!store.has_retirement_tombstone(0));
        assert!(
            store.pending_cleanup_hides_thumb(0),
            "retained marker must keep hiding the legacy thumbnail"
        );
        assert!(
            store.pending_cleanup_hides_meta(0),
            "retained marker must keep hiding the legacy metadata"
        );

        // The supported (Unix) path still removes sidecars and retires the
        // marker durably through the tombstone sequence.
        let calls = Cell::new(0u32);
        assert!(store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                0,
                |_path| {
                    calls.set(calls.get() + 1);
                    Ok(())
                },
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                true,
            )
            .expect("supported directory sync must reconcile"));
        assert!(
            calls.get() >= 2,
            "durable retirement must sync the directory"
        );
        assert!(!marker.exists(), "marker must be retired");
        assert!(!store.thumb_path(0).exists(), "legacy thumbnail removed");
        assert!(!store.meta_path(0).exists(), "legacy metadata removed");
        assert!(!store.has_retirement_tombstone(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_retirement_sync_failure_keeps_tombstone_for_retry() {
        let (dir, store) = temp_store("marker-final-sync-fail");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let tombstone = store.cleanup_retirement_tombstone_path(0);
        let marker_bytes = fs::read(&marker).expect("marker bytes");

        let calls = std::cell::Cell::new(0u32);
        let err = store
            .reconcile_cleanup_marker_with_sync(0, |_path| {
                let call = calls.get() + 1;
                calls.set(call);
                if call == 3 {
                    Err(io::Error::other("final sync failed"))
                } else {
                    Ok(())
                }
            })
            .expect_err("failed retirement sync must be reported");
        assert_eq!(
            calls.get(),
            3,
            "pre-sidecar sync, sidecar sync, then failing tombstone-rename sync"
        );
        assert!(err.to_string().contains("final sync failed"), "err: {err}");
        assert!(
            !store.has_cleanup_marker(0),
            "marker was renamed to the retirement tombstone"
        );
        assert!(
            store.has_retirement_tombstone(0),
            "tombstone must remain so retirement can be retried"
        );
        assert_eq!(
            fs::read(&tombstone).expect("tombstone bytes"),
            marker_bytes,
            "tombstone must keep the marker bytes"
        );
        assert!(!marker.exists());
        assert!(
            !store.thumb_path(0).exists(),
            "the legacy sidecar was already removed before the failed sync"
        );

        // A later reconciliation clears the tombstone and does not report a
        // marker; it must sync before and after removing the tombstone.
        let retry_calls = std::cell::Cell::new(0u32);
        assert!(!store
            .reconcile_cleanup_marker_with_sync(0, |_path| {
                retry_calls.set(retry_calls.get() + 1);
                Ok(())
            })
            .expect("retry"));
        assert_eq!(
            retry_calls.get(),
            2,
            "sync before and after tombstone removal"
        );
        assert!(!store.has_retirement_tombstone(0));
        assert!(!tombstone.exists());
        assert!(!marker.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reconcile_clears_tombstone_after_syncing() {
        let (dir, store) = temp_store("tombstone-clear");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        let tombstone = store.cleanup_retirement_tombstone_path(0);
        store
            .restore_cleanup_marker(0, &tombstone, b"retiring")
            .expect("create trusted tombstone");

        let calls = std::cell::Cell::new(0u32);
        let first_saw_tombstone = std::cell::Cell::new(false);
        let outcome = store
            .reconcile_cleanup_marker_with_sync(0, |_path| {
                let call = calls.get() + 1;
                calls.set(call);
                if call == 1 {
                    first_saw_tombstone.set(tombstone.exists());
                }
                Ok(())
            })
            .expect("tombstone reconcile");
        assert!(!outcome, "tombstone-only reconcile has no pending marker");
        assert_eq!(calls.get(), 2, "sync before and after tombstone removal");
        assert!(
            first_saw_tombstone.get(),
            "first sync must happen before tombstone removal"
        );
        assert!(!tombstone.exists(), "tombstone must be removed");
        assert!(!store.has_retirement_tombstone(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_tombstone_sync_keeps_it_and_blocks_save() {
        let (dir, store) = temp_store("tombstone-sync-fail");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        let tombstone = store.cleanup_retirement_tombstone_path(0);
        store
            .restore_cleanup_marker(0, &tombstone, b"retiring")
            .expect("create trusted tombstone");

        // Failure of the first sync leaves the tombstone untouched.
        let err = store
            .reconcile_cleanup_marker_with_sync(0, |_path| {
                Err(io::Error::other("tombstone pre-sync failed"))
            })
            .expect_err("tombstone sync failure must block reconciliation");
        assert!(
            err.to_string().contains("tombstone pre-sync failed"),
            "err: {err}"
        );
        assert!(
            tombstone.exists(),
            "tombstone must remain after failed sync"
        );
        assert!(store.has_retirement_tombstone(0));

        // Failure of the sync after tombstone removal restores it so the
        // retirement still blocks the next save.
        let calls = std::cell::Cell::new(0u32);
        let err = store
            .reconcile_cleanup_marker_with_sync(0, |_path| {
                let call = calls.get() + 1;
                calls.set(call);
                if call == 2 {
                    Err(io::Error::other("tombstone post-sync failed"))
                } else {
                    Ok(())
                }
            })
            .expect_err("failed post-removal tombstone sync must be reported");
        assert_eq!(calls.get(), 2);
        assert!(
            err.to_string().contains("tombstone post-sync failed"),
            "err: {err}"
        );
        assert!(
            tombstone.exists() && store.has_retirement_tombstone(0),
            "tombstone must be restored when the post-removal sync fails"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn tombstone_restore_read_does_not_follow_replaced_symlink() {
        let (dir, store) = temp_store("tombstone-read-symlink");
        let tombstone = store.cleanup_retirement_tombstone_path(0);
        store
            .restore_cleanup_marker(0, &tombstone, b"trusted tombstone bytes")
            .expect("tombstone");
        let victim = dir.join("victim");
        fs::write(&victim, b"victim bytes").expect("victim");

        // Replace the tombstone with a symlink after the initial sync (the
        // TOCTOU window) and fail the post-removal sync so the restore path
        // reads the bytes. The read must not follow the symlink into victim.
        let calls = std::cell::Cell::new(0u32);
        let err = store
            .clear_retirement_tombstone(0, &tombstone, &|_| {
                let call = calls.get() + 1;
                calls.set(call);
                if call == 1 {
                    fs::remove_file(&tombstone).expect("remove tombstone");
                    std::os::unix::fs::symlink(&victim, &tombstone).expect("symlink tombstone");
                }
                if call == 2 {
                    Err(io::Error::other("post-removal sync failed"))
                } else {
                    Ok(())
                }
            })
            .expect_err("post-removal sync failure");
        assert!(
            err.to_string().contains("post-removal sync failed"),
            "err: {err}"
        );
        assert_eq!(
            fs::read(&victim).expect("victim"),
            b"victim bytes",
            "victim contents must be untouched"
        );
        assert!(
            fs::symlink_metadata(&tombstone)
                .expect("restored tombstone")
                .file_type()
                .is_file(),
            "restored tombstone must be a regular file"
        );
        assert_ne!(
            fs::read(&tombstone).expect("restored tombstone bytes"),
            b"victim bytes",
            "symlink target bytes must not be copied into the tombstone"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn normal_marker_retirement_leaves_no_tombstone() {
        let (dir, store) = temp_store("marker-no-tombstone");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let tombstone = store.cleanup_retirement_tombstone_path(0);

        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(!store.has_cleanup_marker(0));
        assert!(!store.has_retirement_tombstone(0));
        assert!(!tombstone.exists());
        assert!(!store.cleanup_marker_path(0).exists());
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn tombstone_fallback_exclusive_copy_retries_occupied_name() {
        let (dir, store) = temp_store("tombstone-fallback");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let marker_bytes = fs::read(&marker).expect("marker bytes");
        let primary = store.cleanup_retirement_tombstone_path(0);
        let next = store.cleanup_retirement_tombstone_path_attempt(0, 1);
        fs::write(&primary, b"foreign tombstone").expect("occupied primary tombstone");

        let fallback = |_: &Path, _: &Path| {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "hard links unsupported",
            ))
        };
        store
            .retire_cleanup_marker_with_link(0, &marker, &|_| Ok(()), &fallback)
            .expect("fallback retirement must copy the marker");
        assert!(!marker.exists(), "marker must be unlinked after fallback");
        assert_eq!(
            fs::read(&primary).expect("primary tombstone"),
            b"foreign tombstone",
            "occupied primary tombstone must not be overwritten"
        );
        assert!(!next.exists(), "fallback tombstone must be cleared");
        assert!(!marker_bytes.is_empty());

        // Fallback installed the exact marker bytes at the next free name
        // before removing it: reconstruct an interrupted case by failing the
        // parent sync after installation.
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker again");
        let bytes = fs::read(&marker).expect("marker bytes");
        let err = store
            .retire_cleanup_marker_with_link(
                0,
                &marker,
                &|_| Err(io::Error::other("sync fail")),
                &fallback,
            )
            .expect_err("sync failure must leave fallback tombstone");
        assert!(err.to_string().contains("sync fail"), "err: {err}");
        assert!(
            !marker.exists(),
            "marker was unlinked before the failed sync"
        );
        assert_eq!(
            fs::read(&next).expect("fallback tombstone"),
            bytes,
            "fallback tombstone must hold complete marker bytes"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn ordinary_missing_marker_reconcile_does_not_touch_parent_dir() {
        let (dir, store) = temp_store("missing-marker-no-sync");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");

        let outcome = store
            .reconcile_cleanup_marker_with_sync(0, |_path| {
                panic!("ordinary missing-marker reconcile must not sync the directory");
            })
            .expect("missing marker reconcile");
        assert!(!outcome);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cleanup_marker_pre_sidecar_sync_failure_keeps_sidecars_and_marker() {
        let (dir, store) = temp_store("marker-pre-sidecar-sync-fail");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let marker_bytes = fs::read(&marker).expect("marker bytes");

        let calls = std::cell::Cell::new(0u32);
        let err = store
            .reconcile_cleanup_marker_with_sync(0, |_path| {
                let call = calls.get() + 1;
                calls.set(call);
                Err(io::Error::other("pre-sidecar sync failed"))
            })
            .expect_err("failed pre-sidecar sync must be reported");
        assert_eq!(calls.get(), 1, "only the pre-sidecar sync runs");
        assert!(
            err.to_string().contains("pre-sidecar sync failed"),
            "err: {err}"
        );
        assert!(
            store.has_cleanup_marker(0),
            "marker must stay when the publish sync fails"
        );
        assert_eq!(fs::read(&marker).expect("marker bytes"), marker_bytes);
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb",
            "sidecars must not be removed before the publish sync"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );

        // A later healthy reconciliation retires the marker and sidecars.
        assert!(store.reconcile_cleanup_marker_in_test(0).expect("retry"));
        assert!(!store.has_cleanup_marker(0));
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_reconciliation_ignores_symlink_and_non_regular_sidecars() {
        use std::os::unix::fs::symlink;

        let (dir, store) = temp_store("sidecar-non-regular");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");

        // Replace the thumbnail with a symlink whose target has the recorded
        // content, and the metadata with a directory.
        let victim = dir.join("victim");
        fs::write(&victim, b"legacy thumb").expect("victim");
        fs::remove_file(store.thumb_path(0)).expect("remove thumb");
        symlink(&victim, store.thumb_path(0)).expect("symlink thumb");
        fs::remove_file(store.meta_path(0)).expect("remove meta");
        fs::create_dir(store.meta_path(0)).expect("meta dir");

        assert!(
            !store.pending_cleanup_hides_thumb(0),
            "a symlink sidecar must not be followed or matched"
        );
        assert!(
            !store.pending_cleanup_hides_meta(0),
            "a directory sidecar must be treated as absent"
        );
        assert_eq!(store.read_meta(0).name, "Slot 0");

        assert!(store
            .reconcile_cleanup_marker_in_test(0)
            .expect("reconcile"));
        assert!(
            fs::symlink_metadata(store.thumb_path(0))
                .expect("thumb entry")
                .file_type()
                .is_symlink(),
            "unexpected symlink sidecar must be left untouched"
        );
        assert_eq!(fs::read(&victim).expect("victim"), b"legacy thumb");
        assert!(
            store.meta_path(0).is_dir(),
            "non-regular sidecar must be left untouched"
        );
        assert!(!store.has_cleanup_marker(0));

        let _ = fs::remove_file(store.thumb_path(0));
        let _ = fs::remove_dir(store.meta_path(0));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn public_reconcile_branches_on_directory_sync_support() {
        let (dir, store) = temp_store("reconcile-platform-split");
        fs::write(store.state_path(0), b"UNKOST25 published").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 published")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        let outcome = store
            .reconcile_cleanup_marker(0)
            .expect("public reconcile must not error");
        if directory_sync_supported() {
            assert!(outcome, "supported platforms must reconcile the marker");
            assert!(!marker.exists(), "supported platforms retire the marker");
            assert!(
                !store.thumb_path(0).exists() && !store.meta_path(0).exists(),
                "supported platforms remove the legacy sidecars"
            );
        } else {
            assert!(!outcome, "unsupported platforms defer published cleanup");
            assert!(marker.exists(), "published marker is retained");
            assert_eq!(
                fs::read(store.thumb_path(0)).expect("thumb"),
                b"legacy thumb",
                "legacy thumbnail retained for deferred cleanup"
            );
            assert_eq!(
                fs::read(store.meta_path(0)).expect("meta"),
                b"name=Legacy\n",
                "legacy metadata retained for deferred cleanup"
            );
            assert!(store.pending_cleanup_hides_thumb(0));
            assert!(store.pending_cleanup_hides_meta(0));
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unsupported_sync_discards_confirmed_prepublication_marker() {
        let (dir, store) = temp_store("reconcile-prepublication-unsupported");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let calls = std::cell::Cell::new(0u32);

        assert!(
            store
                .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                    0,
                    |_path| {
                        calls.set(calls.get() + 1);
                        Ok(())
                    },
                    open_regular_file,
                    cleanup_marker_ownership_verifiable(),
                    false,
                )
                .expect("pre-publication marker discard must not error"),
            "a confirmed pre-publication marker is discarded without dir sync"
        );
        assert_eq!(calls.get(), 0, "no directory sync is attempted");
        assert!(!marker.exists(), "only the marker entry is removed");
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST24 legacy",
            "legacy state must stay live"
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb",
            "legacy thumbnail must stay"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n",
            "legacy metadata must stay"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unsupported_sync_hides_legacy_sidecars_after_state_only_save() {
        let (dir, store) = temp_store("reconcile-state-only-unsupported");
        fs::write(store.state_path(0), b"UNKOST25 published v1").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 published v1")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        // A successor state-only save changes the fingerprint but keeps the
        // current-format magic. The retained marker must keep hiding the
        // unchanged recorded legacy sidecars.
        fs::write(store.state_path(0), b"UNKOST25 published v2").expect("successor state");
        assert!(store.cleanup_pending_for_live_state(0));
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));
        assert_eq!(store.read_meta(0).name, "Slot 0");
        let info = store.info(0);
        assert_eq!(info.name, "Slot 0");
        assert!(!info.has_thumb, "legacy thumbnail stays hidden");

        assert!(!store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                0,
                |_| Ok(()),
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                false,
            )
            .expect("unsupported cleanup must defer"));
        assert!(marker.exists(), "published marker must be retained");
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));

        // A successor-changed sidecar is shown even though the legacy one
        // stays hidden by its recorded fingerprint.
        fs::write(store.thumb_path(0), b"successor thumb").expect("successor thumb");
        assert!(!store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));
        assert!(store.info(0).has_thumb, "fresh thumbnail must be visible");
        assert_eq!(store.read_meta(0).name, "Slot 0");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unsupported_sync_shows_successor_identical_sidecars_and_hides_state_only_legacy() {
        let (dir, store) = temp_store("reconcile-successor-identical-unsupported");

        // Slot 0: a trusted deferred marker over legacy sidecars, then a
        // successor ordinary save writes sidecars with bytes identical to the
        // recorded legacy fingerprint. Publication time marks them newer than
        // the marker, so they must be shown.
        fs::write(store.state_path(0), b"UNKOST25 published v1").expect("state 0");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb 0");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta 0");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 published v1")
            .expect("marker 0");
        let marker0 = store.cleanup_marker_path(0);
        set_modified_before(&store.thumb_path(0), 120);
        set_modified_before(&store.meta_path(0), 120);
        set_modified_before(&marker0, 60);
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));

        assert!(!store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                0,
                |_| Ok(()),
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                false,
            )
            .expect("unsupported cleanup must defer"));
        assert!(marker0.exists(), "published marker must be retained");
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));

        // Ordinary save order on unsupported directory sync: state, then
        // thumbnail and metadata (written now, after the aged marker).
        fs::write(store.state_path(0), b"UNKOST25 published v2").expect("successor state 0");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("identical successor thumb 0");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("identical successor meta 0");
        assert!(
            !store.pending_cleanup_hides_thumb(0),
            "successor thumbnail with identical bytes must be visible"
        );
        assert!(
            !store.pending_cleanup_hides_meta(0),
            "successor metadata with identical bytes must be visible"
        );
        let info = store.info(0);
        assert!(info.has_thumb, "successor thumbnail must be shown");
        assert_eq!(store.read_meta(0).name, "Legacy name");

        // Slot 1: a state-only change that leaves the legacy sidecars in place
        // keeps them hidden by fingerprint plus pre-marker modification time.
        fs::write(store.state_path(1), b"UNKOST25 published v1").expect("state 1");
        fs::write(store.thumb_path(1), b"legacy thumb").expect("thumb 1");
        store
            .write_meta(
                1,
                &SlotMeta {
                    name: "Legacy name".into(),
                    frame: 44,
                    saved_unix: 123,
                },
            )
            .expect("meta 1");
        store
            .write_cleanup_marker(1, b"UNKOST25", b"UNKOST25 published v1")
            .expect("marker 1");
        let marker1 = store.cleanup_marker_path(1);
        set_modified_before(&store.thumb_path(1), 120);
        set_modified_before(&store.meta_path(1), 120);
        set_modified_before(&marker1, 60);
        fs::write(store.state_path(1), b"UNKOST25 published v2").expect("state-only successor 1");
        assert!(store.pending_cleanup_hides_thumb(1));
        assert!(store.pending_cleanup_hides_meta(1));
        assert!(!store.info(1).has_thumb);
        assert_eq!(store.read_meta(1).name, "Slot 1");

        // Tampering with the marker still makes it untrusted: it cannot hide
        // sidecars, is left in place, and reconciliation does not obey it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&marker1, fs::Permissions::from_mode(0o644))
                .expect("chmod marker 1");
            assert!(!store.has_cleanup_marker(1));
            assert!(!store.pending_cleanup_hides_thumb(1));
            assert!(!store.pending_cleanup_hides_meta(1));
            assert!(!store
                .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                    1,
                    |_| Ok(()),
                    open_regular_file,
                    cleanup_marker_ownership_verifiable(),
                    false,
                )
                .expect("untrusted marker over current state stays deferred"));
            assert!(marker1.exists(), "untrusted marker must be left in place");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn reconcile_without_dir_sync_discards_untrusted_prepublication_marker_over_legacy_state() {
        use std::cell::Cell;
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("reconcile-no-dir-sync-untrusted-legacy");
        fs::write(store.state_path(0), b"UNKOST24 legacy").expect("legacy state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        // Simulate a marker left by a predecessor account: the current user
        // does not have owner-only permissions on it, so it is untrusted.
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        assert!(!store.has_cleanup_marker(0));

        let calls = Cell::new(0u32);
        let outcome = store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                0,
                |_path| {
                    calls.set(calls.get() + 1);
                    Ok(())
                },
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                false,
            )
            .expect("untracked marker over legacy state must be recovered without sync");
        assert!(
            outcome,
            "pre-publication untrusted marker must be discarded"
        );
        assert_eq!(calls.get(), 0, "unsupported sync path must not sync");
        assert!(!marker.exists(), "only the stale marker must be removed");
        assert_eq!(
            fs::read(store.state_path(0)).expect("state"),
            b"UNKOST24 legacy"
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );
        assert!(!store.has_retirement_tombstone(0));

        // A current-format state keeps the untrusted marker in place.
        fs::write(store.state_path(1), b"UNKOST25 checkpoint").expect("current state");
        fs::write(store.thumb_path(1), b"legacy thumb").expect("thumb 1");
        store
            .write_cleanup_marker(1, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker 1");
        let marker1 = store.cleanup_marker_path(1);
        fs::set_permissions(&marker1, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        assert!(!store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                1,
                |_| Ok(()),
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                false,
            )
            .expect("untrusted marker over current state stays deferred"));
        assert!(marker1.exists(), "current-format state keeps the marker");
        assert_eq!(
            fs::read(store.thumb_path(1)).expect("thumb"),
            b"legacy thumb"
        );

        // An unreadable/truncated state header keeps the untrusted marker too.
        fs::write(store.state_path(2), b"UNK").expect("short state");
        fs::write(store.thumb_path(2), b"legacy thumb").expect("thumb 2");
        store
            .write_cleanup_marker(2, b"UNKOST25", b"UNK")
            .expect("marker 2");
        let marker2 = store.cleanup_marker_path(2);
        fs::set_permissions(&marker2, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        assert!(!store
            .reconcile_cleanup_marker_with_sync_and_open_and_ownership(
                2,
                |_| Ok(()),
                open_regular_file,
                cleanup_marker_ownership_verifiable(),
                false,
            )
            .expect("unreadable state keeps untrusted marker"));
        assert!(marker2.exists(), "unreadable state keeps the marker");
        assert_eq!(fs::read(store.state_path(2)).expect("state"), b"UNK");
        assert_eq!(
            fs::read(store.thumb_path(2)).expect("thumb"),
            b"legacy thumb"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn security_descriptor_layout_matches_windows_abi() {
        use std::mem::{align_of, offset_of, size_of};
        let pointer_size = size_of::<*mut std::ffi::c_void>();
        let pointer_align = align_of::<*mut std::ffi::c_void>();
        let header = 4usize;
        let owner_offset = header.next_multiple_of(pointer_align);
        let expected_size = owner_offset + 4 * pointer_size;
        assert_eq!(size_of::<SecurityDescriptor>(), expected_size);
        assert_eq!(
            offset_of!(SecurityDescriptor, owner),
            owner_offset,
            "Owner follows the 4-byte header and pointer padding"
        );
        assert_eq!(
            offset_of!(SecurityDescriptor, dacl),
            owner_offset + 3 * pointer_size,
            "Dacl is the fourth pointer field"
        );
        assert_eq!(
            align_of::<SecurityDescriptor>(),
            pointer_align,
            "descriptor must be pointer-aligned for the Win32 APIs"
        );
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(size_of::<SecurityDescriptor>(), 40);
            assert_eq!(offset_of!(SecurityDescriptor, dacl), 32);
        }
    }

    #[test]
    fn acl_policy_rejects_non_owner_write_aces_only() {
        const ALLOWED: u8 = 0;
        const DENIED: u8 = 1;
        assert!(
            !acl_ace_grants_untrusted_write(ALLOWED, 0x0002, true),
            "owner write ACE is trusted"
        );
        assert!(
            acl_ace_grants_untrusted_write(ALLOWED, 0x0002, false),
            "non-owner file write ACE breaks exclusive write"
        );
        assert!(
            acl_ace_grants_untrusted_write(ALLOWED, 0x4000_0000, false),
            "non-owner generic write ACE breaks exclusive write"
        );
        assert!(
            !acl_ace_grants_untrusted_write(ALLOWED, 0x0001, false),
            "non-owner read-only ACE is allowed"
        );
        assert!(
            !acl_ace_grants_untrusted_write(DENIED, u32::MAX, false),
            "deny ACE never grants write authority"
        );
        assert!(
            acl_ace_grants_untrusted_write(3, 0, false),
            "unknown ACE types are rejected conservatively"
        );
    }

    fn normalize_extended_str(path: &str) -> String {
        let wide: Vec<u16> = path.encode_utf16().collect();
        String::from_utf16(&normalize_windows_extended_wide(&wide)).expect("valid utf16")
    }

    #[test]
    fn extended_path_normalization_prefixes_only_absolute_windows_paths() {
        assert_eq!(
            normalize_extended_str(r"C:\save\slot.slot1.state.marker"),
            r"\\?\C:\save\slot.slot1.state.marker"
        );
        assert_eq!(normalize_extended_str("D:/a/b/c"), r"\\?\D:\a\b\c");
        assert_eq!(
            normalize_extended_str(r"\\server\share\dir\marker"),
            r"\\?\UNC\server\share\dir\marker"
        );
        assert_eq!(
            normalize_extended_str("//server/share/dir/marker"),
            r"\\?\UNC\server\share\dir\marker"
        );
        // Dot and dot-dot segments are resolved before prefixing.
        assert_eq!(
            normalize_extended_str(r"C:\saves\..\actual"),
            r"\\?\C:\actual"
        );
        assert_eq!(
            normalize_extended_str(r"C:\saves\.\nested\..\..\actual"),
            r"\\?\C:\actual"
        );
        assert_eq!(
            normalize_extended_str("C:/saves/../actual/"),
            r"\\?\C:\actual\"
        );
        assert_eq!(normalize_extended_str(r"C:\..\..\rooted"), r"\\?\C:\rooted");
        assert_eq!(
            normalize_extended_str(r"\\server\share\dir\..\marker"),
            r"\\?\UNC\server\share\marker"
        );
        assert_eq!(
            normalize_extended_str(r"\\server\share\..\..\..\marker"),
            r"\\?\UNC\server\share\marker"
        );
        // Already-prefixed paths keep their spelling, including dot segments.
        assert_eq!(
            normalize_extended_str(r"\\?\C:\saves\..\actual"),
            r"\\?\C:\saves\..\actual"
        );
        // Already prefixed paths are left untouched.
        assert_eq!(
            normalize_extended_str(r"\\?\C:\already\extended"),
            r"\\?\C:\already\extended"
        );
        assert_eq!(
            normalize_extended_str(r"\\?\UNC\server\share\marker"),
            r"\\?\UNC\server\share\marker"
        );
        assert_eq!(normalize_extended_str(r"\\.\pipe\unko"), r"\\.\pipe\unko");
        // Relative, drive-relative and single-rooted paths are not prefixed.
        for unchanged in [
            "",
            "relative\\marker",
            "C:relative\\marker",
            r"\rooted\marker",
            "/rooted/marker",
            "\\\\",
        ] {
            assert_eq!(normalize_extended_str(unchanged), unchanged);
        }
    }

    #[test]
    fn extended_path_normalization_preserves_nul_for_caller_check() {
        let wide: Vec<u16> = "C:\\bad\u{0}name".encode_utf16().collect();
        let normalized = normalize_windows_extended_wide(&wide);
        assert!(normalized.contains(&0));
        let prefix: Vec<u16> = "\\\\?\\C:\\".encode_utf16().collect();
        assert!(normalized.starts_with(&prefix));
    }

    #[cfg(windows)]
    #[test]
    fn windows_sidecar_policy_failure_marker_classifies_for_in_place_fallback() {
        let wrapped = wrap_windows_sidecar_policy_error(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "simulated owner/DACL restore denial",
        ));
        assert!(
            is_windows_sidecar_policy_failure(&wrapped),
            "wrapped owner/DACL restore failure must be classified as the policy marker"
        );
        assert_eq!(wrapped.kind(), io::ErrorKind::PermissionDenied);
        assert!(wrapped
            .to_string()
            .contains("simulated owner/DACL restore denial"));

        let unmarked = io::Error::new(io::ErrorKind::PermissionDenied, "plain denial");
        assert!(
            !is_windows_sidecar_policy_failure(&unmarked),
            "an unmarked permission error must not trigger the in-place fallback"
        );
        let other = wrap_windows_sidecar_policy_error(io::Error::new(
            io::ErrorKind::InvalidInput,
            "null DACL",
        ));
        assert!(is_windows_sidecar_policy_failure(&other));
        assert_eq!(other.kind(), io::ErrorKind::InvalidInput);
    }
}
