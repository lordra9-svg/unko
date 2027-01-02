//! One running console, owned by the frontend.

use std::fs;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use unko_core::{
    compose_anaglyph, AudioQuality, CoreError, InputState, LoadOptions, Region, StereoEye,
};
use unko_nes_api::{
    AudioFilterModel, AudioSource, Cheat, DebugSpace, NesButtons, NesCore, Palette, PortDevice,
    PpuResetBehavior, RamClear, VideoFilter,
};
use unko_snes_api::{
    MouseSensitivity as SnesMouseSensitivity, PortDevice as SnesPortDevice, SuperScopeInput,
};

use crate::audio::AudioOutput;
use crate::debugger::{Action, DebugView, Debugger};
use crate::game_props::{apply_mapper_override, GameProperties};
use crate::library::GameEntry;
use crate::recording::{RecordModes, Recorder};
use crate::settings::Settings;
use crate::slots::{
    create_restricted_dir, create_restricted_new, default_slot_name, now_unix, path_name_hash,
    read_regular_file, retarget_cleanup_marker_payload, sanitize_slot_name, write_slot_sidecar,
    SlotInfo, SlotMeta, SlotStore, SIDECAR_FINGERPRINT_MAX_BYTES, SLOT_COUNT,
};
#[cfg(target_os = "linux")]
use crate::slots::{
    read_linux_access_acl_fd, remove_linux_access_acl_fd, write_linux_access_acl_fd,
};
use unko_netplay::{
    DesyncInfo, DesyncMonitor, GgrsNetplay, HolePunchTransport, InputFrame, PredictionMode,
    RelayTransport, RollbackSession, SessionConfig, SessionStats, StateAck, StateChunk, StateHash,
    StateReassembler, StateSender, Transport,
};

/// Maximum frames emulated in one UI update. When the desktop stalls the
/// process, the pacer drops the excess backlog instead of fast-forwarding,
/// so the app returns to real time immediately.
const MAX_CATCH_UP: usize = 4;

fn unko_magic(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() >= 8 && &bytes[..6] == b"UNKOST" {
        Some(&bytes[..8])
    } else {
        None
    }
}

/// Whether writing `new_state` to `path` would displace a different Unko
/// state format. Reads only the existing 8-byte magic; unreadable existing
/// data is treated as a conflict so it is preserved.
fn slot_state_conflicts(path: &Path, new_state: &[u8]) -> bool {
    let Some(new_magic) = unko_magic(new_state) else {
        return false;
    };
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return false,
        Err(_) => return true,
    };
    let mut header = [0u8; 8];
    match file.read_exact(&mut header) {
        Ok(()) => {}
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::UnexpectedEof
            ) =>
        {
            return false;
        }
        Err(_) => return true,
    }
    let Some(old_magic) = unko_magic(&header) else {
        return false;
    };
    old_magic != new_magic
}

enum SlotWriteError {
    Conflict,
    Io(std::io::Error),
}

/// Outcome of saving a checkpoint into the first free slot.
///
/// Distinguishes "every slot is occupied" from "an empty slot existed but its
/// write failed" so exit recovery only attempts legacy active-slot takeover
/// when no empty slot was available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NewSlotOutcome {
    Saved(u8),
    NoEmptySlot,
    WriteFailed,
}

/// Writes a state without blindly replacing a concurrently created or legacy
/// slot. New files are created exclusively; existing files are validated and
/// rewritten through the same opened handle.
fn write_slot_state(path: &Path, state: &[u8]) -> Result<(), SlotWriteError> {
    write_slot_state_with_writer(path, state, |file, state| file.write_all(state))
}

fn write_slot_state_with_writer<W>(
    path: &Path,
    state: &[u8],
    mut writer: W,
) -> Result<(), SlotWriteError>
where
    W: FnMut(&mut fs::File, &[u8]) -> std::io::Result<()>,
{
    let Some(new_magic) = unko_magic(state) else {
        // Non-UNKOST formats (e.g. SNES states) keep merge-base write-only
        // behavior so targets writable but not readable still succeed.
        return fs::write(path, state).map_err(SlotWriteError::Io);
    };
    let mut file = match fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            if let Err(err) = writer(&mut file, state) {
                remove_created_file_if_same(&file, path);
                drop(file);
                return Err(SlotWriteError::Io(err));
            }
            return Ok(());
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            match fs::OpenOptions::new().read(true).write(true).open(path) {
                Ok(file) => file,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    return match fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .create_new(true)
                        .open(path)
                    {
                        Ok(mut file) => match writer(&mut file, state) {
                            Ok(()) => Ok(()),
                            Err(err) => {
                                remove_created_file_if_same(&file, path);
                                drop(file);
                                Err(SlotWriteError::Io(err))
                            }
                        },
                        Err(err) => Err(SlotWriteError::Io(err)),
                    };
                }
                Err(err) => return Err(SlotWriteError::Io(err)),
            }
        }
        Err(err) => return Err(SlotWriteError::Io(err)),
    };

    let mut header = [0u8; 8];
    match file.read_exact(&mut header) {
        Ok(()) => {
            if let Some(old) = unko_magic(&header) {
                if old != new_magic {
                    return Err(SlotWriteError::Conflict);
                }
            }
        }
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::UnexpectedEof
            ) => {}
        Err(_) => return Err(SlotWriteError::Conflict),
    }
    file.seek(std::io::SeekFrom::Start(0))
        .map_err(SlotWriteError::Io)?;
    file.set_len(0).map_err(SlotWriteError::Io)?;
    writer(&mut file, state).map_err(SlotWriteError::Io)
}

enum CreateSlotError {
    Taken,
    Io(std::io::Error),
}

/// Removes a half-written newly created file only if the path still names
/// the same file we opened; a successor at the path must be left alone.
fn remove_created_file_if_same(file: &fs::File, path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(opened) = file.metadata() else {
            return;
        };
        let Ok(current) = fs::symlink_metadata(path) else {
            return;
        };
        if opened.dev() == current.dev() && opened.ino() == current.ino() {
            let _ = fs::remove_file(path);
        }
    }
    #[cfg(windows)]
    {
        let Ok((opened, _)) = crate::slots::windows_file_info(file) else {
            return;
        };
        let Ok(current_file) = fs::File::open(path) else {
            return;
        };
        let Ok((current, _)) = crate::slots::windows_file_info(&current_file) else {
            return;
        };
        if opened == current {
            let _ = fs::remove_file(path);
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        // Without a stable file-identity check, remove the failed artifact on a
        // best-effort basis so a partial empty-slot write is not mistaken for
        // an occupied slot later.
        let _ = (file, path);
        let _ = fs::remove_file(path);
    }
}

/// Appends a dotted suffix group: `.<tag>`, then `.<tag>.1`, and so on.
///
/// When the resulting basename would exceed the 255-byte component limit, the
/// basename is replaced with a bounded FNV-1a hash of the full candidate name
/// (including the suffix group) in the same directory, keeping the suffix
/// markers visible and distinct per source, tag and index.
fn suffixed_path(path: &Path, tag: &str, index: usize) -> PathBuf {
    let suffix = if index == 0 {
        format!(".{tag}")
    } else {
        format!(".{tag}.{index}")
    };
    let mut name = path.as_os_str().to_os_string();
    name.push(&suffix);
    let candidate = PathBuf::from(name);
    let candidate_name = candidate
        .file_name()
        .unwrap_or_else(|| candidate.as_os_str());
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        candidate_name.as_bytes()
    };
    #[cfg(not(unix))]
    let lossy = candidate_name.to_string_lossy();
    #[cfg(not(unix))]
    let bytes = lossy.as_bytes();
    if bytes.len() <= 255 {
        return candidate;
    }
    let hash = rom_fingerprint(bytes);
    let parent = candidate.parent().unwrap_or_else(|| Path::new(""));
    parent.join(format!(".unko-{hash:016x}{suffix}"))
}

/// Backup path for a legacy active-slot file under suffix attempt `index`.
fn legacy_backup_path(path: &Path, index: usize) -> PathBuf {
    suffixed_path(path, "legacy", index)
}

/// Maximum number of staging-directory attempts for a replacement exit
/// checkpoint, matching the bounded sidecar staging attempts.
const EXIT_TEMP_STAGE_ATTEMPTS: usize = 128;

/// Owner-only staging directory path for a replacement exit checkpoint under
/// suffix attempt `index`.
fn exit_temp_stage_path(path: &Path, index: usize) -> PathBuf {
    suffixed_path(path, "tmpdir", index)
}

/// Temp path for a replacement exit checkpoint under suffix attempt `index`.
///
/// The checkpoint is written inside the owner-only staging directory named by
/// [`exit_temp_stage_path`] so the populated temp never appears directly in
/// the slot directory before publication.
fn exit_temp_path(path: &Path, index: usize) -> PathBuf {
    exit_temp_stage_path(path, index).join("tmp")
}

/// Whether `name` is one of the bounded staging directory names produced by
/// [`exit_temp_stage_path`].
fn is_exit_temp_stage_dir_name(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    if let Some(prefix) = name.strip_suffix(".tmpdir") {
        return !prefix.is_empty();
    }
    match name.rsplit_once(".tmpdir.") {
        Some((prefix, index)) => {
            !prefix.is_empty() && !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit())
        }
        None => false,
    }
}

/// Removes the staging directory that holds `temp` when `temp` has the
/// expected sibling staging-directory layout.
///
/// Best-effort: the path entry is removed without following a final symlink
/// (directories only when empty, other entries unlinked), so a removal
/// failure leaves an empty owner-only directory that is harmless.
fn remove_exit_temp_stage_dir(temp: &Path) {
    let Some(stage_dir) = temp.parent() else {
        return;
    };
    let expected_temp_name = temp
        .file_name()
        .is_some_and(|name| name == std::ffi::OsStr::new("tmp"));
    let expected_stage_name = stage_dir
        .file_name()
        .is_some_and(is_exit_temp_stage_dir_name);
    if expected_temp_name && expected_stage_name {
        crate::slots::remove_stage_entry(stage_dir);
    }
}

/// Anchored private staging-directory helpers for exit-checkpoint temps on
/// Linux/Android and Apple targets.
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
mod anchored_exit_stage {
    use std::fs;
    use std::io;
    use std::path::Path;

    pub(super) fn open_temp(stage_dir: &Path, temp: &Path) -> io::Result<(fs::File, fs::File)> {
        let dir = crate::slots::anchored_stage::open_verified_stage_dir(stage_dir)?;
        let file = crate::slots::anchored_stage::create_temp_in_dir(&dir, temp)?;
        Ok((dir, file))
    }

    pub(super) fn file_identity(file: &fs::File) -> io::Result<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        Ok((metadata.dev(), metadata.ino()))
    }

    pub(super) fn publish(
        stage_dir: &fs::File,
        temp: &Path,
        dest: &Path,
        staged_identity: (u64, u64),
    ) -> io::Result<()> {
        if !crate::slots::anchored_stage::entry_matches_identity(stage_dir, temp, staged_identity)?
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "staged exit checkpoint was replaced before publication",
            ));
        }
        crate::slots::anchored_stage::rename_temp_in_dir(stage_dir, temp, dest)
    }

    pub(super) fn unlink_temp(stage_dir: &fs::File, temp: &Path) {
        crate::slots::anchored_stage::unlink_temp_in_dir(stage_dir, temp);
    }
}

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
fn open_exit_temp(stage_dir: &Path, temp: &Path) -> std::io::Result<(fs::File, fs::File)> {
    anchored_exit_stage::open_temp(stage_dir, temp)
}

#[cfg(not(all(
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
)))]
fn open_exit_temp(_stage_dir: &Path, temp: &Path) -> std::io::Result<((), fs::File)> {
    create_restricted_new(temp).map(|file| ((), file))
}

/// A staged replacement exit checkpoint temp and, on anchored Unix targets,
/// the verified private staging-directory descriptor it was created in and
/// the staged file identity used to confirm the published entry.
///
/// On Linux/Android and Apple targets the stage-directory descriptor stays
/// pinned from temp creation through policy application, sync, all checks and
/// publication, which renames relative to it; replacing the staging directory
/// path cannot redirect the published source. Other platforms carry only the
/// path and keep the path-based behavior.
#[derive(Debug)]
struct StagedExitTemp {
    path: PathBuf,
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
    stage_dir: fs::File,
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
    staged_identity: (u64, u64),
}

impl StagedExitTemp {
    fn path(&self) -> &Path {
        &self.path
    }
}

impl std::ops::Deref for StagedExitTemp {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for StagedExitTemp {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

/// Removes a staged exit checkpoint temp and its owner-only staging directory.
fn remove_exit_temp(temp: &StagedExitTemp) {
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
    anchored_exit_stage::unlink_temp(&temp.stage_dir, temp.path());
    #[cfg(not(all(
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
    )))]
    let _ = fs::remove_file(temp.path());
    remove_exit_temp_stage_dir(temp.path());
}

/// Per-slot lock path for legacy exit-recovery work.
///
/// Uses a lock-only identity independent of whether the state file exists:
/// the ASCII-case-folded raw state basename always. A mixed-case slot
/// therefore keeps the same lock path before and after its state is created
/// or deleted, so another process cannot derive a different lock for the same
/// slot. Case-distinct slots on a case-sensitive filesystem share a lock
/// (over-serialising them, which is safe), and case aliases on a
/// case-insensitive filesystem share the lock too. Long ROM stems stay under
/// the filesystem component limit.
fn legacy_lock_path(state_path: &Path) -> PathBuf {
    let hash = path_name_hash(state_path);
    let parent = state_path.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!(".unko-slot-{hash:016x}.legacy.lock"))
}

/// Reconciles pending legacy-sidecar cleanup markers under each slot's writer
/// lock, so a takeover interrupted after publish cannot leave legacy sidecars
/// presented as metadata for the replacement checkpoint.
fn reconcile_pending_slot_cleanups(store: &SlotStore) {
    let pending = store.pending_cleanup_work_flags();
    for slot in 0..SLOT_COUNT {
        if !pending[usize::from(slot)] {
            continue;
        }
        let _lock = match RecoveryLock::acquire_writer(&store.state_path(slot)) {
            Ok(lock) => lock,
            Err(_) => continue,
        };
        let _ = store.reconcile_cleanup_marker(slot);
    }
}

/// Retires a pending cleanup marker through the durable tombstone protocol
/// after a failed publish, returning a diagnostic suffix on failure.
fn remove_cleanup_marker_best_effort(store: &SlotStore, slot: u8, marker_path: &Path) -> String {
    match store.retire_cleanup_marker_durable(slot, marker_path) {
        Ok(()) => String::new(),
        Err(err) => format!("; cleanup marker removal: {err}"),
    }
}

/// Captured identity of a readable regular file used to detect replacement,
/// plus the permissions intended for the replacement checkpoint.
#[derive(Clone)]
#[cfg(unix)]
struct EntryIdentity {
    dev: u64,
    ino: u64,
    len: u64,
    modified: Option<std::time::SystemTime>,
    uid: u32,
    gid: u32,
    mode: u32,
    ctime: i64,
    ctime_nsec: i64,
    permissions: fs::Permissions,
    /// Captured access ACL from the opened legacy-state source handle: Linux
    /// POSIX access ACL bytes or macOS extended ACL text bytes, or `None` when
    /// the source has no access ACL or the identity was captured without ACL
    /// capture.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    access_acl: Option<Vec<u8>>,
    /// Whether the source ACL was captured from the opened legacy-state
    /// handle. Sidecar identities captured by `capture_entry` do not capture
    /// an ACL and skip ACL revalidation during the post-backup refresh.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    acl_captured: bool,
}

#[derive(Clone)]
#[cfg(not(unix))]
struct EntryIdentity {
    bytes: Vec<u8>,
    len: u64,
    modified: Option<std::time::SystemTime>,
    permissions: fs::Permissions,
    /// Captured Windows owner SID and DACL snapshot, or `None` for identities
    /// captured without DACL capture (sidecars).
    #[cfg(windows)]
    dacl: Option<WindowsDaclSnapshot>,
}

#[cfg(unix)]
impl EntryIdentity {
    fn from_metadata(metadata: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            dev: metadata.dev(),
            ino: metadata.ino(),
            len: metadata.len(),
            modified: metadata.modified().ok(),
            uid: metadata.uid(),
            gid: metadata.gid(),
            mode: metadata.mode(),
            ctime: metadata.ctime(),
            ctime_nsec: metadata.ctime_nsec(),
            permissions: metadata.permissions(),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            access_acl: None,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            acl_captured: false,
        }
    }

    fn matches_path(&self, path: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let Ok(metadata) = fs::metadata(path) else {
            return false;
        };
        metadata.is_file()
            && self.dev == metadata.dev()
            && self.ino == metadata.ino()
            && self.len == metadata.len()
            && self.modified == metadata.modified().ok()
            && self.uid == metadata.uid()
            && self.gid == metadata.gid()
            && self.mode == metadata.mode()
            && self.ctime == metadata.ctime()
            && self.ctime_nsec == metadata.ctime_nsec()
    }

    /// Re-reads the live path's metadata after the backup hard links bumped
    /// the source inode's link count, and therefore its ctime. The new ctime
    /// is adopted only when every other captured field still matches, so a
    /// concurrent permission, ACL, ownership or content change is still
    /// detected before publication.
    fn refresh_ctime_after_backup(&mut self, path: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let Ok(file) = fs::File::open(path) else {
            return false;
        };
        let Ok(metadata) = file.metadata() else {
            return false;
        };
        if !metadata.is_file()
            || self.dev != metadata.dev()
            || self.ino != metadata.ino()
            || self.len != metadata.len()
            || self.modified != metadata.modified().ok()
            || self.uid != metadata.uid()
            || self.gid != metadata.gid()
            || self.mode != metadata.mode()
        {
            return false;
        }
        #[cfg(target_os = "linux")]
        if self.acl_captured {
            // A setfacl changes ctime without changing mode or mtime; re-check
            // the live access ACL on the same opened inode so the own hard-link
            // ctime bump cannot mask an external ACL change.
            match read_linux_access_acl_fd(&file) {
                Ok(current) if current == self.access_acl => {}
                _ => return false,
            }
        }
        #[cfg(target_os = "macos")]
        if self.acl_captured {
            // Compare the live extended ACL with the bytes captured from the
            // opened legacy-state handle. The opened source handle points at
            // the same inode as this freshly opened file, so comparing it to
            // itself would always match; the captured bytes detect an ACL
            // change that only bumped ctime.
            match crate::slots::macos_acl::extended_acl_bytes_fd(&file) {
                Ok(current) if current == self.access_acl => {}
                _ => return false,
            }
        }
        self.ctime = metadata.ctime();
        self.ctime_nsec = metadata.ctime_nsec();
        true
    }
}

/// Upper bound for non-Unix identity snapshots, matching the 64 MiB save-state
/// size limit enforced by the cores.
#[cfg(not(unix))]
const MAX_ENTRY_IDENTITY_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(not(unix))]
impl EntryIdentity {
    fn refresh_ctime_after_backup(&mut self, _path: &Path) -> bool {
        true
    }

    fn matches_path(&self, path: &Path) -> bool {
        let Ok(metadata) = fs::metadata(path) else {
            return false;
        };
        if !metadata.is_file() {
            return false;
        }
        if metadata.len() > MAX_ENTRY_IDENTITY_BYTES
            || metadata.len() != self.len
            || metadata.modified().ok() != self.modified
        {
            return false;
        }
        let Ok(file) = fs::File::open(path) else {
            return false;
        };
        #[cfg(windows)]
        if let Some(captured_dacl) = self.dacl.as_ref() {
            match capture_windows_dacl_handle(&file) {
                Ok(current) if &current == captured_dacl => {}
                _ => return false,
            }
        }
        let mut bytes = Vec::new();
        if file
            .take(MAX_ENTRY_IDENTITY_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return false;
        }
        bytes.len() as u64 <= MAX_ENTRY_IDENTITY_BYTES && bytes == self.bytes
    }
}

fn capture_entry(path: &Path) -> std::io::Result<EntryIdentity> {
    #[cfg(unix)]
    {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        Ok(EntryIdentity::from_metadata(&metadata))
    }
    #[cfg(not(unix))]
    {
        // Check the path entry without following symlinks before opening it
        // or reading its bytes: a symlink sidecar must never be captured
        // through its target.
        let link_metadata = fs::symlink_metadata(path)?;
        if !link_metadata.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        if link_metadata.len() > MAX_ENTRY_IDENTITY_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "state file exceeds the 64 MiB identity limit",
            ));
        }
        let file = fs::File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        if metadata.len() > MAX_ENTRY_IDENTITY_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "state file exceeds the 64 MiB identity limit",
            ));
        }
        let mut bytes = Vec::new();
        file.take(MAX_ENTRY_IDENTITY_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_ENTRY_IDENTITY_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "state file exceeds the 64 MiB identity limit",
            ));
        }
        Ok(EntryIdentity {
            bytes,
            len: metadata.len(),
            modified: metadata.modified().ok(),
            permissions: metadata.permissions(),
            #[cfg(windows)]
            dacl: None,
        })
    }
}

#[derive(Debug)]
enum LegacyStateReadError {
    NotWritable,
    Unreadable,
    /// The file starts with a Unko magic but is shorter than the 16-byte
    /// magic plus cartridge fingerprint header.
    Incomplete,
    /// The Linux access ACL or macOS extended ACL of the legacy state could
    /// not be read from the opened source handle; recovery refuses rather than
    /// widen access.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    AccessAclUnreadable,
    /// The Windows owner SID or DACL of the legacy state could not be read
    /// from the opened source handle; recovery refuses rather than skip
    /// checking the DACL or owner.
    #[cfg(windows)]
    DaclUnreadable,
}

/// Reads the 16-byte magic and cartridge fingerprint header and captured
/// identity of a legacy Unko state file with both read and write access
/// (replacing an existing NES state requires opening it read+write, matching
/// the slot writer).
fn read_unko_state(path: &Path) -> Result<([u8; 16], EntryIdentity), LegacyStateReadError> {
    let mut file = match fs::OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(_) => {
            if fs::File::open(path).is_ok() {
                return Err(LegacyStateReadError::NotWritable);
            }
            return Err(LegacyStateReadError::Unreadable);
        }
    };
    let metadata = file
        .metadata()
        .map_err(|_| LegacyStateReadError::Unreadable)?;
    if !metadata.is_file() {
        return Err(LegacyStateReadError::Unreadable);
    }
    let mut header = [0u8; 16];
    file.read_exact(&mut header[..8])
        .map_err(|_| LegacyStateReadError::Unreadable)?;
    if unko_magic(&header[..8]).is_none() {
        return Err(LegacyStateReadError::Unreadable);
    }
    match file.read_exact(&mut header[8..]) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(LegacyStateReadError::Incomplete);
        }
        Err(_) => return Err(LegacyStateReadError::Unreadable),
    }
    #[cfg(target_os = "linux")]
    let access_acl =
        read_linux_access_acl_fd(&file).map_err(|_| LegacyStateReadError::AccessAclUnreadable)?;
    #[cfg(target_os = "macos")]
    let access_acl = crate::slots::macos_acl::extended_acl_bytes_fd(&file)
        .map_err(|_| LegacyStateReadError::AccessAclUnreadable)?;
    #[cfg(windows)]
    let dacl =
        capture_windows_dacl_handle(&file).map_err(|_| LegacyStateReadError::DaclUnreadable)?;
    #[cfg(unix)]
    {
        let identity = EntryIdentity::from_metadata(&metadata);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let identity = {
            let mut identity = identity;
            identity.access_acl = access_acl;
            identity.acl_captured = true;
            identity
        };
        Ok((header, identity))
    }
    #[cfg(not(unix))]
    {
        if metadata.len() > MAX_ENTRY_IDENTITY_BYTES {
            return Err(LegacyStateReadError::Unreadable);
        }
        let mut bytes = header.to_vec();
        let remaining = MAX_ENTRY_IDENTITY_BYTES - header.len() as u64 + 1;
        file.take(remaining)
            .read_to_end(&mut bytes)
            .map_err(|_| LegacyStateReadError::Unreadable)?;
        if bytes.len() as u64 > MAX_ENTRY_IDENTITY_BYTES {
            return Err(LegacyStateReadError::Unreadable);
        }
        Ok((
            header,
            EntryIdentity {
                bytes,
                len: metadata.len(),
                modified: metadata.modified().ok(),
                permissions: metadata.permissions(),
                #[cfg(windows)]
                dacl: Some(dacl),
            },
        ))
    }
}

/// Syncs the slot directory entry after a state file write.
///
/// Callers sync the file contents on every platform. Directory fsync is only
/// available on Unix in std; Windows has no portable Rust directory fsync, so
/// directory-entry durability after power loss cannot be confirmed there and
/// this is a no-op.
fn sync_parent_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let dir = fs::File::open(parent)?;
        dir.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Whether this platform can sync a directory entry after a rename.
fn sync_parent_dir_supported() -> bool {
    cfg!(unix)
}

/// Per-slot advisory lock held for legacy exit recovery and slot mutations.
#[derive(Debug)]
struct RecoveryLock {
    _file: fs::File,
}

/// Why a writer-lock acquisition failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriterLockFailure {
    /// Another owner holds the lock; retryable until the timeout.
    Contention,
    /// An existing regular lock file could not be opened or locked.
    InaccessibleExistingFile,
    /// The lock path is absent and could not be created.
    Unavailable,
    /// The lock path exists but is not a regular file.
    NonRegularPath,
    /// Any other filesystem or metadata error.
    Other,
}

/// A writer-lock acquisition failure with its classification and message.
struct WriterLockError {
    kind: WriterLockFailure,
    message: String,
}

impl WriterLockError {
    fn new(kind: WriterLockFailure, message: String) -> Self {
        Self { kind, message }
    }

    fn contention(message: String) -> Self {
        Self::new(WriterLockFailure::Contention, message)
    }

    fn inaccessible(message: String) -> Self {
        Self::new(WriterLockFailure::InaccessibleExistingFile, message)
    }

    fn unavailable(message: String) -> Self {
        Self::new(WriterLockFailure::Unavailable, message)
    }

    fn non_regular(message: String) -> Self {
        Self::new(WriterLockFailure::NonRegularPath, message)
    }

    fn other(message: String) -> Self {
        Self::new(WriterLockFailure::Other, message)
    }

    fn retryable(&self) -> bool {
        self.kind == WriterLockFailure::Contention
    }
}

/// How long shutdown waits for a short metadata-only slot rename to release
/// the writer lock before reporting contention.
const SHUTDOWN_WRITER_LOCK_TIMEOUT: Duration = Duration::from_secs(3);

/// Bounded wait for an empty-slot candidate's writer lock to be released by a
/// short metadata-only operation (for example prune) before failing the slot.
const NEW_SLOT_WRITER_LOCK_TIMEOUT: Duration = Duration::from_millis(500);

/// Message wording for an advisory recovery lock file.
#[derive(Clone, Copy)]
struct LockNaming {
    /// Start of the contention message, finished with ` (lock <path>)`.
    contention: &'static str,
    /// Prefix for other lock errors.
    prefix: &'static str,
}

const SLOT_LOCK_NAMING: LockNaming = LockNaming {
    contention: "slot legacy recovery already in progress",
    prefix: "legacy recovery lock",
};

impl RecoveryLock {
    /// Acquires the per-slot writer lock for routine slot mutations.
    ///
    /// Returns `Ok(Some(lock))` when the lock was acquired and `Ok(None)` only
    /// when the lock path does not exist and cannot be created because the
    /// directory or filesystem restricts it, so routine saves still work in
    /// such directories. A lock held by another owner, or a lock path that
    /// exists but cannot be opened or acquired, is an error.
    fn acquire_writer(state_path: &Path) -> Result<Option<Self>, String> {
        Self::acquire_writer_once_at(&legacy_lock_path(state_path), SLOT_LOCK_NAMING)
            .map_err(|err| err.message)
    }

    /// Like `acquire_writer`, but retries contention for up to `timeout`.
    ///
    /// Only shutdown uses this so a short metadata-only rename from another
    /// instance can release the lock; exclusion is not weakened.
    fn acquire_writer_wait(state_path: &Path, timeout: Duration) -> Result<Option<Self>, String> {
        Self::acquire_writer_wait_at(&legacy_lock_path(state_path), SLOT_LOCK_NAMING, timeout)
    }

    fn acquire_writer_wait_at(
        lock_path: &Path,
        naming: LockNaming,
        timeout: Duration,
    ) -> Result<Option<Self>, String> {
        let deadline = Instant::now() + timeout;
        loop {
            match Self::acquire_writer_once_at(lock_path, naming) {
                Ok(lock) => return Ok(lock),
                Err(err) if err.retryable() && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(err) => return Err(err.message),
            }
        }
    }

    fn acquire(state_path: &Path) -> Result<Self, String> {
        Self::acquire_at(&legacy_lock_path(state_path), SLOT_LOCK_NAMING)
    }

    fn acquire_at(lock_path: &Path, naming: LockNaming) -> Result<Self, String> {
        Self::strict_lock_at(lock_path, naming).map_err(|err| err.message)
    }

    fn contention_error(path: &Path, naming: LockNaming) -> WriterLockError {
        WriterLockError::contention(format!("{} (lock {})", naming.contention, path.display()))
    }

    fn inaccessible_lock_error(
        path: &Path,
        err: &std::io::Error,
        naming: LockNaming,
    ) -> WriterLockError {
        WriterLockError::inaccessible(format!(
            "{} exists but is inaccessible (lock {}): {err}",
            naming.prefix,
            path.display()
        ))
    }

    #[cfg(not(unix))]
    fn lock_path_exists(path: &Path, naming: LockNaming) -> Result<bool, WriterLockError> {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(WriterLockError::other(format!(
                "{} check (lock {}): {err}",
                naming.prefix,
                path.display()
            ))),
        }
    }

    /// Checks whether the lock path exists as a regular file without opening
    /// it. Returns `Ok(true)` for an existing regular file, `Ok(false)` when
    /// the path is absent, and an error for any other entry type (FIFO,
    /// directory, symlink, socket, device) or metadata failure.
    #[cfg(unix)]
    fn lock_path_existing_regular(
        path: &Path,
        naming: LockNaming,
    ) -> Result<bool, WriterLockError> {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => Ok(true),
            Ok(_) => Err(Self::non_regular_lock_error(path, naming)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(WriterLockError::other(format!(
                "{} check (lock {}): {err}",
                naming.prefix,
                path.display()
            ))),
        }
    }

    #[cfg(unix)]
    fn non_regular_lock_error(path: &Path, naming: LockNaming) -> WriterLockError {
        WriterLockError::non_regular(format!(
            "{} exists but is inaccessible (lock {}): not a regular file",
            naming.prefix,
            path.display()
        ))
    }

    fn lock_creation_persistently_restricted(err: &std::io::Error) -> bool {
        let kind_restricted = matches!(
            err.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
        );
        #[cfg(windows)]
        {
            kind_restricted || matches!(err.raw_os_error(), Some(5) | Some(19))
        }
        #[cfg(not(windows))]
        {
            kind_restricted
        }
    }

    fn acquire_writer_once_at(
        path: &Path,
        naming: LockNaming,
    ) -> Result<Option<Self>, WriterLockError> {
        #[cfg(unix)]
        {
            // Refuse an existing non-regular lock path (FIFO, directory,
            // symlink, socket, device) before opening it: opening a FIFO
            // read-write succeeds without blocking and would be accepted as a
            // lock, and the read-only fallback would block in the kernel on a
            // FIFO before any metadata check.
            Self::lock_path_existing_regular(path, naming)?;
            let file = match fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
            {
                Ok(file) => {
                    if !file.metadata().map(|meta| meta.is_file()).unwrap_or(false) {
                        return Err(Self::non_regular_lock_error(path, naming));
                    }
                    file
                }
                Err(err) => {
                    if !Self::lock_path_existing_regular(path, naming)? {
                        if Self::lock_creation_persistently_restricted(&err) {
                            return Ok(None);
                        }
                        return Err(WriterLockError::unavailable(format!(
                            "{} create (lock {}): {err}",
                            naming.prefix,
                            path.display()
                        )));
                    }
                    // An existing regular lock file that cannot be opened
                    // read-write may still be lockable read-only (flock works
                    // on a read-only descriptor). Refuse when the read-only
                    // open/lock fails other than contention, since exclusion
                    // cannot be proven then.
                    let file = match fs::OpenOptions::new().read(true).open(path) {
                        Ok(file) => file,
                        Err(ro_err) => {
                            return Err(Self::inaccessible_lock_error(path, &ro_err, naming))
                        }
                    };
                    if !file.metadata().map(|meta| meta.is_file()).unwrap_or(false) {
                        return Err(Self::non_regular_lock_error(path, naming));
                    }
                    return match flock_exclusive_nb(&file) {
                        Ok(()) => Ok(Some(Self { _file: file })),
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            Err(Self::contention_error(path, naming))
                        }
                        Err(err) => Err(Self::inaccessible_lock_error(path, &err, naming)),
                    };
                }
            };
            match flock_exclusive_nb(&file) {
                Ok(()) => Ok(Some(Self { _file: file })),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    Err(Self::contention_error(path, naming))
                }
                Err(err) => Err(WriterLockError::other(format!("{}: {err}", naming.prefix))),
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // share_mode(0) denies all sharing, giving an exclusive OS lock.
            let file = match fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .share_mode(0)
                .open(path)
            {
                Ok(file) => file,
                Err(err) if matches!(err.raw_os_error(), Some(32) | Some(33)) => {
                    return Err(Self::contention_error(path, naming));
                }
                Err(err) => {
                    if !Self::lock_path_exists(path, naming)? {
                        if Self::lock_creation_persistently_restricted(&err) {
                            return Ok(None);
                        }
                        return Err(WriterLockError::unavailable(format!(
                            "{} create (lock {}): {err}",
                            naming.prefix,
                            path.display()
                        )));
                    }
                    // Existing lock file that cannot be opened read-write:
                    // open it read-only without create/write and hold an
                    // exclusive share-mode handle. An active owner denies
                    // sharing and surfaces as a contention error.
                    let file = match fs::OpenOptions::new().read(true).share_mode(0).open(path) {
                        Ok(file) => file,
                        Err(err) if matches!(err.raw_os_error(), Some(32) | Some(33)) => {
                            return Err(Self::contention_error(path, naming));
                        }
                        Err(ro_err) => {
                            return Err(Self::inaccessible_lock_error(path, &ro_err, naming))
                        }
                    };
                    return Ok(Some(Self { _file: file }));
                }
            };
            Ok(Some(Self { _file: file }))
        }
        #[cfg(not(any(unix, windows)))]
        {
            let file = match fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
            {
                Ok(file) => file,
                Err(err) => {
                    if Self::lock_path_exists(path, naming)? {
                        return Err(Self::inaccessible_lock_error(path, &err, naming));
                    }
                    if Self::lock_creation_persistently_restricted(&err) {
                        return Ok(None);
                    }
                    return Err(WriterLockError::unavailable(format!(
                        "{} create (lock {}): {err}",
                        naming.prefix,
                        path.display()
                    )));
                }
            };
            Ok(Some(Self { _file: file }))
        }
    }

    fn strict_lock_at(path: &Path, naming: LockNaming) -> Result<Self, WriterLockError> {
        #[cfg(unix)]
        {
            // Refuse an existing non-regular lock path before opening it, for
            // the same reason as acquire_writer_once_at: opening a FIFO
            // read-write succeeds without blocking and the read-only fallback
            // would block in the kernel before any metadata check.
            Self::lock_path_existing_regular(path, naming)?;
            let file = match fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
            {
                Ok(file) => {
                    if !file.metadata().map(|meta| meta.is_file()).unwrap_or(false) {
                        return Err(Self::non_regular_lock_error(path, naming));
                    }
                    file
                }
                Err(rw_err) => {
                    if !Self::lock_path_existing_regular(path, naming)? {
                        return Err(WriterLockError::unavailable(format!(
                            "{}: {rw_err}",
                            naming.prefix
                        )));
                    }
                    let file = match fs::OpenOptions::new().read(true).open(path) {
                        Ok(file) => file,
                        Err(err) => {
                            Self::lock_path_existing_regular(path, naming)?;
                            return Err(Self::inaccessible_lock_error(path, &err, naming));
                        }
                    };
                    if !file.metadata().map(|meta| meta.is_file()).unwrap_or(false) {
                        return Err(Self::non_regular_lock_error(path, naming));
                    }
                    file
                }
            };
            if let Err(err) = flock_exclusive_nb(&file) {
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    return Err(Self::contention_error(path, naming));
                }
                return Err(WriterLockError::inaccessible(format!(
                    "{}: {err}",
                    naming.prefix
                )));
            }
            Ok(Self { _file: file })
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // share_mode(0) denies all sharing, giving an exclusive OS lock.
            let file = match fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .share_mode(0)
                .open(path)
            {
                Ok(file) => file,
                Err(err) => {
                    if matches!(err.raw_os_error(), Some(32) | Some(33)) {
                        return Err(Self::contention_error(path, naming));
                    }
                    let exists = match fs::symlink_metadata(path) {
                        Ok(_) => true,
                        Err(meta_err) if meta_err.kind() == std::io::ErrorKind::NotFound => false,
                        Err(meta_err) => {
                            return Err(WriterLockError::other(format!(
                                "{} check (lock {}): {meta_err}",
                                naming.prefix,
                                path.display()
                            )))
                        }
                    };
                    if !exists {
                        return Err(WriterLockError::unavailable(format!(
                            "{}: {err}",
                            naming.prefix
                        )));
                    }
                    match fs::OpenOptions::new().read(true).share_mode(0).open(path) {
                        Ok(file) => file,
                        Err(ro_err) if matches!(ro_err.raw_os_error(), Some(32) | Some(33)) => {
                            return Err(Self::contention_error(path, naming));
                        }
                        Err(ro_err) => {
                            let non_regular =
                                matches!(fs::metadata(path), Ok(meta) if !meta.is_file());
                            let message = format!(
                                "{} exists but is inaccessible (lock {}): {ro_err}",
                                naming.prefix,
                                path.display()
                            );
                            return Err(if non_regular {
                                WriterLockError::non_regular(message)
                            } else {
                                WriterLockError::inaccessible(message)
                            });
                        }
                    }
                }
            };
            Ok(Self { _file: file })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let file = match fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
            {
                Ok(file) => file,
                Err(err) => {
                    let exists = match fs::symlink_metadata(path) {
                        Ok(_) => true,
                        Err(meta_err) if meta_err.kind() == std::io::ErrorKind::NotFound => false,
                        Err(meta_err) => {
                            return Err(WriterLockError::other(format!(
                                "{} check (lock {}): {meta_err}",
                                naming.prefix,
                                path.display()
                            )))
                        }
                    };
                    if !exists {
                        return Err(WriterLockError::unavailable(format!(
                            "{}: {err}",
                            naming.prefix
                        )));
                    }
                    let non_regular = matches!(fs::metadata(path), Ok(meta) if !meta.is_file());
                    let message = format!(
                        "{} exists but is inaccessible (lock {}): {err}",
                        naming.prefix,
                        path.display()
                    );
                    return Err(if non_regular {
                        WriterLockError::non_regular(message)
                    } else {
                        WriterLockError::inaccessible(message)
                    });
                }
            };
            Ok(Self { _file: file })
        }
    }
}

// No Drop cleanup: the lock file may persist, but the OS-owned advisory lock
// is released when the held File is closed (process exit also releases it).

#[cfg(unix)]
fn flock_exclusive_nb(file: &fs::File) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    // SAFETY: fd is a live file descriptor owned by the caller for the
    // duration of this call; flock is a process-wide advisory lock syscall.
    #[allow(unsafe_code)]
    let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
    if rc == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn fchown_group(file: &fs::File, gid: u32) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    extern "C" {
        fn fchown(fd: i32, owner: u32, group: u32) -> i32;
    }
    // SAFETY: fd is a live file descriptor owned by the caller for the
    // duration of this call; u32::MAX leaves the owner unchanged.
    #[allow(unsafe_code)]
    let rc = unsafe { fchown(file.as_raw_fd(), u32::MAX, gid) };
    if rc == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Returns an error message when a source file has a null DACL and therefore
/// cannot be copied onto a restricted replacement without changing effective
/// access.
#[cfg(any(windows, test))]
fn windows_null_dacl_copy_error(dacl_is_null: bool) -> Option<&'static str> {
    dacl_is_null
        .then_some("source file has a null DACL; refusing to replace it with a restricted DACL")
}

#[cfg(windows)]
fn windows_wide_path(path: &Path) -> std::io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "path contains an interior NUL",
        ));
    }
    let mut wide = crate::slots::normalize_windows_extended_wide(&wide);
    wide.push(0);
    Ok(wide)
}

/// Returns the `SetNamedSecurityInfoW` security-information flags that apply
/// the source owner SID and DACL and set the target's DACL protection state to
/// match the source, so an unprotected source also clears the creation-time
/// `SE_DACL_PROTECTED` on the replacement.
#[cfg(any(windows, test))]
fn windows_dacl_copy_info(dacl_protected: bool) -> u32 {
    const OWNER_SECURITY_INFORMATION: u32 = 0x0000_0001;
    const DACL_SECURITY_INFORMATION: u32 = 0x0000_0004;
    const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;
    const UNPROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x2000_0000;
    if dacl_protected {
        OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION
    } else {
        OWNER_SECURITY_INFORMATION
            | DACL_SECURITY_INFORMATION
            | UNPROTECTED_DACL_SECURITY_INFORMATION
    }
}

/// Captured Windows security snapshot from an open file handle: the raw owner
/// SID, the raw DACL bytes plus whether the DACL is protected, or
/// `bytes: None` for a null DACL.
#[cfg(windows)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowsDaclSnapshot {
    /// Raw owner SID bytes in 4-byte aligned storage.
    owner: Vec<u32>,
    bytes: Option<Vec<u8>>,
    protected: bool,
}

/// Copies a SID into 4-byte aligned storage using `GetLengthSid`.
///
/// A null SID or an unreadable length fails closed.
#[cfg(windows)]
#[allow(unsafe_code)]
fn copy_windows_sid(
    sid: *mut std::ffi::c_void,
    get_length: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
) -> std::io::Result<Vec<u32>> {
    if sid.is_null() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "security descriptor owner SID missing",
        ));
    }
    // SAFETY: sid is a valid SID from the security descriptor being copied.
    let len = unsafe { get_length(sid) } as usize;
    if len == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "security descriptor owner SID length unreadable",
        ));
    }
    let mut copy = vec![0u32; len.div_ceil(4)];
    // SAFETY: copy has ceil(len / 4) * 4 >= len bytes, is 4-byte aligned, and
    // sid is valid for len bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(sid.cast::<u8>(), copy.as_mut_ptr().cast::<u8>(), len);
    }
    Ok(copy)
}

/// Captures the owner SID, DACL and protection state of an open Windows file
/// handle.
///
/// A null DACL is recorded as `bytes: None` rather than treated as missing so
/// callers can distinguish it from an unreadable security descriptor. A
/// missing or unreadable owner SID and any other security API failure is
/// returned so callers fail closed.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn capture_windows_dacl_handle(file: &fs::File) -> std::io::Result<WindowsDaclSnapshot> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    type Dword = u32;
    const SE_FILE_OBJECT: Dword = 1;
    const OWNER_SECURITY_INFORMATION: Dword = 0x0000_0001;
    const DACL_SECURITY_INFORMATION: Dword = 0x0000_0004;
    const SE_DACL_PROTECTED: u16 = 0x1000;
    const ACL_SIZE_INFORMATION_CLASS: Dword = 2;

    #[repr(C)]
    struct AclSizeInformation {
        ace_count: Dword,
        acl_bytes_in_use: Dword,
        acl_bytes_free: Dword,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn GetSecurityInfo(
            handle: *mut c_void,
            object_type: Dword,
            security_info: Dword,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut *mut c_void,
            descriptor: *mut *mut c_void,
        ) -> Dword;
        fn GetSecurityDescriptorControl(
            descriptor: *mut c_void,
            control: *mut u16,
            revision: *mut Dword,
        ) -> i32;
        fn GetAclInformation(
            acl: *mut c_void,
            info: *mut c_void,
            info_len: Dword,
            info_class: Dword,
        ) -> i32;
        fn GetLengthSid(sid: *mut c_void) -> Dword;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    let mut owner: *mut c_void = std::ptr::null_mut();
    let mut dacl: *mut c_void = std::ptr::null_mut();
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: file handle is live for the call and the output pointers refer
    // to valid local storage.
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
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    let result = (|| -> std::io::Result<WindowsDaclSnapshot> {
        if descriptor.is_null() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "security descriptor missing",
            ));
        }
        let owner = copy_windows_sid(owner, GetLengthSid)?;
        let mut control: u16 = 0;
        let mut revision: Dword = 0;
        // SAFETY: descriptor is a valid security descriptor owned here and
        // the output pointers refer to valid local storage.
        if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let protected = control & SE_DACL_PROTECTED != 0;
        if dacl.is_null() {
            return Ok(WindowsDaclSnapshot {
                owner,
                bytes: None,
                protected,
            });
        }
        let mut info = AclSizeInformation {
            ace_count: 0,
            acl_bytes_in_use: 0,
            acl_bytes_free: 0,
        };
        // SAFETY: dacl is a valid ACL from GetSecurityInfo and info is a
        // correctly sized local buffer.
        if unsafe {
            GetAclInformation(
                dacl,
                (&mut info as *mut AclSizeInformation).cast::<c_void>(),
                std::mem::size_of::<AclSizeInformation>() as Dword,
                ACL_SIZE_INFORMATION_CLASS,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let len = info.acl_bytes_in_use as usize;
        // SAFETY: dacl is a valid ACL with acl_bytes_in_use readable bytes.
        let bytes = unsafe { std::slice::from_raw_parts(dacl.cast::<u8>(), len) }.to_vec();
        Ok(WindowsDaclSnapshot {
            owner,
            bytes: Some(bytes),
            protected,
        })
    })();
    // SAFETY: descriptor was allocated by GetSecurityInfo and has not been
    // freed yet.
    if !descriptor.is_null() {
        unsafe {
            LocalFree(descriptor);
        }
    }
    result
}

/// Applies a captured Windows security descriptor's owner SID and DACL to
/// `target_wide`.
///
/// The target's DACL protection state is set to match the source: a protected
/// source DACL keeps `SE_DACL_PROTECTED`, while an unprotected source DACL
/// clears the creation-time protection so later parent updates inherit as
/// they would on the source. The descriptor and owner SID stay owned by the
/// caller, which frees the descriptor after this returns.
#[cfg(all(windows, test))]
#[allow(unsafe_code)]
fn apply_windows_dacl_descriptor(
    descriptor: *mut std::ffi::c_void,
    owner: *mut std::ffi::c_void,
    dacl: *mut std::ffi::c_void,
    target_wide: &mut [u16],
) -> std::io::Result<()> {
    use std::ffi::c_void;

    type Dword = u32;
    const SE_FILE_OBJECT: Dword = 1;
    const SE_DACL_PROTECTED: u16 = 0x1000;

    #[link(name = "advapi32")]
    extern "system" {
        fn SetNamedSecurityInfoW(
            object_name: *mut u16,
            object_type: Dword,
            security_info: Dword,
            owner: *mut c_void,
            group: *mut c_void,
            dacl: *mut c_void,
            sacl: *mut c_void,
        ) -> Dword;
        fn GetSecurityDescriptorControl(
            descriptor: *mut c_void,
            control: *mut u16,
            revision: *mut Dword,
        ) -> i32;
    }

    if owner.is_null() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "security descriptor owner SID missing",
        ));
    }
    if let Some(message) = windows_null_dacl_copy_error(dacl.is_null()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            message,
        ));
    }
    let mut control: u16 = 0;
    let mut revision: Dword = 0;
    // SAFETY: descriptor is a valid security descriptor owned by the caller
    // and the output pointers refer to valid local storage.
    let got_control =
        unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) };
    if got_control == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let info = windows_dacl_copy_info(control & SE_DACL_PROTECTED != 0);
    // SAFETY: target_wide is NUL terminated, and owner and dacl point into the
    // valid descriptor, which stays alive until the caller frees it.
    let status = unsafe {
        SetNamedSecurityInfoW(
            target_wide.as_mut_ptr(),
            SE_FILE_OBJECT,
            info,
            owner,
            std::ptr::null_mut(),
            dacl,
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

/// Copies the source file's Windows owner SID and DACL onto `target` before
/// any contents are written so a restrictive legacy state's access control is
/// not replaced by the save directory's inheritable DACL. The target's DACL
/// protection state is set to match the source.
#[cfg(all(windows, test))]
#[allow(unsafe_code)]
pub(crate) fn copy_windows_dacl(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::ffi::c_void;

    type Dword = u32;
    const SE_FILE_OBJECT: Dword = 1;
    const OWNER_SECURITY_INFORMATION: Dword = 0x0000_0001;
    const DACL_SECURITY_INFORMATION: Dword = 0x0000_0004;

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
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    let source_wide = windows_wide_path(source)?;
    let mut target_wide = windows_wide_path(target)?;
    let mut owner: *mut c_void = std::ptr::null_mut();
    let mut dacl: *mut c_void = std::ptr::null_mut();
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: source_wide is NUL terminated and outlives the call; the output
    // pointers refer to valid local storage.
    let status = unsafe {
        GetNamedSecurityInfoW(
            source_wide.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    let result = apply_windows_dacl_descriptor(descriptor, owner, dacl, &mut target_wide);
    // SAFETY: descriptor was allocated by GetNamedSecurityInfoW and has not
    // been freed yet.
    if !descriptor.is_null() {
        unsafe {
            LocalFree(descriptor);
        }
    }
    result
}

/// Copies the owner SID and DACL captured from an open source handle onto the
/// open `target` handle. The target's DACL protection state is set to match
/// the source.
///
/// Applying through the open target handle keeps the owner and DACL bound to
/// the same inode whose ownership and mode were captured, even if the temp
/// path name is swapped, and avoids a path-based security call after the
/// handle is closed.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn copy_windows_dacl_between_handles(
    source: &fs::File,
    target: &fs::File,
) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    type Dword = u32;
    const SE_FILE_OBJECT: Dword = 1;
    const OWNER_SECURITY_INFORMATION: Dword = 0x0000_0001;
    const DACL_SECURITY_INFORMATION: Dword = 0x0000_0004;
    const SE_DACL_PROTECTED: u16 = 0x1000;

    #[link(name = "advapi32")]
    extern "system" {
        fn GetSecurityInfo(
            handle: *mut c_void,
            object_type: Dword,
            security_info: Dword,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut *mut c_void,
            descriptor: *mut *mut c_void,
        ) -> Dword;
        fn SetSecurityInfo(
            handle: *mut c_void,
            object_type: Dword,
            security_info: Dword,
            owner: *mut c_void,
            group: *mut c_void,
            dacl: *mut c_void,
            sacl: *mut c_void,
        ) -> Dword;
        fn GetSecurityDescriptorControl(
            descriptor: *mut c_void,
            control: *mut u16,
            revision: *mut Dword,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    let mut owner: *mut c_void = std::ptr::null_mut();
    let mut dacl: *mut c_void = std::ptr::null_mut();
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: source handle is live for the call and the output pointers refer
    // to valid local storage.
    let status = unsafe {
        GetSecurityInfo(
            source.as_raw_handle().cast(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    let result = (|| -> std::io::Result<()> {
        if owner.is_null() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "security descriptor owner SID missing",
            ));
        }
        if let Some(message) = windows_null_dacl_copy_error(dacl.is_null()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                message,
            ));
        }
        let mut control: u16 = 0;
        let mut revision: Dword = 0;
        // SAFETY: descriptor is a valid security descriptor owned here and
        // the output pointers refer to valid local storage.
        if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let info = windows_dacl_copy_info(control & SE_DACL_PROTECTED != 0);
        // SAFETY: target handle is live for the call and owner and dacl point
        // into the valid descriptor, which stays alive until freed below.
        let status = unsafe {
            SetSecurityInfo(
                target.as_raw_handle().cast(),
                SE_FILE_OBJECT,
                info,
                owner,
                std::ptr::null_mut(),
                dacl,
                std::ptr::null_mut(),
            )
        };
        if status != 0 {
            return Err(std::io::Error::from_raw_os_error(status as i32));
        }
        Ok(())
    })();
    // SAFETY: descriptor was allocated by GetSecurityInfo and has not been
    // freed yet.
    if !descriptor.is_null() {
        unsafe {
            LocalFree(descriptor);
        }
    }
    result
}

/// Applies a captured Windows owner SID and DACL snapshot onto an open
/// `target` handle.
///
/// Applying through the open target handle keeps the owner and DACL bound to
/// the same inode even after the staged temp has been renamed to its published
/// name. If the owner SID cannot be restored (for example an unprivileged
/// process cannot assign another owner) the call fails so the caller removes
/// the temp and publishes nothing. A captured null DACL is rejected with the
/// same diagnostic used when copying a live source DACL.
///
/// The target handle must allow `WRITE_OWNER` as well as `WRITE_DAC`.
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn apply_windows_dacl_snapshot_handle(
    target: &fs::File,
    snapshot: &WindowsDaclSnapshot,
) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    type Dword = u32;
    const SE_FILE_OBJECT: Dword = 1;

    #[link(name = "advapi32")]
    extern "system" {
        fn SetSecurityInfo(
            handle: *mut c_void,
            object_type: Dword,
            security_info: Dword,
            owner: *mut c_void,
            group: *mut c_void,
            dacl: *mut c_void,
            sacl: *mut c_void,
        ) -> Dword;
    }

    let Some(bytes) = snapshot.bytes.as_ref() else {
        let message = windows_null_dacl_copy_error(true)
            .expect("null DACL snapshot always has a copy error message");
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            message,
        ));
    };
    if snapshot.owner.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "security descriptor owner SID missing",
        ));
    }
    // DACLs must be 4-byte aligned; copy into aligned storage for the call.
    let mut aligned = vec![0u32; bytes.len().div_ceil(4)];
    // SAFETY: aligned has ceil(len/4)*4 >= len bytes and is properly aligned,
    // and bytes is readable for its length.
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            aligned.as_mut_ptr().cast::<u8>(),
            bytes.len(),
        );
    }
    let mut owner = snapshot.owner.clone();
    let info = windows_dacl_copy_info(snapshot.protected);
    // SAFETY: target handle is live for the call and aligned and owner hold
    // the DACL and SID bytes for their full length until the call returns.
    let status = unsafe {
        SetSecurityInfo(
            target.as_raw_handle().cast(),
            SE_FILE_OBJECT,
            info,
            owner.as_mut_ptr().cast::<c_void>(),
            std::ptr::null_mut(),
            aligned.as_mut_ptr().cast::<c_void>(),
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

/// Creates a new exclusive file with a captured Windows owner SID and DACL
/// snapshot applied at creation, before any contents are written.
///
/// The snapshot's owner SID and ACL bytes are copied into 4-byte-aligned
/// storage and wrapped in a creation security descriptor with
/// `SE_DACL_PROTECTED` set so the destination directory's inheritable ACEs
/// cannot widen access between `CreateFileW` and the handle-based snapshot
/// apply that follows. Returns the opened handle with `WRITE_DAC` and
/// `WRITE_OWNER` access so the caller can apply the snapshot through the
/// handle without an intermediate window where the new file carries the
/// directory's inheritable DACL or the current user as owner.
#[cfg(windows)]
#[allow(unsafe_code)]
fn open_new_file_with_source_dacl(
    snapshot: &WindowsDaclSnapshot,
    target: &Path,
) -> std::io::Result<fs::File> {
    use std::ffi::c_void;
    use std::os::windows::io::FromRawHandle;

    type Dword = u32;
    const SECURITY_DESCRIPTOR_REVISION: Dword = 1;
    const SE_DACL_PROTECTED: u16 = 0x1000;
    const GENERIC_WRITE: Dword = 0x4000_0000;
    const READ_CONTROL: Dword = 0x0002_0000;
    const WRITE_DAC: Dword = 0x0004_0000;
    const WRITE_OWNER: Dword = 0x0008_0000;
    const FILE_SHARE_ALL: Dword = 0x0000_0007;
    const CREATE_NEW: Dword = 1;
    const FILE_ATTRIBUTE_NORMAL: Dword = 0x0000_0080;

    #[repr(C)]
    struct SecurityAttributes {
        length: Dword,
        descriptor: *mut c_void,
        inherit_handle: i32,
    }

    #[link(name = "advapi32")]
    extern "system" {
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
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            file_name: *const u16,
            desired_access: Dword,
            share_mode: Dword,
            security_attributes: *const SecurityAttributes,
            creation_disposition: Dword,
            flags_and_attributes: Dword,
            template_file: *mut c_void,
        ) -> *mut c_void;
    }

    let Some(bytes) = snapshot.bytes.as_ref() else {
        let message = windows_null_dacl_copy_error(true)
            .expect("null DACL snapshot always has a copy error message");
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            message,
        ));
    };
    if snapshot.owner.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "security descriptor owner SID missing",
        ));
    }
    let target_wide = windows_wide_path(target)?;
    // DACLs must be 4-byte aligned; copy into aligned storage for the call.
    let mut aligned = vec![0u32; bytes.len().div_ceil(4)];
    // SAFETY: aligned has ceil(len/4)*4 >= len bytes and is properly aligned,
    // and bytes is readable for its length.
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            aligned.as_mut_ptr().cast::<u8>(),
            bytes.len(),
        );
    }
    let mut owner = snapshot.owner.clone();
    let mut descriptor_storage =
        std::mem::MaybeUninit::<crate::slots::SecurityDescriptor>::zeroed();
    let descriptor = descriptor_storage.as_mut_ptr().cast::<c_void>();
    // SAFETY: descriptor points to pointer-aligned SECURITY_DESCRIPTOR storage
    // and aligned and owner hold the DACL and SID bytes for the duration of
    // the call.
    unsafe {
        if InitializeSecurityDescriptor(descriptor, SECURITY_DESCRIPTOR_REVISION) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if SetSecurityDescriptorOwner(descriptor, owner.as_mut_ptr().cast::<c_void>(), 0) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if SetSecurityDescriptorDacl(descriptor, 1, aligned.as_mut_ptr().cast::<c_void>(), 0) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        // Protect the DACL so the destination directory's inheritable ACEs
        // are not merged into the creation-time descriptor before the
        // handle-based snapshot apply below runs.
        if SetSecurityDescriptorControl(descriptor, SE_DACL_PROTECTED, SE_DACL_PROTECTED) == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    let attributes = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as Dword,
        descriptor,
        inherit_handle: 0,
    };
    // SAFETY: target_wide is NUL terminated and descriptor stays alive for the
    // duration of the call; CreateFileW copies the security descriptor onto
    // the new file before returning.
    let handle = unsafe {
        CreateFileW(
            target_wide.as_ptr(),
            GENERIC_WRITE | READ_CONTROL | WRITE_DAC | WRITE_OWNER,
            FILE_SHARE_ALL,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle as isize == -1 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: handle was just returned by CreateFileW and is owned here.
    Ok(unsafe { fs::File::from_raw_handle(handle) })
}

/// Applies the legacy state's owner, group and permissions to the staged temp
/// checkpoint.
///
/// On Unix the temp file starts at 0o600. If its owner uid differs from the
/// verified legacy state's owner uid the staged temp is refused (an
/// unprivileged process cannot preserve another owner's access, and applying
/// another owner's group/mode would publish a checkpoint the current user
/// cannot reopen), so the error propagates and recovery refuses. Otherwise the
/// temp adopts the source file's group when it differs (so collaborator group
/// access is preserved). On Linux the source access ACL captured from the
/// opened legacy-state handle is then copied through the temp descriptor, or
/// any inherited temp access ACL is removed when the source has none; on macOS
/// the captured extended ACL text bytes are parsed and applied through the
/// temp descriptor, or any extended ACL is cleared when the source has none,
/// before the source mode is restored. If the group, ACL or mode cannot be
/// preserved the error
/// propagates so the temp file is removed and recovery refuses rather than
/// silently narrowing or widening access.
fn apply_exit_temp_permissions(file: &fs::File, source: &EntryIdentity) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        let temp_uid = metadata.uid();
        if temp_uid != source.uid {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "preserving legacy state owner uid {}: staged temp owner uid {} differs",
                    source.uid, temp_uid
                ),
            ));
        }
        if metadata.gid() != source.gid {
            fchown_group(file, source.gid).map_err(|err| {
                std::io::Error::new(
                    err.kind(),
                    format!(
                        "preserving legacy state group {} and permissions: {err}",
                        source.gid
                    ),
                )
            })?;
        }
        #[cfg(target_os = "linux")]
        if let Some(acl) = source.access_acl.as_deref() {
            write_linux_access_acl_fd(file, acl)?;
        } else {
            remove_linux_access_acl_fd(file)?;
        }
        #[cfg(target_os = "macos")]
        match source.access_acl.as_deref() {
            Some(acl) => crate::slots::macos_acl::write_access_acl_fd(file, acl)?,
            None => crate::slots::macos_acl::clear_extended_acl(file)?,
        }
        file.set_permissions(source.permissions.clone())
    }
    #[cfg(not(unix))]
    {
        file.set_permissions(source.permissions.clone())
    }
}

/// Writes the replacement checkpoint into a uniquely created temp file.
///
/// On Unix the temp file is created owner-only (0o600), and on macOS with a
/// non-inheriting extended ACL so parent inheritable ACL entries are not
/// applied at open time, then refuses a legacy state owned by a different uid
/// and adopts the verified legacy state's group and permissions (refusing if
/// the owner, group, Linux access ACL or macOS extended ACL cannot be
/// preserved) before the contents are flushed and synced. On Linux the
/// verified legacy state's access ACL is copied through the temp descriptor,
/// or any inherited temp access ACL is removed when the source has none; on
/// macOS the captured extended ACL bytes are applied through the temp
/// descriptor, or any extended ACL is cleared when the source has none,
/// before the source mode is restored. On Windows the temp file is created
/// owner-only and the captured legacy state owner SID and DACL snapshot is
/// applied through the temp handle (which allows `WRITE_DAC` and
/// `WRITE_OWNER`) before any contents are written; if the owner SID or DACL
/// cannot be restored the temp is removed and recovery refuses. A checkpoint
/// whose legacy state identity has no captured snapshot is refused.
fn create_exit_temp_state(
    state_path: &Path,
    state: &[u8],
    source: &EntryIdentity,
    stage_dir_hook: Option<&dyn Fn(&Path)>,
) -> Result<StagedExitTemp, String> {
    let mut last_error: Option<std::io::Error> = None;
    for attempt in 0..EXIT_TEMP_STAGE_ATTEMPTS {
        let stage_dir = exit_temp_stage_path(state_path, attempt);
        match create_restricted_dir(&stage_dir) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(err);
                continue;
            }
            Err(err) => return Err(format!("state temp create: {err}")),
        }
        if let Some(hook) = stage_dir_hook {
            hook(&stage_dir);
        }
        let path = exit_temp_path(state_path, attempt);
        let opened = open_exit_temp(&stage_dir, &path);
        let (stage_dir_handle, mut file) = match opened {
            Ok(opened) => opened,
            Err(err) if crate::slots::is_unusable_stage_dir_error(&err) => {
                // The staging path no longer opens as the private owner-only
                // directory just created: remove that path entry without
                // following a symlink and retry the next attempt.
                crate::slots::remove_stage_entry(&stage_dir);
                last_error = Some(err);
                continue;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                crate::slots::remove_stage_entry(&stage_dir);
                last_error = Some(err);
                continue;
            }
            Err(err) => {
                crate::slots::remove_stage_entry(&stage_dir);
                return Err(format!("state temp create: {err}"));
            }
        };
        #[cfg(not(all(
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
        )))]
        let _ = stage_dir_handle;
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
        let staged_identity = match anchored_exit_stage::file_identity(&file) {
            Ok(identity) => identity,
            Err(err) => {
                drop(file);
                anchored_exit_stage::unlink_temp(&stage_dir_handle, &path);
                crate::slots::remove_stage_entry(&stage_dir);
                return Err(format!("state temp create: {err}"));
            }
        };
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
        let staged = StagedExitTemp {
            path: path.clone(),
            stage_dir: stage_dir_handle,
            staged_identity,
        };
        #[cfg(not(all(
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
        )))]
        let staged = StagedExitTemp { path: path.clone() };
        #[cfg(windows)]
        match source.dacl.as_ref() {
            Some(dacl) => {
                if let Err(err) = apply_windows_dacl_snapshot_handle(&file, dacl) {
                    drop(file);
                    remove_exit_temp(&staged);
                    return Err(format!("state temp security: {err}"));
                }
            }
            None => {
                drop(file);
                remove_exit_temp(&staged);
                return Err(
                    "state temp security: captured legacy state owner and DACL unavailable".into(),
                );
            }
        }
        if let Err(err) = file.write_all(state) {
            drop(file);
            remove_exit_temp(&staged);
            return Err(format!("state temp write: {err}"));
        }
        if let Err(err) = apply_exit_temp_permissions(&file, source) {
            drop(file);
            remove_exit_temp(&staged);
            return Err(format!("state temp permissions: {err}"));
        }
        if let Err(err) = file.flush() {
            drop(file);
            remove_exit_temp(&staged);
            return Err(format!("state temp sync: {err}"));
        }
        if let Err(err) = file.sync_all() {
            drop(file);
            remove_exit_temp(&staged);
            return Err(format!("state temp sync: {err}"));
        }
        return Ok(staged);
    }
    let detail = match last_error {
        Some(err) => format!(": {err}"),
        None => String::new(),
    };
    Err(format!(
        "state temp staging failed after {EXIT_TEMP_STAGE_ATTEMPTS} attempts{detail}"
    ))
}

#[derive(Debug)]
enum BackupCopyError {
    Collision,
    Io(std::io::Error),
}

/// Syncs a backup source's contents so a hard-linked backup is durable before
/// the live file is removed. Tries a read+write handle first and falls back to
/// read-only only when the read+write open fails (for read-only sources where
/// the filesystem permits fsync on a read-only handle). If the read+write open
/// succeeds, its sync result is returned directly so a writeback failure is
/// never hidden by retrying through another handle; if the fallback fails, the
/// caller refuses the backup.
fn sync_backup_source_contents(source: &Path) -> std::io::Result<()> {
    match fs::OpenOptions::new().read(true).write(true).open(source) {
        Ok(file) => file.sync_all(),
        Err(_) => {
            let file = fs::File::open(source)?;
            file.sync_all()
        }
    }
}

/// Creates a brand-new backup path, never overwriting anything.
///
/// Prefers an exclusive hard link to `source`, which keeps the same inode,
/// owner, group, mode and ACL/security descriptor with no exposure window.
/// The source file contents are synced through the shared inode before the
/// backup is accepted, so the rollback copy is durable before the live file is
/// removed. If the sync fails the new link is removed and the backup fails. If
/// hard links are unsupported or cross-device, falls back to copying into a new
/// file created restrictively on Unix. `expected_len` is the source length
/// captured before the backup started; the fallback copy refuses a source whose
/// opened handle length differs from it.
fn copy_new_backup(source: &Path, backup: &Path, expected_len: u64) -> Result<(), BackupCopyError> {
    match fs::hard_link(source, backup) {
        Ok(()) => {
            if let Err(err) = sync_backup_source_contents(source) {
                let _ = fs::remove_file(backup);
                return Err(BackupCopyError::Io(err));
            }
            return Ok(());
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(BackupCopyError::Collision)
        }
        Err(_) => {}
    }
    copy_new_backup_fallback(source, backup, expected_len)
}

/// Fallback copy used when an exclusive hard link cannot be made.
///
/// On Unix the backup is created owner-only (`0o600`) and stays owner-only:
/// on macOS it is created with a non-inheriting extended ACL so parent
/// inheritable ACL entries are not applied, and on Linux any inherited POSIX
/// access ACL is cleared through the new backup descriptor before the payload
/// is copied, and source mode bits and ACLs are not copied (the hard-link path
/// preserves them). On Windows the source owner SID and DACL are captured
/// once from the opened source handle, applied at backup creation through the
/// creation security descriptor, and applied again through the backup handle
/// after creation, both before any contents are copied, with no path-based
/// re-read of the source owner or DACL; if the owner or DACL cannot be
/// restored the backup is removed and the copy fails; other non-Unix platforms
/// apply the source permissions after creation.
fn copy_new_backup_fallback(
    source: &Path,
    backup: &Path,
    expected_len: u64,
) -> Result<(), BackupCopyError> {
    let source_file = fs::File::open(source).map_err(BackupCopyError::Io)?;
    let source_metadata = source_file.metadata().map_err(BackupCopyError::Io)?;
    if !source_metadata.is_file() {
        return Err(BackupCopyError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "backup source is not a regular file",
        )));
    }
    if source_metadata.len() != expected_len {
        return Err(BackupCopyError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "backup source length {} differs from the captured {expected_len} bytes",
                source_metadata.len()
            ),
        )));
    }
    #[cfg(not(unix))]
    let source_permissions = source_metadata.permissions();
    #[cfg(windows)]
    let source_dacl = {
        let dacl = capture_windows_dacl_handle(&source_file).map_err(BackupCopyError::Io)?;
        if let Some(message) = windows_null_dacl_copy_error(dacl.bytes.is_none()) {
            return Err(BackupCopyError::Io(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                message,
            )));
        }
        dacl
    };
    #[cfg(windows)]
    let opened = open_new_file_with_source_dacl(&source_dacl, backup);
    #[cfg(not(windows))]
    let opened = create_restricted_new(backup);
    let mut backup_file = match opened {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(BackupCopyError::Collision)
        }
        Err(err) => return Err(BackupCopyError::Io(err)),
    };
    #[cfg(windows)]
    if let Err(err) = apply_windows_dacl_snapshot_handle(&backup_file, &source_dacl) {
        drop(backup_file);
        let _ = fs::remove_file(backup);
        return Err(BackupCopyError::Io(err));
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let restricted = remove_linux_access_acl_fd(&backup_file)
            .and_then(|()| backup_file.set_permissions(fs::Permissions::from_mode(0o600)));
        if let Err(err) = restricted {
            drop(backup_file);
            let _ = fs::remove_file(backup);
            return Err(BackupCopyError::Io(err));
        }
    }
    // Copy at most the captured length plus one byte: the extra byte proves
    // the source grew after preflight, so a changed source can never force an
    // unbounded copy while the slot writer locks are held.
    let copied = match std::io::copy(
        &mut source_file.take(expected_len.saturating_add(1)),
        &mut backup_file,
    ) {
        Ok(copied) => copied,
        Err(err) => {
            drop(backup_file);
            let _ = fs::remove_file(backup);
            return Err(BackupCopyError::Io(err));
        }
    };
    if copied != expected_len {
        drop(backup_file);
        let _ = fs::remove_file(backup);
        let message = if copied < expected_len {
            format!("backup source ended after {copied} of the captured {expected_len} bytes")
        } else {
            format!("backup source grew beyond the captured {expected_len} bytes")
        };
        return Err(BackupCopyError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            message,
        )));
    }
    #[cfg(not(unix))]
    {
        if let Err(err) = backup_file.set_permissions(source_permissions) {
            drop(backup_file);
            let _ = fs::remove_file(backup);
            return Err(BackupCopyError::Io(err));
        }
    }
    if let Err(err) = backup_file.flush() {
        drop(backup_file);
        let _ = fs::remove_file(backup);
        return Err(BackupCopyError::Io(err));
    }
    if let Err(err) = backup_file.sync_all() {
        drop(backup_file);
        let _ = fs::remove_file(backup);
        return Err(BackupCopyError::Io(err));
    }
    Ok(())
}

/// Creates one exclusive backup per source under the shared `.legacy` suffix
/// group, retrying with a new suffix group on collision and rolling back any
/// already-created backups on error.
fn create_backup_group(
    sources: &[(PathBuf, u64)],
    backup_fn: &dyn Fn(&Path, &Path, u64) -> Result<(), BackupCopyError>,
) -> Result<Vec<PathBuf>, BackupCopyError> {
    let mut attempt = 0usize;
    loop {
        let mut created = Vec::with_capacity(sources.len());
        let mut collision = false;
        for (source, expected_len) in sources {
            let backup = legacy_backup_path(source, attempt);
            match backup_fn(source, &backup, *expected_len) {
                Ok(()) => created.push(backup),
                Err(BackupCopyError::Collision) => {
                    remove_created_files(&created);
                    collision = true;
                    break;
                }
                Err(BackupCopyError::Io(err)) => {
                    remove_created_files(&created);
                    return Err(BackupCopyError::Io(err));
                }
            }
        }
        if collision {
            attempt += 1;
            continue;
        }
        return Ok(created);
    }
}

enum PublishExitError {
    Occupied,
    Io(std::io::Error),
}

/// Replaces the legacy live state with the prepared temp file only if the
/// live path still names the same file that was backed up.
fn publish_exit_checkpoint(
    temp: &StagedExitTemp,
    state_path: &Path,
    original: &EntryIdentity,
) -> Result<(), PublishExitError> {
    if !original.matches_path(state_path) {
        return Err(PublishExitError::Occupied);
    }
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
    {
        anchored_exit_stage::publish(
            &temp.stage_dir,
            temp.path(),
            state_path,
            temp.staged_identity,
        )
        .map_err(PublishExitError::Io)
    }
    #[cfg(not(all(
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
    )))]
    {
        fs::rename(temp.path(), state_path).map_err(PublishExitError::Io)
    }
}

/// Installs a retargeted cleanup marker payload at `new_path` without
/// overwriting an existing entry, staging it in an exclusive owner-only temp
/// file and installing it with a hard link (rename fallback when linking is
/// unavailable).
fn install_retargeted_cleanup_marker(new_path: &Path, payload: &[u8]) -> std::io::Result<()> {
    let parent = new_path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = new_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "cleanup-marker".to_string());
    let mut staged: Option<(PathBuf, fs::File)> = None;
    for attempt in 0..64u32 {
        let candidate = parent.join(format!(".{file_name}.retarget.{attempt}.tmp"));
        match SlotStore::create_marker_file_new(&candidate) {
            Ok(file) => {
                staged = Some((candidate, file));
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    let Some((temp_path, mut file)) = staged else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "could not stage cleanup marker retarget temp for {}",
                new_path.display()
            ),
        ));
    };
    let written = file.write_all(payload).and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = written {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    match fs::hard_link(&temp_path, new_path) {
        Ok(()) => {
            let _ = fs::remove_file(&temp_path);
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&temp_path);
            Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "cleanup marker destination already exists: {}",
                    new_path.display()
                ),
            ))
        }
        Err(_) => {
            if fs::symlink_metadata(new_path).is_ok() {
                let _ = fs::remove_file(&temp_path);
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!(
                        "cleanup marker destination already exists: {}",
                        new_path.display()
                    ),
                ));
            }
            let renamed = fs::rename(&temp_path, new_path);
            if renamed.is_err() {
                let _ = fs::remove_file(&temp_path);
            }
            renamed
        }
    }
}

/// Atomically moves a cleanup marker to its post-publish canonical path
/// without overwriting an entry already at the destination.
///
/// A complete marker payload is re-encoded with the state identity hash
/// recomputed from `state_path` so the marker still matches the post-publish
/// stored basename (a publish rename can change casing on a case-insensitive
/// filesystem); magic, published-state and sidecar fingerprints are preserved.
/// An unreadable or malformed payload keeps the previous byte-for-byte move.
/// Returns `Ok(true)` when the marker was moved, `Ok(false)` when the paths
/// are already equal or the old marker is absent, and an error when the move
/// cannot be completed safely. Callers sync the parent directory after a
/// successful move where supported.
fn retarget_cleanup_marker(
    old_path: &Path,
    new_path: &Path,
    state_path: &Path,
) -> std::io::Result<bool> {
    if old_path == new_path {
        return Ok(false);
    }
    match fs::symlink_metadata(old_path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "cleanup marker is not a regular file: {}",
                    old_path.display()
                ),
            ));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    }
    let encoded = read_regular_file(old_path)
        .ok()
        .flatten()
        .and_then(|bytes| retarget_cleanup_marker_payload(&bytes, state_path));
    if let Some(payload) = encoded {
        install_retargeted_cleanup_marker(new_path, &payload)?;
        if let Err(err) = fs::remove_file(old_path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                let _ = fs::remove_file(new_path);
                return Err(err);
            }
        }
        return Ok(true);
    }
    match fs::hard_link(old_path, new_path) {
        Ok(()) => {
            if let Err(err) = fs::remove_file(old_path) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    let _ = fs::remove_file(new_path);
                    return Err(err);
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "cleanup marker destination already exists: {}",
                    new_path.display()
                ),
            ));
        }
        Err(_) => {
            if fs::symlink_metadata(new_path).is_ok() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!(
                        "cleanup marker destination already exists: {}",
                        new_path.display()
                    ),
                ));
            }
            fs::rename(old_path, new_path)?;
        }
    }
    Ok(true)
}

fn remove_created_files(paths: &[PathBuf]) {
    for path in paths {
        let _ = fs::remove_file(path);
    }
}

/// Creates a brand-new state file, never opening or overwriting an existing
/// one. `AlreadyExists` is reported separately so callers can try the next slot.
fn create_new_slot_state(path: &Path, state: &[u8]) -> Result<(), CreateSlotError> {
    create_new_slot_state_with_writer(path, state, |file, state| file.write_all(state))
}

/// Creates a brand-new state file using the supplied writer so tests can inject
/// a partial-write failure and verify the created artifact is removed.
fn create_new_slot_state_with_writer<W>(
    path: &Path,
    state: &[u8],
    writer: W,
) -> Result<(), CreateSlotError>
where
    W: FnOnce(&mut fs::File, &[u8]) -> std::io::Result<()>,
{
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => match writer(&mut file, state) {
            Ok(()) => Ok(()),
            Err(err) => {
                remove_created_file_if_same(&file, path);
                drop(file);
                Err(CreateSlotError::Io(err))
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(CreateSlotError::Taken),
        Err(err) => Err(CreateSlotError::Io(err)),
    }
}

/// Attempts each independent persistent-data write, collecting all errors.
fn write_persistent_data(
    save_dir: &Path,
    stem: &str,
    sram: &[u8],
    eeprom: &[u8],
    fds: Option<(&Path, &[u8])>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    if !sram.is_empty() {
        if let Err(err) = fs::write(save_dir.join(format!("{stem}.sav")), sram) {
            errors.push(format!("SRAM write: {err}"));
        }
    }
    if !eeprom.is_empty() {
        if let Err(err) = fs::write(save_dir.join("datach.eeprom"), eeprom) {
            errors.push(format!("Datach EEPROM write: {err}"));
        }
    }
    if let Some((path, image)) = fds {
        if !image.is_empty() {
            if let Err(err) = fs::write(path, image) {
                errors.push(format!("FDS disk write: {err}"));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Fixed-timestep frame clock for the desktop shell.
///
/// Uses integer `Duration` arithmetic so a long session cannot drift by
/// fractions of a frame and start emitting double frames.
#[derive(Debug)]
struct FramePacer {
    frame: Duration,
    accum: Duration,
    last: Instant,
}

impl FramePacer {
    fn new(now: Instant) -> Self {
        Self {
            frame: Duration::from_secs_f64(1.0 / 60.0988),
            accum: Duration::ZERO,
            last: now,
        }
    }

    /// Drops any partial frame so the next update starts from *now*.
    fn reset(&mut self) {
        self.accum = Duration::ZERO;
        self.last = Instant::now();
    }

    /// Returns `(frames_to_run, elapsed, wait_until_next_frame)`.
    ///
    /// A stall is allowed to catch up at most [`MAX_CATCH_UP`] frames; the
    /// rest of the backlog is discarded so audio/video stay in real time
    /// instead of playing back the stall.
    fn advance(&mut self, now: Instant, speed_percent: u32) -> (usize, f32, Duration) {
        let interval = self.frame.mul_f64(100.0 / f64::from(speed_percent.max(1)));
        let dt = now.saturating_duration_since(self.last);
        self.last = now;
        self.accum = self.accum.saturating_add(dt);
        let mut ran = 0;
        while self.accum >= interval && ran < MAX_CATCH_UP {
            self.accum -= interval;
            ran += 1;
        }
        if ran == MAX_CATCH_UP && self.accum >= interval {
            // Still behind after the bounded catch-up: resynchronise.
            self.accum = Duration::ZERO;
        }
        let wait = interval.saturating_sub(self.accum);
        (ran, dt.as_secs_f32(), wait)
    }
}

/// Keyframes plus per-frame inputs for rewind.
///
/// A full state every 30 frames gives tens of seconds of history inside the
/// configured budget; restoring one keyframe and replaying at most 29 frames
/// is cheap enough to step back while paused.
struct RewindBuffer {
    keyframes: std::collections::VecDeque<(u64, Vec<u8>)>,
    inputs: std::collections::VecDeque<(u64, [InputState; 4])>,
    bytes: usize,
    budget: usize,
    interval: u64,
}

impl RewindBuffer {
    fn new(budget_mb: u32) -> Self {
        Self {
            keyframes: std::collections::VecDeque::new(),
            inputs: std::collections::VecDeque::new(),
            bytes: 0,
            budget: usize::try_from(budget_mb).unwrap_or(64) * 1024 * 1024,
            interval: 30,
        }
    }

    fn set_budget(&mut self, budget_mb: u32) {
        self.budget = usize::try_from(budget_mb).unwrap_or(64) * 1024 * 1024;
        self.trim();
    }

    fn clear(&mut self) {
        self.keyframes.clear();
        self.inputs.clear();
        self.bytes = 0;
    }

    fn push_input(&mut self, frame: u64, input: [InputState; 4]) {
        self.inputs.push_back((frame, input));
    }

    fn push_keyframe(&mut self, frame: u64, state: Vec<u8>) {
        self.bytes += state.len();
        self.keyframes.push_back((frame, state));
        self.trim();
    }

    fn trim(&mut self) {
        while self.bytes > self.budget && self.keyframes.len() > 1 {
            if let Some((frame, state)) = self.keyframes.pop_front() {
                self.bytes = self.bytes.saturating_sub(state.len());
                let keep_from = frame + self.interval;
                while self
                    .inputs
                    .front()
                    .is_some_and(|(input_frame, _)| *input_frame < keep_from)
                {
                    self.inputs.pop_front();
                }
            }
        }
        while self
            .inputs
            .front()
            .is_some_and(|(frame, _)| self.keyframes.front().is_some_and(|(kf, _)| frame < kf))
        {
            self.inputs.pop_front();
        }
    }

    fn oldest(&self) -> Option<u64> {
        self.keyframes.front().map(|(frame, _)| *frame)
    }

    /// Restores the newest keyframe at or before `target`, replays the
    /// recorded inputs to `target`, and drops the obsolete future states.
    ///
    /// `devices` describes the active SNES port layout so a replayed frame
    /// reaches Super Multitap slots exactly as live input did. The recorded
    /// masks are passed unchanged: live input was already gated by the port
    /// state at the time it was recorded, so a later port change must not
    /// rewrite history.
    fn restore(
        &mut self,
        core: &mut dyn NesCore,
        target: u64,
        snes: bool,
        devices: [SnesPortDevice; 2],
    ) -> Option<u64> {
        let index = self
            .keyframes
            .iter()
            .rposition(|(frame, _)| *frame <= target)?;
        let (start, state) = &self.keyframes[index];
        let start = *start;
        core.load_state(state).ok()?;
        for frame in (start + 1)..=target {
            if let Some((_, input)) = self.inputs.iter().find(|(at, _)| *at == frame) {
                apply_logical_input(core, input, snes, devices);
            }
            core.run_frame().ok()?;
        }
        self.keyframes.retain(|(frame, _)| *frame <= target);
        self.inputs.retain(|(frame, _)| *frame <= target);
        self.bytes = self.keyframes.iter().map(|(_, state)| state.len()).sum();
        Some(target)
    }
}

/// A frame copied out of the core before a run-ahead restore.
struct PendingVideo {
    data: Vec<u8>,
    width: u32,
    height: u32,
    stride: usize,
    eye: Option<StereoEye>,
}

/// Consecutive left/right fields, combined for an anaglyph display.
struct StereoDisplay {
    enabled: bool,
    left: Option<(Vec<u8>, usize, usize)>,
    right: Option<(Vec<u8>, usize, usize)>,
}

impl StereoDisplay {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            left: None,
            right: None,
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.left = None;
            self.right = None;
        }
    }

    /// Stores the field for `eye` and returns the frame to display.
    ///
    /// With both eyes cached, the result is a red/cyan anaglyph: red from the
    /// left field, green and blue from the right. Until both fields exist (or
    /// when no eye is reported) the field is shown unchanged.
    fn compose(
        &mut self,
        pixels: Vec<u8>,
        width: usize,
        height: usize,
        eye: Option<StereoEye>,
    ) -> Vec<u8> {
        if !self.enabled || width == 0 || height == 0 {
            return pixels;
        }
        let Some(eye) = eye else {
            return pixels;
        };
        match eye {
            StereoEye::Left => self.left = Some((pixels.clone(), width, height)),
            StereoEye::Right => self.right = Some((pixels.clone(), width, height)),
        }
        let (Some((left, left_width, left_height)), Some((right, right_width, right_height))) =
            (&self.left, &self.right)
        else {
            return pixels;
        };
        if (*left_width, *left_height) != (width, height)
            || (*right_width, *right_height) != (width, height)
        {
            return pixels;
        }
        let mut out = pixels;
        compose_anaglyph(left, right, &mut out);
        out
    }
}

/// A loaded machine plus frontend state (pause, slot, counters).
pub struct Player {
    core: Box<dyn NesCore>,
    texture: Option<egui::TextureHandle>,
    /// Pause without dropping the machine.
    pub paused: bool,
    /// Smoothed frames per second.
    pub fps: f32,
    /// Frames since launch.
    pub frames: u64,
    /// Selected save-state slot.
    pub slot: u8,
    /// Display title.
    pub title: String,
    /// Stable save name (title + CRC).
    pub stem: String,
    /// Core id, so state files never cross between implementations.
    pub core_id: String,
    /// Effective mapper number (per-game override or header).
    pub mapper: u16,
    /// Where states/SRAM live.
    pub save_dir: PathBuf,
    /// Last operator-facing message.
    pub message: String,
    /// Texture filtering used for the next upload.
    texture_options: egui::TextureOptions,
    pacer: FramePacer,
    next_repaint: Duration,
    speed_percent: u32,
    fast_forward: bool,
    last_input: [InputState; 4],
    rewind: RewindBuffer,
    rewind_enabled: bool,
    movie_record: Option<Vec<[u16; 4]>>,
    movie_state: Option<Vec<u8>>,
    movie_playback: Option<(Vec<[u16; 4]>, usize)>,
    /// Extra frames emulated ahead of the committed frame (0 = off).
    run_ahead: u32,
    /// Persisted FDS disk path, when this machine is a disk system.
    fds_disk: Option<PathBuf>,
    sample_rate: f32,
    gamepad: [InputState; 4],
    /// Physical-port gamepad view used by the other-port Gamepad and Super
    /// Scope when a single Super Multitap owns all four logical players.
    physical_gamepad: [InputState; 4],
    keyboard_ports: [bool; 4],
    touch: InputState,
    /// Configured SNES controller-port devices.
    snes_port_devices: [SnesPortDevice; 2],
    /// Configured SNES Mouse sensitivity per physical port.
    snes_mouse_sensitivity: [SnesMouseSensitivity; 2],
    /// Latest Super Scope pointer/button state per physical port.
    snes_scope: [SuperScopeInput; 2],
    recorder: Recorder,
    /// Debugger window state and breakpoints.
    pub debug: Debugger,
    /// Which logical controller ports accept input.
    port_enabled: [bool; 4],
    /// Which physical SNES controller ports accept input.
    physical_port_enabled: [bool; 2],
    /// Output supersampling factor (1 = off).
    supersample: u32,
    /// Famicom 3D field cache and anaglyph composition.
    stereo: StereoDisplay,
    /// Last frame handed to the renderer, after stereo composition.
    last_display: Option<(Vec<u8>, u32, u32)>,
    /// Active legacy rollback netplay session, when hosting or joining.
    netplay: Option<Netplay>,
    /// Active GGRS rollback session (direct UDP).
    ggrs: Option<GgrsNetplay>,
}

/// A running netplay session.
pub struct Netplay {
    session: RollbackSession,
    transport: Box<dyn Transport>,
    sent: u32,
    received: u32,
    rollbacks: u32,
    monitor: DesyncMonitor,
    desync: Option<DesyncInfo>,
    last_hash_sent: Option<u32>,
    /// In-seam state transfer used to repair a diverged peer.
    reassembler: StateReassembler,
    state_sender: Option<StateSender>,
    /// Snapshot of the in-flight send, loaded only once a peer acknowledges it.
    pending_state: Option<(u32, Vec<u8>)>,
    awaiting_state: bool,
    last_error: Option<String>,
}

impl Netplay {
    /// Session frame number (next frame to run).
    #[must_use]
    pub const fn frame(&self) -> u32 {
        self.session.frame()
    }

    /// `(sent, received, rollbacks)` counters.
    #[must_use]
    pub const fn stats(&self) -> (u32, u32, u32) {
        (self.sent, self.received, self.rollbacks)
    }

    /// Session tuning and prediction/rollback counters.
    #[must_use]
    pub fn session_stats(&self) -> (SessionConfig, SessionStats) {
        (self.session.config(), self.session.stats())
    }

    /// `(checked, mismatches, last)` state-hash counters.
    #[must_use]
    pub fn sync_stats(&self) -> (u64, u64, Option<DesyncInfo>) {
        (
            self.monitor.checked(),
            self.monitor.mismatches(),
            self.desync,
        )
    }

    /// Whether a state transfer is in flight (sending or receiving).
    #[must_use]
    pub const fn resyncing(&self) -> bool {
        self.state_sender.is_some() || self.awaiting_state
    }

    /// Starts sending the newest fully-determined buffered state.
    ///
    /// Returns `false` when no such state exists yet; the caller retries on
    /// the next poll. Snapshotting the current live state can capture a
    /// predicted remote input, which a later rollback would normally correct
    /// (and cannot after the history is discarded), so the transfer uses a
    /// buffered pre-frame state instead.
    ///
    /// The sender's session and live core stay untouched while the chunks
    /// are in flight; the snapshot is loaded only when a matching
    /// `StateAck` arrives, so a lost or ignored transfer changes nothing.
    fn start_state_transfer(&mut self, _core: &mut dyn NesCore) -> Result<bool, CoreError> {
        let Some((frame, state)) = self.session.transfer_snapshot() else {
            return Ok(false);
        };
        self.state_sender = Some(StateSender::new(frame, &state));
        self.pending_state = Some((frame, state));
        Ok(true)
    }

    /// Paces outgoing chunks: a batch per call, then another pass for loss.
    fn pump_state(&mut self) {
        let Some(sender) = self.state_sender.as_mut() else {
            return;
        };
        for _ in 0..24 {
            match sender.next_chunk() {
                Some(chunk) => {
                    let _ = self.transport.send(chunk);
                }
                None => {
                    sender.restart();
                    break;
                }
            }
        }
    }

    /// Loads a reassembled snapshot and acknowledges it.
    ///
    /// A snapshot the core rejects is neither acknowledged nor applied; the
    /// receiver clears its wait state so the UI shows the load error instead
    /// of a stuck transfer.
    fn accept_state(
        &mut self,
        core: &mut dyn NesCore,
        state: &[u8],
        frame: u32,
        checksum: u64,
        player: u8,
    ) -> Result<(), String> {
        if let Err(err) = core.load_state(state) {
            self.awaiting_state = false;
            return Err(err.to_string());
        }
        self.session.resync_preserving_remote_inputs(frame);
        self.pending_state = None;
        self.monitor.reset();
        self.desync = None;
        self.last_hash_sent = None;
        self.awaiting_state = false;
        self.transport
            .send(
                &StateAck {
                    frame,
                    checksum,
                    player,
                }
                .encode(),
            )
            .map_err(|err| err.to_string())?;
        Ok(())
    }

    /// Applies a peer's acknowledgement of the in-flight state transfer.
    ///
    /// Returns `true` when `ack` accepted it: the pending snapshot is loaded,
    /// the session timeline restarts at its frame and the monitor is reset.
    /// Any other acknowledgement leaves the sender waiting.
    fn handle_ack(&mut self, core: &mut dyn NesCore, ack: StateAck) -> Result<bool, CoreError> {
        if !self
            .state_sender
            .as_ref()
            .is_some_and(|sender| sender.acknowledged(ack))
        {
            return Ok(false);
        }
        let Some((frame, state)) = self.pending_state.take() else {
            return Ok(false);
        };
        if let Err(err) = core.load_state(&state) {
            self.state_sender = None;
            return Err(err);
        }
        self.session.resync_preserving_remote_inputs(frame);
        self.finish_resync();
        Ok(true)
    }

    /// Clears the failure state once both sides agree again.
    fn finish_resync(&mut self) {
        self.monitor.reset();
        self.desync = None;
        self.last_hash_sent = None;
        self.state_sender = None;
        self.pending_state = None;
        self.awaiting_state = false;
    }

    /// Last transport or rollback error.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
}

impl Player {
    /// Loads a ROM and starts a machine with per-game overrides.
    ///
    /// The mapper override rewrites the iNES/NES 2.0 header before loading;
    /// the region override replaces the global region for this game.
    pub fn start_with(
        entry: &GameEntry,
        settings: &Settings,
        properties: GameProperties,
    ) -> Result<Self, String> {
        let mut rom = unko_rom::load(entry).map_err(|err| format!("read ROM: {err}"))?;
        if let Some(mapper) = properties.mapper {
            if entry.is_fds() {
                return Err("mapper overrides do not apply to FDS images".into());
            }
            apply_mapper_override(&mut rom, mapper)?;
        }
        let is_snes = unko_snes_host::is_snes_rom(&rom) && !entry.is_fds();
        let mut core: Box<dyn NesCore> = if is_snes {
            // SNES titles need the user-supplied S-SMP IPL; coprocessor
            // firmware is optional and selected by what the user installed.
            let mut adapter = crate::snes::SnesAdapter::new();
            let ipl = &settings.snes_ipl;
            if ipl.as_os_str().is_empty() {
                return Err(
                    "SNES titles need an S-SMP IPL ROM; set Settings -> Paths -> SNES IPL".into(),
                );
            }
            let bytes = fs::read(ipl)
                .map_err(|err| format!("SNES IPL ROM not found at {} ({err})", ipl.display()))?;
            adapter
                .set_firmware(unko_snes_host::FirmwareKind::Ipl, &bytes)
                .map_err(|err| err.to_string())?;
            if !settings.snes_cx4.as_os_str().is_empty() {
                let bytes = fs::read(&settings.snes_cx4).map_err(|err| {
                    format!(
                        "SNES CX4 firmware not found at {} ({err})",
                        settings.snes_cx4.display()
                    )
                })?;
                adapter
                    .set_firmware(unko_snes_host::FirmwareKind::Cx4, &bytes)
                    .map_err(|err| err.to_string())?;
            }
            if !settings.snes_dsp1.as_os_str().is_empty() {
                let bytes = fs::read(&settings.snes_dsp1).map_err(|err| {
                    format!(
                        "SNES NEC DSP firmware not found at {} ({err})",
                        settings.snes_dsp1.display()
                    )
                })?;
                adapter
                    .set_firmware(unko_snes_host::FirmwareKind::NecDsp, &bytes)
                    .map_err(|err| err.to_string())?;
            }
            Box::new(adapter)
        } else {
            crate::snes::create_for_rom(&rom)
        };
        core.set_palette(settings.palette);
        core.set_video_filter(settings.filter);
        let save_dir = settings.save_dir.clone();
        fs::create_dir_all(&save_dir).map_err(|err| format!("create save dir: {err}"))?;
        // Key saves by a content hash (FNV-1a 64) in addition to the scan CRC so
        // renamed/colliding entries cannot share battery data.
        let stem = format!("{}-{:016x}", entry.save_stem(), rom_fingerprint(&rom));
        let options = LoadOptions {
            region: properties.region.unwrap_or(settings.region),
            sample_rate: settings.sample_rate,
        };
        let fds_disk = if entry.is_fds() {
            let bios_path = &settings.fds_bios;
            let bios = fs::read(bios_path).map_err(|err| {
                format!(
                    "FDS BIOS not found at {} ({err}); set it in Settings -> Paths",
                    bios_path.display()
                )
            })?;
            let disk_path = save_dir.join(format!("{stem}.fds"));
            let disk = if disk_path.exists() {
                fs::read(&disk_path).map_err(|err| format!("read FDS image: {err}"))?
            } else {
                rom.clone()
            };
            core.load_fds(&disk, &bios, &options)
                .map_err(|err| err.to_string())?;
            // Reload from the canonical (header-normalized) disk image when the
            // input was headerless or otherwise non-canonical, so the core's
            // cartridge identity (hashed from the loaded bytes and embedded in
            // saved checkpoints) matches a restart that loads the flushed
            // canonical FDS file. Keep the raw-input fingerprint older builds
            // recorded for headerless images as a legacy state alias.
            let canonical = core.disk_image();
            if canonical != disk {
                let mut legacy_input = Vec::with_capacity(disk.len() + bios.len());
                legacy_input.extend_from_slice(&disk);
                legacy_input.extend_from_slice(&bios);
                let legacy_fingerprint = rom_fingerprint(&legacy_input);
                core.load_fds(&canonical, &bios, &options)
                    .map_err(|err| err.to_string())?;
                core.add_legacy_state_fingerprint(legacy_fingerprint);
            }
            Some(disk_path)
        } else {
            core.load(&rom, &options).map_err(|err| err.to_string())?;
            None
        };
        core.set_fds_speed(settings.fds_speed);
        core.set_fds_auto_side_swap(settings.fds_auto_side);

        // The shell re-applies the selected devices every frame; set the
        // initial pair here so the first frame already has the right devices.
        // Per-game overrides win over the global ports. The Four Score adapter
        // occupies both ports.
        let port1 = properties.port1.unwrap_or(settings.port1_device);
        let port2 = properties.port2.unwrap_or(settings.port2_device);
        let (device1, device2) = if port1 == PortDevice::FourScore || port2 == PortDevice::FourScore
        {
            (PortDevice::FourScore, PortDevice::FourScore)
        } else {
            (port1, port2)
        };
        core.set_port_device(0, device1);
        core.set_port_device(1, device2);
        core.set_audio_quality(settings.audio_quality);
        core.set_audio_filters(settings.audio_filter_model());
        core.set_channel_gains(settings.effective_channel_gains());
        core.set_audio_source(settings.audio_source);
        core.set_ram_clear(settings.ram_clear);
        core.set_ppu_reset_behavior(settings.ppu_reset);
        core.set_mmc3_alternate(settings.mmc3_alternate);
        core.set_stereo_glasses(settings.famicom_3d);
        if settings.palette == Palette::Custom {
            if let Some(table) = crate::settings::load_palette(&settings.custom_palette) {
                core.set_palette_table(table);
            }
        }

        let sram_path = save_dir.join(format!("{stem}.sav"));
        if let Ok(sram) = fs::read(&sram_path) {
            core.load_sram(&sram).map_err(|err| err.to_string())?;
        }
        // The Datach X24C02 lives in the adapter, so one file is shared by
        // every Datach game rather than keyed by ROM.
        let eeprom_path = save_dir.join("datach.eeprom");
        if let Ok(eeprom) = fs::read(&eeprom_path) {
            core.load_datach_eeprom(&eeprom);
        }

        let core_id = core.info().id.to_string();
        let mapper = properties
            .mapper
            .or_else(|| entry.header.as_ref().map(|header| header.mapper))
            .unwrap_or(0);
        let mut message = String::new();
        if !entry.is_fds()
            && settings.region == Region::Auto
            && entry.header.as_ref().is_some_and(|header| !header.nes2)
        {
            message = "No NES 2.0 header; defaulting to NTSC".to_string();
        }
        let mut player = Self {
            core,
            texture: None,
            paused: false,
            fps: 0.0,
            frames: 0,
            slot: 0,
            title: entry.title.clone(),
            stem,
            core_id,
            mapper,
            save_dir,
            message,
            texture_options: egui::TextureOptions::NEAREST,
            pacer: FramePacer::new(Instant::now()),
            next_repaint: Duration::ZERO,
            speed_percent: settings.speed_percent,
            fast_forward: false,
            sample_rate: settings.sample_rate,
            gamepad: [InputState::empty(); 4],
            physical_gamepad: [InputState::empty(); 4],
            keyboard_ports: [true, false, false, false],
            touch: InputState::empty(),
            snes_port_devices: [SnesPortDevice::Gamepad; 2],
            snes_mouse_sensitivity: [SnesMouseSensitivity::Slow; 2],
            snes_scope: [SuperScopeInput::default(); 2],
            recorder: Recorder::default(),
            debug: Debugger::default(),
            port_enabled: [true; 4],
            physical_port_enabled: [true; 2],
            supersample: settings.supersample,
            stereo: StereoDisplay::new(settings.famicom_3d),
            last_display: None,
            last_input: [InputState::empty(); 4],
            rewind: RewindBuffer::new(settings.rewind_mb),
            rewind_enabled: true,
            movie_record: None,
            movie_state: None,
            movie_playback: None,
            run_ahead: settings.run_ahead,
            fds_disk,
            netplay: None,
            ggrs: None,
        };
        reconcile_pending_slot_cleanups(&player.slots());
        player.set_snes_port_devices(settings.snes_port1_device, settings.snes_port2_device);
        player.set_snes_mouse_sensitivity(0, settings.snes_mouse_sensitivity);
        player.set_snes_mouse_sensitivity(1, settings.snes_mouse_sensitivity);
        // Resolve eligibility for the configured devices before seeding the
        // rewind buffer: a configured SNES Mouse or Super Scope starts with
        // rewind disabled and no history.
        player.update_rewind_enabled();
        player.push_rewind_keyframe();
        Ok(player)
    }

    /// Advances emulation (bounded catch-up) and refreshes the texture.
    pub fn step(&mut self, ctx: &egui::Context, mut audio: Option<&mut AudioOutput>) {
        self.apply_input(ctx);
        // Netplay keeps polling while paused: desync recovery exchanges
        // hashes and state chunks without advancing the core.
        let (desync, resolved) = self.poll_netplay();
        if let Some(desync) = desync {
            self.message = if self.netplay_engine() == Some("ggrs") {
                format!("NetPlay {desync} — stop and restart the session")
            } else {
                format!("NetPlay {desync} — repairing state")
            };
            self.paused = true;
        }
        if resolved {
            self.message = "NetPlay resynchronised from the authoritative peer".into();
            self.paused = false;
        }
        self.update_rewind_enabled();
        if self.paused {
            // A repair transfer needs frequent polls to move chunks quickly;
            // an ordinary pause can idle at a slow repaint rate.
            self.next_repaint = if self.netplay_resyncing() {
                Duration::from_millis(10)
            } else {
                Duration::from_millis(250)
            };
            return;
        }
        let effective_speed = if self.fast_forward {
            300
        } else {
            self.speed_percent
        };
        let (mut ran, dt, wait) = self.pacer.advance(Instant::now(), effective_speed);
        self.next_repaint = wait;
        if ran == 0 && self.frames == 0 {
            ran = 1;
        }
        // Run-ahead predicts input for the frames it shows, so it only makes
        // sense at real-time speed and without an authoritative input source
        // (a movie) or a live debugger stepping instruction by instruction.
        let ahead = if self.speed_percent == 100
            && !self.fast_forward
            && self.movie_record.is_none()
            && self.movie_playback.is_none()
            && self.debug.breakpoints.is_empty()
            && !self.netplay_active()
        {
            self.run_ahead
        } else {
            0
        };

        let mut pending: Option<PendingVideo> = None;
        let mut done = 0;
        while done < ran {
            if !self.consume_movie_input() {
                break;
            }
            if self.rewind_enabled && !self.peripheral_active() && !self.netplay_active() {
                self.rewind.push_input(self.frames + 1, self.last_input);
            }
            if !self.netplay_active() {
                if let Some(record) = &mut self.movie_record {
                    record.push(self.last_input.map(unko_core::InputState::bits));
                }
            }
            let mut advanced = true;
            if let Some(ggrs) = self.ggrs.as_mut() {
                let slot = usize::from(ggrs.config().local_player);
                match ggrs.step(self.core.as_core(), self.last_input[slot].bits()) {
                    Ok(true) => {}
                    Ok(false) => advanced = false,
                    Err(err) => {
                        self.message = err;
                        self.paused = true;
                        self.next_repaint = Duration::from_millis(250);
                        advanced = false;
                    }
                }
            } else if let Some(netplay) = self.netplay.as_mut() {
                let player = netplay.session.config().local_player;
                let local = self.last_input[usize::from(player)].bits();
                let ports = self.last_input.map(unko_core::InputState::bits);
                match netplay.session.step(self.core.as_core(), ports) {
                    Ok(frame) => {
                        let message = InputFrame {
                            frame,
                            player,
                            input: local,
                        }
                        .encode();
                        if let Err(err) = netplay.transport.send(&message) {
                            netplay.last_error = Some(err.to_string());
                        } else {
                            netplay.sent += 1;
                        }
                        if frame.is_multiple_of(30) {
                            for (number, hash) in
                                netplay.session.settled_hashes(netplay.last_hash_sent)
                            {
                                netplay.last_hash_sent = Some(number);
                                netplay.monitor.record_local(number, hash);
                                let message = StateHash {
                                    frame: number,
                                    player,
                                    hash,
                                };
                                let _ = netplay.transport.send(&message.encode());
                            }
                        }
                    }
                    Err(err) => {
                        self.message = err.to_string();
                        self.paused = true;
                        self.next_repaint = Duration::from_millis(250);
                        break;
                    }
                }
            } else if self.debug.breakpoints.is_empty() || !self.core.debug_supported() {
                if let Err(err) = self.core.run_frame() {
                    self.message = err.to_string();
                    self.paused = true;
                    self.next_repaint = Duration::from_millis(250);
                    break;
                }
            } else {
                match self.run_to_breakpoint() {
                    Ok(Some(pc)) => {
                        self.message = format!("Breakpoint at ${pc:04X}");
                        self.paused = true;
                        self.next_repaint = Duration::from_millis(250);
                        break;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        self.message = err;
                        self.paused = true;
                        self.next_repaint = Duration::from_millis(250);
                        break;
                    }
                }
            }
            if !advanced {
                break;
            }
            self.frames += 1;
            done += 1;
            if self.speed_percent == 100 {
                if let Some(out) = audio.as_deref_mut() {
                    out.push(self.core.audio().samples);
                }
            }
            self.recorder.push_audio(self.core.audio().samples);
            let video = self.core.video();
            self.recorder.push_frame(
                video.data,
                video.width as usize,
                video.height as usize,
                video.stride,
            );

            // Run-ahead: the first frame above is the committed frame. Keep
            // its end state, run `ahead - 1` extra frames for the picture the
            // player will see, then restore the committed state so the next
            // update continues from the right place.
            let mut lead_state = None;
            if ahead > 0 {
                let mut state = Vec::new();
                match self.core.save_state(&mut state) {
                    Ok(()) => {
                        let mut failed = false;
                        for _ in 1..ahead {
                            if let Err(err) = self.core.run_frame() {
                                self.message = err.to_string();
                                self.paused = true;
                                self.next_repaint = Duration::from_millis(250);
                                failed = true;
                                break;
                            }
                        }
                        let video = self.core.video();
                        pending = Some(PendingVideo {
                            data: video.data.to_vec(),
                            width: video.width,
                            height: video.height,
                            stride: video.stride,
                            eye: self.core.stereo_eye(),
                        });
                        if let Err(err) = self.core.load_state(&state) {
                            self.message = err.to_string();
                            self.paused = true;
                            self.next_repaint = Duration::from_millis(250);
                            failed = true;
                        }
                        if failed {
                            break;
                        }
                        lead_state = Some(state);
                    }
                    Err(err) => {
                        self.message = err.to_string();
                        self.paused = true;
                        self.next_repaint = Duration::from_millis(250);
                        break;
                    }
                }
            }
            if self.rewind_enabled
                && !self.peripheral_active()
                && self.frames.is_multiple_of(self.rewind.interval)
            {
                if let Some(state) = lead_state {
                    self.rewind.push_keyframe(self.frames, state);
                } else {
                    self.push_rewind_keyframe();
                }
            }
        }

        if done > 0 {
            if let Some(video) = pending.take() {
                self.upload_pixels(
                    ctx,
                    &video.data,
                    video.width as usize,
                    video.height as usize,
                    video.stride,
                    video.eye,
                );
            } else {
                self.upload(ctx);
            }
            if dt > 0.0001 {
                let instant = done as f32 / dt;
                self.fps = if self.fps == 0.0 {
                    instant
                } else {
                    self.fps * 0.9 + instant * 0.1
                };
            }
        }
    }

    /// Consumes one movie input (playback) and applies it to the core.
    /// Returns false when a playback ended this frame.
    fn consume_movie_input(&mut self) -> bool {
        let Some((inputs, index)) = &mut self.movie_playback else {
            return true;
        };
        let Some(input) = inputs.get(*index).copied() else {
            self.movie_playback = None;
            self.paused = true;
            self.next_repaint = Duration::from_millis(250);
            self.message = "Movie finished".to_string();
            return false;
        };
        *index += 1;
        for (port, bits) in input.iter().enumerate() {
            self.last_input[port] = InputState::from_bits(*bits);
        }
        let snes = self.is_snes();
        let devices = self.snes_port_devices;
        apply_logical_input(self.core.as_mut(), &self.last_input, snes, devices);
        true
    }

    /// The SNES controller-port devices currently accepted by the core.
    ///
    /// Netplay coerces peripherals to gamepads and a running movie owns its
    /// recorded layout, so callers route from this accepted layout rather
    /// than the raw settings.
    #[must_use]
    pub const fn snes_port_devices(&self) -> [SnesPortDevice; 2] {
        self.snes_port_devices
    }

    /// Whether the live logical pads and the physical view can disagree for
    /// the current SNES device layout.
    ///
    /// A single Super Multitap makes all four logical players follow its
    /// owning port while the other physical port's Gamepad or Super Scope
    /// reads its own input source. With two Super Multitaps a disabled
    /// physical port gates one multitap in live input while recorded masks
    /// replay to both. Movies and rewind record only the logical masks, so any
    /// Super Multitap layout cannot be replayed faithfully.
    fn snes_views_can_differ(&self) -> bool {
        self.is_snes()
            && self
                .snes_port_devices
                .contains(&SnesPortDevice::SuperMultitap)
    }

    /// Whether an active SNES peripheral records input that the movie and
    /// rewind masks cannot reconstruct.
    fn peripheral_active(&self) -> bool {
        self.is_snes()
            && self
                .snes_port_devices
                .iter()
                .any(|device| matches!(device, SnesPortDevice::Mouse | SnesPortDevice::SuperScope))
    }

    /// Starts recording an input movie from the current machine state.
    pub fn start_movie_recording(&mut self) -> Result<(), String> {
        if self.movie_playback.is_some() {
            return Err("stop movie playback first".into());
        }
        if self.peripheral_active() {
            return Err(
                "Movie recording is unavailable while a SNES Mouse or Super Scope is active".into(),
            );
        }
        if self.snes_views_can_differ() {
            return Err("Movie recording is unavailable while a Super Multitap is active".into());
        }
        let mut state = Vec::new();
        self.core
            .save_state(&mut state)
            .map_err(|err| err.to_string())?;
        self.movie_record = Some(Vec::new());
        self.movie_state = Some(state);
        self.message = "Recording input movie".to_string();
        Ok(())
    }

    /// Stops recording and writes the movie.
    pub fn stop_movie_recording(&mut self, path: &std::path::Path) -> Result<(), String> {
        let Some(inputs) = self.movie_record.take() else {
            return Err("not recording a movie".into());
        };
        let Some(state) = self.movie_state.take() else {
            return Err("missing movie start state".into());
        };
        crate::movie::Movie {
            stem: self.stem.clone(),
            state,
            inputs,
        }
        .save(path)
        .map_err(|err| err.to_string())?;
        self.message = format!("Saved input movie to {}", path.display());
        Ok(())
    }

    /// Loads a movie state and starts playback.
    pub fn start_movie_playback(&mut self, movie: crate::movie::Movie) -> Result<(), String> {
        if self.movie_record.is_some() {
            return Err("stop recording first".into());
        }
        if movie.stem != self.stem {
            return Err("movie belongs to another game".into());
        }
        if self.peripheral_active() {
            return Err(
                "Movie playback is unavailable while a SNES Mouse or Super Scope is active".into(),
            );
        }
        if self.snes_views_can_differ() {
            return Err("Movie playback is unavailable while a Super Multitap is active".into());
        }
        let mut prior_state = Vec::new();
        self.core
            .save_state(&mut prior_state)
            .map_err(|err| err.to_string())?;
        let prior_devices = self.snes_port_devices;
        let prior_scope = self.snes_scope;
        self.core
            .load_state(&movie.state)
            .map_err(|err| err.to_string())?;
        // The movie state restores the device layout it was recorded with.
        // Adopt that layout as the cache so playback routes recorded buttons
        // through the same devices; do not force the configured settings back
        // over the restored one.
        self.adopt_snes_devices_from_core();
        // The guard above only checked the current layout. A movie whose
        // start state restores a Mouse or Super Scope cannot be replayed from
        // logical masks, so restore the prior machine state and device cache.
        if self.peripheral_active() {
            self.core
                .load_state(&prior_state)
                .map_err(|err| err.to_string())?;
            self.snes_port_devices = prior_devices;
            self.snes_scope = prior_scope;
            return Err(
                "Movie playback is unavailable while a SNES Mouse or Super Scope is active".into(),
            );
        }
        self.movie_playback = Some((movie.inputs, 0));
        self.paused = false;
        self.pacer.reset();
        self.next_repaint = Duration::ZERO;
        self.rewind.clear();
        self.frames = 0;
        self.message = "Playing input movie".to_string();
        Ok(())
    }

    /// Reads the device layout restored by a state load from the SNES core and
    /// adopts it into the cache.
    fn adopt_snes_devices_from_core(&mut self) {
        let Some(adapter) = self
            .core
            .as_any()
            .downcast_ref::<crate::snes::SnesAdapter>()
        else {
            return;
        };
        for (port, slot) in self.snes_port_devices.iter_mut().enumerate() {
            *slot = adapter.snes_port_device(port);
            self.snes_scope[port] = SuperScopeInput::default();
        }
    }

    /// Stops movie playback and leaves the machine paused.
    pub fn stop_movie_playback(&mut self) {
        if self.movie_playback.take().is_some() {
            self.paused = true;
            self.message = "Movie playback stopped".to_string();
        }
    }

    /// Whether an input movie is being recorded.
    #[must_use]
    pub fn movie_recording(&self) -> bool {
        self.movie_record.is_some()
    }

    /// Whether an input movie is being played back.
    #[must_use]
    pub fn movie_playing(&self) -> bool {
        self.movie_playback.is_some()
    }

    /// Number of frames captured by the active movie recording.
    #[must_use]
    pub fn movie_recorded_frames(&self) -> usize {
        self.movie_record.as_ref().map_or(0, Vec::len)
    }

    /// Playback progress `(current, total)` when a movie is playing.
    #[must_use]
    pub fn movie_progress(&self) -> Option<(usize, usize)> {
        self.movie_playback
            .as_ref()
            .map(|(inputs, index)| (*index, inputs.len()))
    }

    fn update_rewind_enabled(&mut self) {
        let enabled = self.speed_percent == 100
            && !self.fast_forward
            && !self.recording()
            && self.movie_record.is_none()
            && self.movie_playback.is_none()
            && !self.peripheral_active()
            && !self.snes_views_can_differ();
        if enabled == self.rewind_enabled {
            return;
        }
        self.rewind_enabled = enabled;
        self.rewind.clear();
        if enabled {
            self.push_rewind_keyframe();
        }
    }

    /// Records a rewind keyframe when rewind is currently enabled.
    ///
    /// Callers do not need to check eligibility: a start, reset or state load
    /// while a SNES Mouse or Super Scope is active (or a movie is running)
    /// leaves the buffer empty instead of seeding a keyframe that cannot be
    /// rewound to.
    fn push_rewind_keyframe(&mut self) {
        if !self.rewind_enabled {
            return;
        }
        let mut state = Vec::new();
        if self.core.save_state(&mut state).is_ok() {
            self.rewind.push_keyframe(self.frames, state);
        }
    }

    /// Number of FDS disk sides (0 for cartridges).
    #[must_use]
    pub fn disk_sides(&self) -> usize {
        self.core.disk_sides()
    }

    /// Currently inserted FDS side.
    #[must_use]
    pub fn current_disk_side(&self) -> usize {
        self.core.current_disk_side()
    }

    /// Inserts an FDS side, or ejects it with `None`.
    pub fn insert_disk_side(&mut self, side: Option<usize>) {
        self.core.insert_disk_side(side);
    }

    /// Sets the FDS transfer-speed multiplier (1/2/4/8).
    pub fn set_fds_speed(&mut self, speed: u8) {
        self.core.set_fds_speed(speed);
    }

    /// Enables or disables automatic FDS side swapping.
    pub fn set_fds_auto_side_swap(&mut self, enabled: bool) {
        self.core.set_fds_auto_side_swap(enabled);
    }

    /// Selects the alternate MMC3A/NEC IRQ revision.
    pub fn set_mmc3_alternate(&mut self, alternate: bool) {
        self.core.set_mmc3_alternate(alternate);
    }

    /// Attaches Famicom 3D shutter glasses and enables anaglyph output.
    pub fn set_famicom_3d(&mut self, enabled: bool) {
        self.stereo.set_enabled(enabled);
        self.core.set_stereo_glasses(enabled);
    }

    /// Changes the rewind budget (64, 128 or 256 MiB).
    pub fn set_rewind_mb(&mut self, budget_mb: u32) {
        self.rewind.set_budget(budget_mb);
    }

    /// Number of frames currently available to rewind.
    #[must_use]
    pub fn rewind_available(&self) -> u64 {
        self.frames
            .saturating_sub(self.rewind.oldest().unwrap_or(self.frames))
    }

    /// Steps one frame back while paused. Returns whether the frame changed.
    pub fn rewind_step(&mut self, ctx: &egui::Context) -> bool {
        if self.peripheral_active() {
            self.message =
                "Rewind is unavailable while a SNES Mouse or Super Scope is active".to_string();
            return false;
        }
        if self.snes_views_can_differ() {
            self.message = "Rewind is unavailable while a Super Multitap is active".to_string();
            return false;
        }
        if !self.rewind_enabled {
            self.message = "Rewind is unavailable".to_string();
            return false;
        }
        let Some(oldest) = self.rewind.oldest() else {
            return false;
        };
        let target = self.frames.saturating_sub(1);
        if target < oldest {
            self.message = "Rewind buffer exhausted".to_string();
            return false;
        }
        self.paused = true;
        let snes = self.is_snes();
        let devices = self.snes_port_devices;
        if self
            .rewind
            .restore(self.core.as_mut(), target, snes, devices)
            .is_some()
        {
            self.frames = target;
            self.pacer.reset();
            self.next_repaint = Duration::from_millis(250);
            self.upload(ctx);
            self.message = format!("Rewound to frame {target}");
            true
        } else {
            false
        }
    }

    /// Steps instructions until the frame completes or a breakpoint is hit.
    ///
    /// Returns the program counter of the breakpoint, or `None` when the frame
    /// completed normally. The first instruction after resuming is always
    /// executed, so resuming from a breakpoint does not trap immediately.
    fn run_to_breakpoint(&mut self) -> Result<Option<u16>, String> {
        let start = self.core.debug_ppu().map(|ppu| ppu.frame);
        for step in 0..2_000_000u32 {
            if step > 0 {
                if let Some(cpu) = self.core.debug_cpu() {
                    if self.debug.breakpoints.contains(&cpu.pc) {
                        return Ok(Some(cpu.pc));
                    }
                }
            }
            self.core.debug_step().map_err(|err| err.to_string())?;
            if self.core.debug_ppu().map(|ppu| ppu.frame) != start {
                return Ok(None);
            }
        }
        Err("breakpoint run exceeded its instruction budget".into())
    }

    /// Assembles the debugger snapshot for the current machine state.
    #[must_use]
    pub fn debug_view(&self) -> Option<DebugView> {
        let cpu = self.core.debug_cpu()?;
        let ppu = self.core.debug_ppu()?;
        let apu = self.core.debug_apu()?;
        let palette = self.core.debug_palette()?;
        let mut listing = Vec::with_capacity(8);
        let mut address = cpu.pc;
        for _ in 0..8 {
            let Some(line) = self.core.debug_disassemble(address) else {
                break;
            };
            let advance = line.bytes.len().max(1) as u16;
            listing.push(line);
            address = address.wrapping_add(advance);
        }
        let base = (self.debug.space.clamp(u32::from(self.debug.address)) as u16) & !0x0F;
        let mut memory = Vec::with_capacity(128);
        for offset in 0..128u16 {
            memory.push(
                self.core
                    .debug_peek(self.debug.space, base.wrapping_add(offset))
                    .unwrap_or(0),
            );
        }
        let mut oam = Vec::with_capacity(256);
        for offset in 0..256u16 {
            oam.push(self.core.debug_peek(DebugSpace::Oam, offset).unwrap_or(0));
        }
        Some(DebugView {
            cpu,
            ppu,
            apu,
            listing,
            memory,
            memory_base: base,
            palette,
            oam,
        })
    }

    /// Executes one CPU instruction and refreshes the displayed frame.
    pub fn debug_step_instruction(&mut self, ctx: &egui::Context) -> Result<u32, String> {
        self.apply_input(ctx);
        let cycles = self.core.debug_step().map_err(|err| err.to_string())?;
        self.upload(ctx);
        Ok(cycles)
    }

    /// Executes one display frame while paused and refreshes the texture.
    pub fn debug_step_frame(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.apply_input(ctx);
        self.core.run_frame().map_err(|err| err.to_string())?;
        self.frames += 1;
        self.upload(ctx);
        Ok(())
    }

    /// Applies one debugger action. `ctx` is used to refresh the video texture.
    pub fn apply_debug(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Pause => self.paused = true,
            Action::Resume => {
                self.paused = false;
                self.pacer.reset();
                self.next_repaint = Duration::ZERO;
            }
            Action::StepInstruction => {
                self.paused = true;
                match self.debug_step_instruction(ctx) {
                    Ok(cycles) => self.debug.message = format!("stepped {cycles} cycles"),
                    Err(err) => self.debug.message = err,
                }
            }
            Action::StepFrame => {
                self.paused = true;
                match self.debug_step_frame(ctx) {
                    Ok(()) => self.debug.message = "stepped one frame".into(),
                    Err(err) => self.debug.message = err,
                }
            }
            Action::Reset => {
                self.reset();
                self.debug.message = "reset".into();
            }
            Action::Poke(space, address, value) => {
                if self.core.debug_poke(space, address, value) {
                    self.debug.message = format!("wrote ${value:02X} to ${address:04X}");
                } else {
                    self.debug.message = format!("${address:04X} is read-only");
                }
            }
            Action::ToggleBreakpoint(pc) => {
                if let Some(index) = self.debug.breakpoints.iter().position(|value| *value == pc) {
                    self.debug.breakpoints.remove(index);
                    self.debug.message = format!("removed breakpoint ${pc:04X}");
                } else {
                    self.debug.breakpoints.push(pc);
                    self.debug.message = format!("breakpoint set at ${pc:04X}");
                }
            }
            Action::RemoveBreakpoint(pc) => {
                self.debug.breakpoints.retain(|value| *value != pc);
                self.debug.message = format!("removed breakpoint ${pc:04X}");
            }
            Action::ClearBreakpoints => {
                self.debug.breakpoints.clear();
                self.debug.message = "cleared breakpoints".into();
            }
            Action::ShowAddress(space, address) => {
                self.debug.space = space;
                self.debug.address = space.clamp(u32::from(address)) as u16;
            }
        }
        ctx.request_repaint();
    }

    /// How long the UI should wait before the next emulation update.
    #[must_use]
    pub fn next_repaint(&self) -> Duration {
        if self.paused {
            Duration::from_millis(250)
        } else {
            self.next_repaint
        }
    }

    fn apply_input(&mut self, ctx: &egui::Context) {
        let keyboard = ctx.input(|i| {
            let mut state = InputState::empty();
            state = state.with(InputState::UP, i.key_down(egui::Key::ArrowUp));
            state = state.with(InputState::DOWN, i.key_down(egui::Key::ArrowDown));
            state = state.with(InputState::LEFT, i.key_down(egui::Key::ArrowLeft));
            state = state.with(InputState::RIGHT, i.key_down(egui::Key::ArrowRight));
            state = state.with(InputState::A, i.key_down(egui::Key::X));
            state = state.with(InputState::B, i.key_down(egui::Key::Z));
            state = state.with(InputState::START, i.key_down(egui::Key::Enter));
            state = state.with(InputState::SELECT, i.modifiers.shift);
            state
        });
        let mut pads = self.gamepad;
        for (port, state) in pads.iter_mut().enumerate() {
            if !self.port_enabled[port] {
                *state = InputState::empty();
            }
        }
        // With a Super Multitap on both physical ports the four logical
        // players are shared and stay logically enabled while either port is
        // on, so keyboard must follow the physical port instead.
        let dual_multitap =
            self.is_snes() && self.snes_port_devices == [SnesPortDevice::SuperMultitap; 2];
        for (port, state) in pads.iter_mut().enumerate() {
            let keyboard_enabled = if dual_multitap {
                self.physical_port_enabled
                    .get(port)
                    .copied()
                    .unwrap_or(false)
            } else {
                self.port_enabled[port]
            };
            if self.keyboard_ports[port] && keyboard_enabled {
                *state = InputState::from_bits(state.bits() | keyboard.bits());
            }
        }
        // Any Super Multitap (single or dual) makes the logical players follow
        // its owning port, so touch must follow physical port 0 instead of the
        // logical player gate.
        let any_multitap = self.is_snes()
            && self
                .snes_port_devices
                .contains(&SnesPortDevice::SuperMultitap);
        let touch_enabled = if any_multitap {
            self.physical_port_enabled[0]
        } else {
            self.port_enabled[0]
        };
        if touch_enabled {
            pads[0] = InputState::from_bits(pads[0].bits() | self.touch.bits());
        }
        self.last_input = pads;
        if self.is_snes() {
            let physical_pads = self.physical_pads(keyboard);
            self.apply_snes_input(&pads, &physical_pads, keyboard);
            return;
        }
        for (port, state) in pads.iter().enumerate() {
            self.core.set_input(port, *state);
        }
    }

    /// Physically-gated pad view for the SNES devices on ports 0 and 1.
    ///
    /// A single Super Multitap makes all four logical players follow its
    /// owning port, so the other physical port's Gamepad and Super Scope
    /// controls read from the physical-port view instead of the logical masks.
    fn physical_pads(&self, keyboard: InputState) -> [InputState; 4] {
        let mut pads = [InputState::empty(); 4];
        for (port, state) in pads.iter_mut().take(2).enumerate() {
            if !self.physical_device_enabled(port) {
                continue;
            }
            let mut value = self.physical_gamepad[port];
            if self.keyboard_ports[port] {
                value = InputState::from_bits(value.bits() | keyboard.bits());
            }
            if port == 0 {
                value = InputState::from_bits(value.bits() | self.touch.bits());
            }
            *state = value;
        }
        pads
    }

    /// Whether the device on physical SNES port `port` may use its host input.
    ///
    /// A single Super Multitap makes all four logical players follow its
    /// owning port, so the other port's own device is gated only by that
    /// physical port. Otherwise the logical port gate also applies.
    fn physical_device_enabled(&self, port: usize) -> bool {
        if !self.physical_port_enabled[port] {
            return false;
        }
        if self.snes_port_devices[1 - port] == SnesPortDevice::SuperMultitap {
            return true;
        }
        self.port_enabled[port]
    }

    /// Applies the logical player inputs to the active device on each physical
    /// SNES controller port.
    fn apply_snes_input(
        &mut self,
        pads: &[InputState; 4],
        physical_pads: &[InputState; 4],
        keyboard: InputState,
    ) {
        apply_snes_logical_input(
            self.core.as_mut(),
            pads,
            physical_pads,
            self.snes_port_devices,
            self.physical_port_enabled,
        );
        let devices = self.snes_port_devices;
        let physical = [
            self.physical_device_enabled(0),
            self.physical_device_enabled(1),
        ];
        for (port, device) in devices.into_iter().enumerate() {
            if device != SnesPortDevice::SuperScope {
                continue;
            }
            let pad_controls = physical_pads[port];
            let keyboard_controls = if physical[port] {
                keyboard
            } else {
                InputState::empty()
            };
            let stored = self.snes_scope[port];
            let input = SuperScopeInput {
                pause: pad_controls.is_pressed(InputState::START)
                    || keyboard_controls.is_pressed(InputState::START),
                turbo: pad_controls.is_pressed(InputState::SELECT)
                    || keyboard_controls.is_pressed(InputState::SELECT),
                ..stored
            };
            self.snes_scope[port] = input;
            if let Some(adapter) = self
                .core
                .as_any_mut()
                .downcast_mut::<crate::snes::SnesAdapter>()
            {
                adapter.snes_set_super_scope(port, input);
            }
        }
    }

    /// Starts a rollback netplay session with the given transport.
    ///
    /// Movies, rewind and run-ahead are disabled while netplay is active.
    #[cfg(test)]
    #[cfg(test)]
    pub fn start_netplay(&mut self, transport: Box<dyn Transport>, buffer_frames: usize) {
        self.start_netplay_with(
            transport,
            SessionConfig {
                buffer_frames,
                ..SessionConfig::default()
            },
        );
    }

    /// Starts a GGRS direct-UDP session. The core resets so both peers begin
    /// from the same power-on state; frames do not advance until GGRS has
    /// completed its handshake.
    pub fn start_ggrs_netplay(
        &mut self,
        bind_port: u16,
        peers: &[String],
        config: SessionConfig,
    ) -> Result<(), String> {
        self.validate_snes_netplay_devices()?;
        let fps = self.frame_rate().round().clamp(1.0, 240.0) as u32;
        let session = GgrsNetplay::start_with_fps(bind_port, peers, config, fps)?;
        self.begin_ggrs(session);
        Ok(())
    }

    /// Starts GGRS over a completed hole-punch transport.
    pub fn start_ggrs_punch(
        &mut self,
        transport: HolePunchTransport,
        peers: &[String],
        config: SessionConfig,
    ) -> Result<(), String> {
        self.validate_snes_netplay_devices()?;
        let fps = self.frame_rate().round().clamp(1.0, 240.0) as u32;
        let session = GgrsNetplay::start_punch_with_fps(transport, peers, config, fps)?;
        self.begin_ggrs(session);
        Ok(())
    }

    /// Starts GGRS over a joined relay room.
    pub fn start_ggrs_relay(
        &mut self,
        transport: RelayTransport,
        config: SessionConfig,
    ) -> Result<(), String> {
        self.validate_snes_netplay_devices()?;
        let fps = self.frame_rate().round().clamp(1.0, 240.0) as u32;
        let session = GgrsNetplay::start_relay_with_fps(transport, config, fps)?;
        self.begin_ggrs(session);
        Ok(())
    }

    /// Rejects SNES peripheral devices that cannot be transmitted by the
    /// netplay input path (standard gamepads only).
    fn validate_snes_netplay_devices(&self) -> Result<(), String> {
        if !self.is_snes() {
            return Ok(());
        }
        for (port, device) in self.snes_port_devices.iter().enumerate() {
            let name = match device {
                SnesPortDevice::Gamepad => continue,
                SnesPortDevice::SuperMultitap => "Super Multitap",
                SnesPortDevice::Mouse => "SNES Mouse",
                SnesPortDevice::SuperScope => "Super Scope",
            };
            return Err(format!(
                "Netplay only supports SNES gamepads; port {} has a {name}",
                port + 1
            ));
        }
        Ok(())
    }

    fn begin_ggrs(&mut self, session: GgrsNetplay) {
        let _ = self.core.reset();
        self.normalize_snes_netplay_mouse_state();
        self.ggrs = Some(session);
        self.netplay = None;
        self.frames = 0;
        self.paused = false;
    }

    /// Puts both ports' dormant Mouse state into the canonical power-on form
    /// so two Gamepad-only netplay peers serialize identical state.
    fn normalize_snes_netplay_mouse_state(&mut self) {
        if !self.is_snes() {
            return;
        }
        if let Some(adapter) = self
            .core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
        {
            for port in 0..2 {
                adapter.snes_normalize_dormant_mouse(port);
            }
        }
    }

    /// Starts a rollback netplay session with explicit tuning.
    ///
    /// Movies, rewind and run-ahead are disabled while netplay is active.
    #[cfg(test)]
    pub fn start_netplay_with(&mut self, transport: Box<dyn Transport>, config: SessionConfig) {
        self.movie_record = None;
        self.movie_playback = None;
        self.movie_state = None;
        self.rewind_enabled = false;
        self.normalize_snes_netplay_mouse_state();
        self.netplay = Some(Netplay {
            session: RollbackSession::with_config(config),
            transport,
            sent: 0,
            received: 0,
            rollbacks: 0,
            monitor: DesyncMonitor::default(),
            desync: None,
            last_hash_sent: None,
            reassembler: StateReassembler::default(),
            state_sender: None,
            pending_state: None,
            awaiting_state: false,
            last_error: None,
        });
    }

    /// Changes the prediction mode of the active session.
    pub fn set_netplay_prediction(&mut self, prediction: PredictionMode) {
        if let Some(netplay) = &mut self.netplay {
            netplay.session.set_prediction(prediction);
        }
    }

    /// Changes the input delay of the active session (clamped to 0..=16).
    pub fn set_netplay_input_delay(&mut self, delay: u32) {
        if let Some(ggrs) = &mut self.ggrs {
            ggrs.set_input_delay(delay);
        }
        if let Some(netplay) = &mut self.netplay {
            netplay.session.set_input_delay(delay);
        }
    }

    /// Stops netplay and returns to local input.
    pub fn stop_netplay(&mut self) {
        let was_active = self.netplay_active();
        self.netplay = None;
        self.ggrs = None;
        if was_active {
            for port in 0..self.snes_mouse_sensitivity.len() {
                self.apply_snes_mouse_sensitivity(port);
            }
        }
    }

    /// Whether a netplay session is active.
    #[must_use]
    pub const fn netplay_active(&self) -> bool {
        self.netplay.is_some() || self.ggrs.is_some()
    }

    /// Rollback engine in use, when a session is active.
    #[must_use]
    pub const fn netplay_engine(&self) -> Option<&'static str> {
        if self.ggrs.is_some() {
            Some("ggrs")
        } else if self.netplay.is_some() {
            Some("legacy")
        } else {
            None
        }
    }

    /// `(session frame, sent, received, rollbacks)` when netplay is active.
    #[must_use]
    pub fn netplay_stats(&self) -> Option<(u32, u32, u32, u32)> {
        if let Some(ggrs) = &self.ggrs {
            let stats = ggrs.stats();
            return Some((
                stats.frame,
                stats.frame,
                ggrs.confirmed_frame(),
                stats.rollbacks,
            ));
        }
        self.netplay.as_ref().map(|netplay| {
            let (sent, received, rollbacks) = netplay.stats();
            (netplay.frame(), sent, received, rollbacks)
        })
    }

    /// Session tuning and prediction/rollback counters when netplay is
    /// active.
    #[must_use]
    pub fn netplay_session_stats(&self) -> Option<(SessionConfig, SessionStats)> {
        if let Some(ggrs) = &self.ggrs {
            return Some((ggrs.config(), ggrs.stats()));
        }
        self.netplay.as_ref().map(Netplay::session_stats)
    }

    /// Whether a desync repair transfer is in flight.
    #[must_use]
    pub fn netplay_resyncing(&self) -> bool {
        self.netplay.as_ref().is_some_and(Netplay::resyncing)
    }

    /// `(ping_ms, frames_behind)` for GGRS, when available.
    #[must_use]
    pub fn netplay_network_stats(&self) -> Option<(u128, i32)> {
        self.ggrs.as_ref().and_then(GgrsNetplay::network_stats)
    }

    /// `(checked, mismatches, last)` state-hash counters when netplay is
    /// active.
    #[must_use]
    pub fn netplay_sync_stats(&self) -> Option<(u64, u64, Option<DesyncInfo>)> {
        if let Some(ggrs) = &self.ggrs {
            let (reports, last) = ggrs.desync_stats();
            return Some((0, reports, last));
        }
        self.netplay.as_ref().map(Netplay::sync_stats)
    }

    /// Last netplay transport/rollback error, if any.
    #[must_use]
    pub fn netplay_error(&self) -> Option<&str> {
        if let Some(ggrs) = &self.ggrs {
            return ggrs.last_error();
        }
        self.netplay.as_ref().and_then(Netplay::last_error)
    }

    fn poll_netplay(&mut self) -> (Option<DesyncInfo>, bool) {
        if let Some(ggrs) = self.ggrs.as_mut() {
            ggrs.poll();
            return (ggrs.take_desync(), false);
        }
        let Some(netplay) = self.netplay.as_mut() else {
            return (None, false);
        };
        let local = netplay.session.config().local_player;
        let mut desync = None;
        let mut resolved = false;
        netplay.pump_state();
        loop {
            match netplay.transport.recv() {
                Ok(Some(bytes)) => {
                    netplay.received += 1;
                    if let Some(ack) = StateAck::decode(&bytes) {
                        match netplay.handle_ack(self.core.as_mut(), ack) {
                            Ok(true) => resolved = true,
                            Ok(false) => {}
                            Err(err) => netplay.last_error = Some(err.to_string()),
                        }
                        continue;
                    }
                    if let Some(chunk) = StateChunk::decode(&bytes) {
                        let (frame, checksum) = (chunk.frame, chunk.checksum);
                        match netplay.reassembler.accept(chunk) {
                            Ok(Some(state)) => {
                                match netplay.accept_state(
                                    self.core.as_mut(),
                                    &state,
                                    frame,
                                    checksum,
                                    local,
                                ) {
                                    Ok(()) => resolved = true,
                                    Err(err) => netplay.last_error = Some(err),
                                }
                            }
                            Ok(None) => {}
                            Err(err) => netplay.last_error = Some(err),
                        }
                        continue;
                    }
                    if let Some(hash) = StateHash::decode(&bytes) {
                        if let Some(info) = netplay.monitor.record_remote(hash) {
                            netplay.desync = Some(info);
                            desync.get_or_insert(info);
                        }
                        continue;
                    }
                    match InputFrame::decode(&bytes) {
                        Some(frame) => {
                            match netplay.session.receive_remote(
                                self.core.as_mut(),
                                frame.player,
                                frame.frame,
                                frame.input,
                            ) {
                                Ok(true) => netplay.rollbacks += 1,
                                Ok(false) => {}
                                Err(err) => netplay.last_error = Some(err.to_string()),
                            }
                        }
                        None => netplay.last_error = Some("invalid netplay frame".into()),
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    netplay.last_error = Some(err.to_string());
                    break;
                }
            }
        }
        if let Some(info) = desync {
            // One side owns the repaired timeline; the lowest port sends its
            // snapshot and everyone else waits for it.
            if local == 0 {
                if netplay.state_sender.is_none() {
                    if let Err(err) = netplay.start_state_transfer(self.core.as_mut()) {
                        netplay.last_error = Some(err.to_string());
                    }
                }
            } else {
                netplay.awaiting_state = true;
            }
            netplay.desync = Some(info);
        }
        (desync, resolved)
    }

    /// Sets the gamepad state for one controller port.
    pub fn set_gamepad(&mut self, port: usize, state: InputState) {
        if let Some(slot) = self.gamepad.get_mut(port) {
            *slot = state;
        }
    }

    /// Sets the physical-port gamepad view for one SNES controller port.
    ///
    /// The app routes each physical port from its own input source here so the
    /// other port's Gamepad and Super Scope keep working when a single Super
    /// Multitap makes all four logical players follow its owning port.
    pub fn set_physical_gamepad(&mut self, port: usize, state: InputState) {
        if let Some(slot) = self.physical_gamepad.get_mut(port) {
            *slot = state;
        }
    }

    /// Selects which controller ports receive the host keyboard.
    pub fn set_keyboard_ports(&mut self, ports: [bool; 4]) {
        self.keyboard_ports = ports;
    }

    /// Sets the touch overlay state (merged into port 1).
    pub fn set_touch(&mut self, state: InputState) {
        self.touch = state;
    }

    /// Sets the output supersampling factor (`1..=3`).
    pub fn set_supersample(&mut self, factor: u32) {
        self.supersample = factor.clamp(1, 3);
    }

    /// Enables or disables a logical controller port. A disabled port reports
    /// no buttons and ignores keyboard, touch and gamepad input.
    pub fn set_port_enabled(&mut self, port: usize, enabled: bool) {
        if let Some(slot) = self.port_enabled.get_mut(port) {
            *slot = enabled;
        }
    }

    /// Enables or disables physical SNES controller port `port`.
    ///
    /// Unlike [`Self::set_port_enabled`], which gates the four logical
    /// players, this follows the physical port so a single Super Multitap's
    /// owner state does not stand in for the other port. Disabling a port
    /// releases held SNES Mouse or Super Scope host input.
    pub fn set_physical_port_enabled(&mut self, port: usize, enabled: bool) {
        let Some(slot) = self.physical_port_enabled.get_mut(port) else {
            return;
        };
        *slot = enabled;
        if enabled || !self.is_snes() {
            return;
        }
        if !matches!(
            self.snes_port_devices[port],
            SnesPortDevice::Mouse | SnesPortDevice::SuperScope
        ) {
            return;
        }
        self.snes_scope[port] = SuperScopeInput::default();
        if let Some(adapter) = self
            .core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
        {
            adapter.snes_reset_host_input(port);
        }
    }

    fn upload(&mut self, ctx: &egui::Context) {
        let video = self.core.video();
        let width = video.width as usize;
        let height = video.height as usize;
        if width == 0 || height == 0 {
            return;
        }
        let pixels: Vec<u8> = if video.stride == width * 4 {
            video.data.to_vec()
        } else {
            let mut packed = Vec::with_capacity(width * height * 4);
            for row in 0..height {
                let start = row * video.stride;
                packed.extend_from_slice(&video.data[start..start + width * 4]);
            }
            packed
        };
        let eye = self.core.stereo_eye();
        self.upload_packed(ctx, pixels, width, height, eye);
    }

    /// Uploads a copied core frame (used by run-ahead after its restore).
    fn upload_pixels(
        &mut self,
        ctx: &egui::Context,
        data: &[u8],
        width: usize,
        height: usize,
        stride: usize,
        eye: Option<StereoEye>,
    ) {
        if width == 0 || height == 0 {
            return;
        }
        let pixels = if stride == width * 4 {
            data.to_vec()
        } else {
            let mut packed = Vec::with_capacity(width * height * 4);
            for row in 0..height {
                let start = row * stride;
                packed.extend_from_slice(&data[start..start + width * 4]);
            }
            packed
        };
        self.upload_packed(ctx, pixels, width, height, eye);
    }

    /// Uploads an already packed (stride = width * 4) frame.
    fn upload_packed(
        &mut self,
        ctx: &egui::Context,
        pixels: Vec<u8>,
        width: usize,
        height: usize,
        eye: Option<StereoEye>,
    ) {
        if width == 0 || height == 0 {
            return;
        }
        let mut pixels = self.stereo.compose(pixels, width, height, eye);
        self.last_display = Some((pixels.clone(), width as u32, height as u32));
        let mut upload_width = width;
        let mut upload_height = height;
        // Output supersampling: duplicate each pixel 2x/3x and let the linear
        // texture downscale smooth the result at the final window size. The
        // PPU stays 256x240, so this is a presentation filter, not detail.
        if self.supersample > 1 {
            let factor = self.supersample as usize;
            let mut scaled = Vec::with_capacity(pixels.len() * factor * factor);
            for row in 0..height {
                for _ in 0..factor {
                    for column in 0..width {
                        let start = (row * width + column) * 4;
                        let texel = &pixels[start..start + 4];
                        for _ in 0..factor {
                            scaled.extend_from_slice(texel);
                        }
                    }
                }
            }
            pixels = scaled;
            upload_width *= factor;
            upload_height *= factor;
        }
        let image =
            egui::ColorImage::from_rgba_unmultiplied([upload_width, upload_height], &pixels);
        match &mut self.texture {
            Some(texture) => texture.set(image, self.texture_options),
            None => {
                self.texture = Some(ctx.load_texture("nes-frame", image, self.texture_options));
            }
        }
    }

    /// Texture for the viewport, if a frame has been produced.
    #[must_use]
    pub fn texture(&self) -> Option<&egui::TextureHandle> {
        self.texture.as_ref()
    }

    /// Current output resolution.
    #[must_use]
    pub fn resolution(&self) -> (u32, u32) {
        let video = self.core.video();
        (video.width, video.height)
    }

    /// Copies the current frame as tightly packed RGBA (for GPU upload).
    #[must_use]
    pub fn frame_rgba(&self) -> Option<(Vec<u8>, u32, u32)> {
        if let Some((pixels, width, height)) = &self.last_display {
            return Some((pixels.clone(), *width, *height));
        }
        let video = self.core.video();
        let width = video.width as usize;
        let height = video.height as usize;
        if width == 0 || height == 0 {
            return None;
        }
        let pixels = if video.stride == width * 4 {
            video.data.to_vec()
        } else {
            let mut packed = Vec::with_capacity(width * height * 4);
            for row in 0..height {
                let start = row * video.stride;
                packed.extend_from_slice(&video.data[start..start + width * 4]);
            }
            packed
        };
        Some((pixels, video.width, video.height))
    }

    /// Core name/version for the status bar.
    #[must_use]
    pub fn core_label(&self) -> String {
        let info = self.core.info();
        format!("{} {}", info.name, info.version)
    }

    /// Attaches a device to a controller port.
    /// Aims the Zapper and reports its trigger.
    pub fn set_zapper(&mut self, port: usize, x: u8, y: u8, trigger: bool) {
        self.core.set_zapper(port, x, y, trigger);
    }

    /// Sets both controller ports' devices (Four Score replaces both).
    pub fn set_port_devices(&mut self, port1: PortDevice, port2: PortDevice) {
        self.core.set_port_device(0, port1);
        self.core.set_port_device(1, port2);
    }

    /// Sets an Arkanoid paddle's knob and fire button.
    pub fn set_paddle(&mut self, port: usize, position: u8, fire: bool) {
        self.core.set_paddle(port, position, fire);
    }

    /// Adds NES mouse motion (right/up positive) and the two buttons.
    pub fn set_mouse(&mut self, port: usize, dx: i32, dy: i32, left: bool, right: bool) {
        self.core.set_mouse(port, dx, dy, left, right);
    }

    /// Selects the device attached to each physical SNES controller port.
    ///
    /// Switching a port resets that device's host-held input to neutral so a
    /// later switch starts clean; repeating the current selection is a no-op.
    /// While netplay is active only standard gamepads are accepted: peripheral
    /// reports do not travel through the rollback input stream, so a switch
    /// to one is refused and reported to the user.
    pub fn set_snes_port_devices(&mut self, port1: SnesPortDevice, port2: SnesPortDevice) {
        let mut next = [port1, port2];
        if next == self.snes_port_devices {
            // The app pushes the configured devices every frame; an unchanged
            // layout is a quiet no-op even while a movie or netplay is active.
            return;
        }
        if self.movie_record.is_some() || self.movie_playback.is_some() {
            self.message = if self.movie_record.is_some() {
                "SNES devices cannot change while a movie is recording".to_string()
            } else {
                "SNES devices cannot change while a movie is playing".to_string()
            };
            return;
        }
        if self.netplay_active() {
            for device in &mut next {
                if *device != SnesPortDevice::Gamepad {
                    self.message = "Netplay only supports SNES gamepads; peripheral switch ignored"
                        .to_string();
                    *device = SnesPortDevice::Gamepad;
                }
            }
        }
        self.push_snes_devices(next, false);
    }

    /// Pushes `devices` into the core and updates the cache.
    ///
    /// With `force` every port is reapplied even when the cache already
    /// matches; a user-initiated state load needs that because the snapshot
    /// restored an older device. Each push also releases the port's held
    /// host input so a pending mouse displacement or Super Scope state from
    /// the previous device cannot leak into the new one. The cached mouse
    /// sensitivity is only pushed on an actual device change, comparing the
    /// requested device with the device restored in the core as well as the
    /// cache; a forced reapply whose restored device is already Mouse keeps
    /// the sensitivity the snapshot restored.
    fn push_snes_devices(&mut self, devices: [SnesPortDevice; 2], force: bool) {
        let mut changed = false;
        let netplay_active = self.netplay_active();
        for (port, device) in devices.into_iter().enumerate() {
            let device_changed = self.snes_port_devices[port] != device;
            if !force && !device_changed {
                continue;
            }
            changed = true;
            self.snes_port_devices[port] = device;
            self.snes_scope[port] = SuperScopeInput::default();
            // Replayed history belongs to the previous device layout.
            self.rewind.clear();
            let sensitivity = self.snes_mouse_sensitivity[port];
            if let Some(adapter) = self
                .core
                .as_any_mut()
                .downcast_mut::<crate::snes::SnesAdapter>()
            {
                let core_device_changed = adapter.snes_port_device(port) != device;
                adapter.snes_set_port_device(port, device);
                for slot in 0..4 {
                    adapter.snes_set_multitap_joypad(port, slot, 0);
                }
                adapter.snes_set_mouse(port, 0, 0, false, false);
                adapter.snes_set_super_scope(port, SuperScopeInput::default());
                if (device_changed || core_device_changed) && !netplay_active {
                    adapter.snes_set_mouse_sensitivity(port, sensitivity);
                }
                adapter.snes_reset_host_input(port);
            }
        }
        if changed {
            // A switch while paused must take effect immediately: refresh
            // rewind eligibility and drop history from the old layout.
            self.update_rewind_enabled();
        }
    }

    /// Sets one Super Multitap internal gamepad on the active SNES device.
    #[cfg(test)]
    pub fn set_snes_multitap_joypad(&mut self, port: usize, slot: usize, buttons: u16) {
        if self.snes_port_devices.get(port).copied() != Some(SnesPortDevice::SuperMultitap) {
            return;
        }
        if let Some(adapter) = self
            .core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
        {
            adapter.snes_set_multitap_joypad(port, slot, buttons);
        }
    }

    /// Adds SNES Mouse motion (`dx` right, `dy` down) and buttons on the
    /// active SNES device.
    pub fn set_snes_mouse(&mut self, port: usize, dx: i32, dy: i32, left: bool, right: bool) {
        if self.snes_port_devices.get(port).copied() != Some(SnesPortDevice::Mouse) {
            return;
        }
        if let Some(adapter) = self
            .core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
        {
            adapter.snes_set_mouse(port, dx, dy, left, right);
        }
    }

    /// Selects the SNES Mouse sensitivity for physical port `port`.
    ///
    /// Only changes are forwarded, so a game cycling sensitivity through the
    /// latch is not overwritten every frame. While netplay is active the
    /// preference is cached locally and only written to the core when the
    /// session stops, keeping local Mouse settings out of shared state.
    pub fn set_snes_mouse_sensitivity(&mut self, port: usize, sensitivity: SnesMouseSensitivity) {
        if self.snes_mouse_sensitivity.get(port).copied() == Some(sensitivity) {
            return;
        }
        let Some(slot) = self.snes_mouse_sensitivity.get_mut(port) else {
            return;
        };
        *slot = sensitivity;
        if !self.netplay_active() {
            self.apply_snes_mouse_sensitivity(port);
        }
    }

    /// Writes the cached SNES Mouse sensitivity for physical port `port` into
    /// the core.
    fn apply_snes_mouse_sensitivity(&mut self, port: usize) {
        let Some(&sensitivity) = self.snes_mouse_sensitivity.get(port) else {
            return;
        };
        if let Some(adapter) = self
            .core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
        {
            adapter.snes_set_mouse_sensitivity(port, sensitivity);
        }
    }

    /// Reports the Super Scope crosshair and buttons on the active SNES
    /// device.
    ///
    /// Pause and turbo are overlaid from the logical Start/Select inputs in
    /// the player loop; callers pass them as `false` here.
    pub fn set_snes_super_scope(&mut self, port: usize, input: SuperScopeInput) {
        if self.snes_port_devices.get(port).copied() != Some(SnesPortDevice::SuperScope) {
            return;
        }
        self.snes_scope[port] = input;
        if let Some(adapter) = self
            .core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
        {
            adapter.snes_set_super_scope(port, input);
        }
    }

    /// Sets the pressed Power Pad buttons (bit `i` = button `i + 1`).
    pub fn set_power_pad(&mut self, port: usize, buttons: u16) {
        self.core.set_power_pad(port, buttons);
    }

    /// Replaces the Family BASIC keyboard matrix.
    pub fn set_family_keyboard(&mut self, keys: [u8; 9]) {
        self.core.set_family_keyboard(keys);
    }

    /// Replaces the Subor keyboard matrix.
    pub fn set_subor_keyboard(&mut self, rows: [u8; 13]) {
        self.core.set_subor_keyboard(rows);
    }

    /// Changes the display palette and rebuilds the cached colours.
    pub fn set_palette(&mut self, palette: Palette) {
        self.core.set_palette(palette);
    }

    /// Sets the display texture filtering (nearest vs smooth).
    pub fn set_texture_options(&mut self, options: egui::TextureOptions) {
        self.texture_options = options;
    }

    /// Applies a video filter live.
    pub fn set_filter(&mut self, filter: VideoFilter) {
        self.core.set_video_filter(filter);
    }

    /// Selects a playback speed preset (25/50/100/150/200/300%).
    pub fn set_speed(&mut self, percent: u32) {
        self.speed_percent = match percent {
            25 | 50 | 100 | 150 | 200 | 300 => percent,
            _ => 100,
        };
        self.pacer.reset();
    }

    /// Sets extra run-ahead frames (0 = off, clamped to 0-4).
    pub fn set_run_ahead(&mut self, frames: u32) {
        self.run_ahead = frames.min(4);
    }

    /// Holds or releases fast-forward.
    pub fn set_fast_forward(&mut self, fast: bool) {
        if self.fast_forward != fast {
            self.fast_forward = fast;
            self.pacer.reset();
        }
    }

    /// Whether the hold-to-fast-forward key is down.
    #[must_use]
    pub const fn fast_forward(&self) -> bool {
        self.fast_forward
    }

    /// Current speed preset.
    #[must_use]
    pub const fn speed_percent(&self) -> u32 {
        self.speed_percent
    }

    /// Runs exactly one frame while paused and refreshes the texture.
    pub fn advance_frame(&mut self, ctx: &egui::Context) {
        self.apply_input(ctx);
        self.update_rewind_enabled();
        if !self.consume_movie_input() {
            return;
        }
        if self.rewind_enabled && !self.peripheral_active() {
            self.rewind.push_input(self.frames + 1, self.last_input);
        }
        if let Some(record) = &mut self.movie_record {
            record.push(self.last_input.map(unko_core::InputState::bits));
        }
        if let Err(err) = self.core.run_frame() {
            self.message = err.to_string();
            return;
        }
        self.frames += 1;
        if self.rewind_enabled
            && !self.peripheral_active()
            && self.frames.is_multiple_of(self.rewind.interval)
        {
            self.push_rewind_keyframe();
        }
        self.upload(ctx);
        self.paused = true;
        self.pacer.reset();
        self.next_repaint = Duration::from_millis(250);
    }

    /// Applies a sample rate live.
    pub fn set_sample_rate(&mut self, rate: f32) {
        self.sample_rate = rate;
        self.core.set_sample_rate(rate);
    }

    /// Whether the loaded image is a Vs. System cabinet board.
    pub fn is_vs_system(&self) -> bool {
        self.core.is_vs_system()
    }

    /// Frames per second of the loaded machine, for GGRS time sync.
    pub fn frame_rate(&self) -> f64 {
        self.core.frame_rate()
    }

    /// Sets Vs. System service/DIP/primary input.
    pub fn set_vs_input(&mut self, service: bool, dips: u8, primary: bool) {
        self.core.set_vs_input(service, dips, primary);
    }

    /// Inserts a Vs. System coin into slot 0 or 1.
    pub fn insert_vs_coin(&mut self, slot: usize) {
        self.core.insert_vs_coin(slot);
    }

    /// Sends a Miracle Piano note toward the NES software (`on` = Note On).
    pub fn set_piano_note(&mut self, note: u8, on: bool) {
        self.core.set_piano_note(note, if on { 0x50 } else { 0 });
    }

    /// Reports the Famicom microphone state (`$4016` bit 2).
    pub fn set_microphone(&mut self, pressed: bool) {
        self.core.set_microphone(pressed);
        self.core.set_bandai_microphone(pressed);
    }

    /// Effective mapper number (per-game override or header).
    #[must_use]
    pub const fn mapper(&self) -> u16 {
        self.mapper
    }

    /// Replaces the active cheat overlay.
    pub fn set_cheats(&mut self, cheats: &[Cheat]) {
        self.core.set_cheats(cheats);
    }

    /// Loads a Datach barcode (mapper 157); returns false for other boards.
    pub fn set_datach_barcode(&mut self, code: &str) -> bool {
        self.core.set_datach_barcode(code)
    }

    /// Supplies the 64-entry table used by the custom palette.
    pub fn set_palette_table(&mut self, table: [[u8; 3]; 64]) {
        self.core.set_palette_table(table);
    }

    /// Applies the resampler quality live.
    pub fn set_audio_quality(&mut self, quality: AudioQuality) {
        self.core.set_audio_quality(quality);
    }

    /// Applies the analog output filter model live.
    pub fn set_audio_filters(&mut self, filters: AudioFilterModel) {
        self.core.set_audio_filters(filters);
    }

    /// Applies the per-channel mixer gains live.
    pub fn set_channel_gains(&mut self, gains: [f32; 6]) {
        self.core.set_channel_gains(gains);
    }

    /// Selects which audio sources reach the mixer.
    pub fn set_audio_source(&mut self, source: AudioSource) {
        self.core.set_audio_source(source);
    }

    /// Selects the RAM fill used by the next soft reset.
    pub fn set_ram_clear(&mut self, mode: RamClear) {
        self.core.set_ram_clear(mode);
    }

    /// Selects the PPU register behaviour on a soft reset.
    pub fn set_ppu_reset_behavior(&mut self, behavior: PpuResetBehavior) {
        self.core.set_ppu_reset_behavior(behavior);
    }

    /// Pauses/resumes.
    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.pacer.reset();
        self.next_repaint = if self.paused {
            Duration::from_millis(250)
        } else {
            Duration::ZERO
        };
    }

    /// Hard reset.
    pub fn reset(&mut self) {
        if let Err(err) = self.core.reset() {
            self.message = err.to_string();
        }
        self.frames = 0;
        self.rewind.clear();
        self.push_rewind_keyframe();
    }

    /// Slot store for this game.
    #[must_use]
    fn slots(&self) -> SlotStore {
        SlotStore::new(&self.save_dir, &self.stem, &self.core_id)
    }

    /// Current information for every frontend slot.
    #[must_use]
    pub fn slot_infos(&self) -> Vec<SlotInfo> {
        self.slots().list()
    }

    /// Saves a state into `slot`, preserving an existing custom name.
    ///
    /// Returns `true` only when the state was persisted.
    pub fn save_state(&mut self, slot: u8) -> bool {
        let store = self.slots();
        let lock = match RecoveryLock::acquire_writer(&store.state_path(slot)) {
            Ok(lock) => lock,
            Err(err) => {
                self.message = err;
                return false;
            }
        };
        self.save_state_with_lock(slot, &store, lock.as_ref())
    }

    /// Saves the current state into `slot` while the caller already holds the
    /// writer lock (if one could be acquired), returning whether the state was
    /// saved and any structured sidecar warning for the caller.
    fn save_state_with_lock_detailed(
        &mut self,
        slot: u8,
        store: &SlotStore,
        _held: Option<&RecoveryLock>,
    ) -> (bool, Option<String>) {
        if let Err(err) = store.reconcile_cleanup_marker(slot) {
            self.message = format!("slot {slot} cleanup reconciliation: {err}");
            return (false, None);
        }
        let mut state = Vec::new();
        match self.core.save_state(&mut state) {
            Ok(()) => {
                let path = store.state_path(slot);
                match write_slot_state(&path, &state) {
                    Ok(()) => {
                        let thumb = self.thumbnail_bytes();
                        let thumb_error = write_slot_sidecar(&store.thumb_path(slot), &thumb).err();
                        let mut meta = store.read_meta(slot);
                        meta.frame = self.frames;
                        meta.saved_unix = now_unix();
                        let meta_error = store.write_meta(slot, &meta).err();
                        self.slot = slot;
                        let sidecar_error = match (thumb_error, meta_error) {
                            (Some(thumb), Some(meta)) => {
                                Some(format!("thumbnail: {thumb}; metadata: {meta}"))
                            }
                            (Some(thumb), None) => Some(format!("thumbnail: {thumb}")),
                            (None, Some(meta)) => Some(format!("metadata: {meta}")),
                            (None, None) => None,
                        };
                        let sidecar_warning = sidecar_error.map(|error| {
                            format!(
                                "sidecar update failed: {error} (thumbnail/metadata may be stale or corrupted)"
                            )
                        });
                        self.message = match sidecar_warning.as_deref() {
                            Some(warning) => {
                                format!("Saved state slot {slot} ({}); {warning}", meta.name)
                            }
                            None => format!("Saved state slot {slot} ({})", meta.name),
                        };
                        (true, sidecar_warning)
                    }
                    Err(SlotWriteError::Conflict) => {
                        self.message = format!(
                            "slot {slot} holds an older-format state; choose another slot or move it aside"
                        );
                        (false, None)
                    }
                    Err(SlotWriteError::Io(err)) => {
                        self.message = format!("state write: {err}");
                        (false, None)
                    }
                }
            }
            Err(err) => {
                self.message = err.to_string();
                (false, None)
            }
        }
    }

    /// Saves the current state into `slot` while the caller already holds the
    /// writer lock (if one could be acquired).
    fn save_state_with_lock(
        &mut self,
        slot: u8,
        store: &SlotStore,
        held: Option<&RecoveryLock>,
    ) -> bool {
        self.save_state_with_lock_detailed(slot, store, held).0
    }

    /// Saves a state into `slot` with a new name, returning save success.
    ///
    /// Holds one writer lock across saving the state and renaming the slot so
    /// a concurrent writer cannot make the rename fail after the save.
    pub fn save_state_named(&mut self, slot: u8, name: &str) -> bool {
        let store = self.slots();
        let lock = match RecoveryLock::acquire_writer(&store.state_path(slot)) {
            Ok(lock) => lock,
            Err(err) => {
                self.message = err;
                return false;
            }
        };
        let (saved, sidecar_warning) =
            self.save_state_with_lock_detailed(slot, &store, lock.as_ref());
        if saved {
            self.rename_slot_with_lock_and_warning(slot, name, &store, sidecar_warning.as_deref());
            true
        } else {
            false
        }
    }

    /// Saves the current state into the first free slot without overwriting
    /// any existing (same-format or legacy) slot file.
    #[allow(dead_code)] // kept as the boolean API; recovery uses the outcome variant
    pub fn save_state_new_slot(&mut self) -> bool {
        matches!(self.save_state_new_slot_outcome(), NewSlotOutcome::Saved(_))
    }

    /// Like [`Player::save_state_new_slot`], but reports whether there was no
    /// empty slot at all or an empty slot existed whose write failed.
    pub(crate) fn save_state_new_slot_outcome(&mut self) -> NewSlotOutcome {
        let mut state = Vec::new();
        if let Err(err) = self.core.save_state(&mut state) {
            self.message = err.to_string();
            return NewSlotOutcome::WriteFailed;
        }
        let store = self.slots();
        let mut last_error: Option<String> = None;
        for slot in 0..SLOT_COUNT {
            let path = store.state_path(slot);
            let occupied =
                path.exists() || store.thumb_path(slot).exists() || store.meta_path(slot).exists();
            if occupied {
                continue;
            }
            // Hold the candidate slot's writer lock while creating the file so
            // a concurrent clear/delete cannot remove it between create and
            // reporting the slot as saved. An uncreatable lock path still
            // permits the save (Ok(None)). Contention is retried for a bounded
            // period so a short metadata-only operation such as prune can
            // release the lock; persistent contention or an inaccessible lock
            // fails this slot and lets the loop try another empty candidate.
            let _lock = match RecoveryLock::acquire_writer_wait(&path, NEW_SLOT_WRITER_LOCK_TIMEOUT)
            {
                Ok(lock) => lock,
                Err(err) => {
                    last_error = Some(err);
                    continue;
                }
            };
            let occupied =
                path.exists() || store.thumb_path(slot).exists() || store.meta_path(slot).exists();
            if occupied {
                continue;
            }
            if let Err(err) = store.reconcile_cleanup_marker(slot) {
                last_error = Some(format!("slot {slot} cleanup reconciliation: {err}"));
                continue;
            }
            match create_new_slot_state(&path, &state) {
                Ok(()) => {
                    // Exit recovery suppresses sidecars so a later slot owner
                    // cannot inherit metadata describing our checkpoint.
                    self.slot = slot;
                    self.message = format!("Saved state slot {slot}");
                    return NewSlotOutcome::Saved(slot);
                }
                Err(CreateSlotError::Taken) => continue,
                Err(CreateSlotError::Io(err)) => last_error = Some(err.to_string()),
            }
        }
        match last_error {
            Some(err) => {
                self.message = format!("state write: {err}");
                NewSlotOutcome::WriteFailed
            }
            None => {
                self.message = "No empty state slot; state not saved".into();
                NewSlotOutcome::NoEmptySlot
            }
        }
    }

    /// Saves the exit checkpoint into the active slot by creating exclusive
    /// backup copies of a readable legacy active state and its sidecars.
    ///
    /// This is an exit-only fallback used after [`Player::save_state_new_slot`]
    /// fails. Returns `false` without overwriting anything unless the active
    /// slot holds a readable legacy Unko state whose magic differs from the
    /// current serialized state.
    pub fn save_exit_checkpoint_evicting_legacy_active_slot(&mut self) -> bool {
        self.save_exit_checkpoint_evicting_legacy_active_slot_with(&|_| {})
    }

    fn save_exit_checkpoint_evicting_legacy_active_slot_with(
        &mut self,
        before_publish: &dyn Fn(&Path),
    ) -> bool {
        self.save_exit_checkpoint_evicting_legacy_active_slot_with_hooks(&|_| {}, before_publish)
    }

    fn save_exit_checkpoint_evicting_legacy_active_slot_with_hooks(
        &mut self,
        before_sidecar_cleanup: &dyn Fn(&Path),
        before_publish: &dyn Fn(&Path),
    ) -> bool {
        self.save_exit_checkpoint_evicting_legacy_active_slot_with_hooks_and_backup(
            before_sidecar_cleanup,
            before_publish,
            &copy_new_backup,
        )
    }

    fn save_exit_checkpoint_evicting_legacy_active_slot_with_hooks_and_backup(
        &mut self,
        before_sidecar_cleanup: &dyn Fn(&Path),
        before_publish: &dyn Fn(&Path),
        backup_fn: &dyn Fn(&Path, &Path, u64) -> Result<(), BackupCopyError>,
    ) -> bool {
        self.save_exit_checkpoint_evicting_legacy_active_slot_with_hooks_and_backup_and_support(
            before_sidecar_cleanup,
            before_publish,
            backup_fn,
            sync_parent_dir_supported(),
            None,
        )
    }

    fn save_exit_checkpoint_evicting_legacy_active_slot_with_hooks_and_backup_and_support(
        &mut self,
        before_sidecar_cleanup: &dyn Fn(&Path),
        before_publish: &dyn Fn(&Path),
        backup_fn: &dyn Fn(&Path, &Path, u64) -> Result<(), BackupCopyError>,
        dir_sync_supported: bool,
        stage_dir_hook: Option<&dyn Fn(&Path)>,
    ) -> bool {
        if self.fds_disk.is_some() {
            self.message = format!(
                "slot {} legacy state kept: FDS checkpoint validity depends on the shared disk image, which another session can change",
                self.slot
            );
            return false;
        }
        let mut state = Vec::new();
        if let Err(err) = self.core.save_state(&mut state) {
            self.message = err.to_string();
            return false;
        }
        let Some(new_magic) = unko_magic(&state) else {
            self.message = "Save state has no Unko format magic".into();
            return false;
        };
        let store = self.slots();
        // Legacy takeover requires every slot to stay occupied until the new
        // checkpoint is published. Acquire all slot writer locks in a fixed
        // order so a concurrent delete or slot fill cannot race the capacity
        // decision, and re-check capacity under those locks.
        let mut _slot_locks = Vec::with_capacity(usize::from(SLOT_COUNT));
        for slot in 0..SLOT_COUNT {
            match RecoveryLock::acquire(&store.state_path(slot)) {
                Ok(lock) => _slot_locks.push(lock),
                Err(err) => {
                    self.message = format!("slot {} legacy state kept: {err}", self.slot);
                    return false;
                }
            }
        }
        for slot in 0..SLOT_COUNT {
            let path = store.state_path(slot);
            let occupied =
                path.exists() || store.thumb_path(slot).exists() || store.meta_path(slot).exists();
            if !occupied {
                self.message = format!(
                    "slot {} legacy state kept: another slot is available",
                    self.slot
                );
                return false;
            }
        }
        let state_path = store.state_path(self.slot);
        // Refuse a symlink or non-regular active state before creating any
        // temp/backup files: a symlink's marker identity would be its target
        // basename, while publication replaces the link itself with a regular
        // file at the slot path, stranding legacy sidecars under a marker that
        // can no longer be found.
        match fs::symlink_metadata(&state_path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                self.message = format!(
                    "slot {} legacy state kept: existing state is a symlink",
                    self.slot
                );
                return false;
            }
            Ok(metadata) if !metadata.file_type().is_file() => {
                self.message = format!(
                    "slot {} legacy state kept: existing state is not a regular file",
                    self.slot
                );
                return false;
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                self.message = format!("slot {} legacy state check: {err}", self.slot);
                return false;
            }
        }
        let (header, mut original_identity) = match read_unko_state(&state_path) {
            Ok(read) => read,
            Err(LegacyStateReadError::NotWritable) => {
                self.message = format!("slot {} legacy state is not writable", self.slot);
                return false;
            }
            Err(LegacyStateReadError::Unreadable) => {
                self.message = format!("slot {} does not hold a readable legacy state", self.slot);
                return false;
            }
            Err(LegacyStateReadError::Incomplete) => {
                self.message = format!(
                    "slot {} legacy state kept: existing state belongs to a different cartridge",
                    self.slot
                );
                return false;
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Err(LegacyStateReadError::AccessAclUnreadable) => {
                self.message = format!(
                    "slot {} legacy state access ACL could not be read",
                    self.slot
                );
                return false;
            }
            #[cfg(windows)]
            Err(LegacyStateReadError::DaclUnreadable) => {
                self.message = format!(
                    "slot {} legacy state owner or DACL could not be read",
                    self.slot
                );
                return false;
            }
        };
        if &header[..8] == new_magic {
            self.message = format!("slot {} already holds the current state format", self.slot);
            return false;
        }
        // UNKOST24/25 checkpoints embed the cartridge fingerprint at bytes
        // 8..16. Refuse to displace a legacy checkpoint for another cartridge
        // before creating temp files or backups.
        if state.len() < 16 || header[8..16] != state[8..16] {
            self.message = format!(
                "slot {} legacy state kept: existing state belongs to a different cartridge",
                self.slot
            );
            return false;
        }
        let temp_path =
            match create_exit_temp_state(&state_path, &state, &original_identity, stage_dir_hook) {
                Ok(path) => path,
                Err(err) => {
                    self.message = err;
                    return false;
                }
            };

        let mut sidecars: Vec<(PathBuf, EntryIdentity)> = Vec::new();
        for sidecar in [store.thumb_path(self.slot), store.meta_path(self.slot)] {
            match fs::symlink_metadata(&sidecar) {
                // Refuse a symlink or other non-regular legacy sidecar before
                // any backup or marker is created: capturing it would follow
                // the link to a target outside the slot sidecar namespace and
                // back up that target to EOF under all slot writer locks.
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    remove_exit_temp(&temp_path);
                    self.message = format!(
                        "slot {} legacy state kept: legacy sidecar is a symlink: {}",
                        self.slot,
                        sidecar.display()
                    );
                    return false;
                }
                Ok(metadata) if !metadata.file_type().is_file() => {
                    remove_exit_temp(&temp_path);
                    self.message = format!(
                        "slot {} legacy state kept: legacy sidecar is not a regular file: {}",
                        self.slot,
                        sidecar.display()
                    );
                    return false;
                }
                Ok(metadata) => {
                    // Bound the legacy sidecar fingerprint read before any
                    // backup or marker is created: an oversized or sparse
                    // sidecar must fail here while the legacy state and
                    // sidecars are still intact, not while the marker
                    // fingerprints it under all slot writer locks.
                    if metadata.len() > SIDECAR_FINGERPRINT_MAX_BYTES {
                        remove_exit_temp(&temp_path);
                        self.message = format!(
                            "slot {} legacy state kept: legacy sidecar too large ({} bytes exceeds the {}-byte fingerprint limit): {}",
                            self.slot,
                            metadata.len(),
                            SIDECAR_FINGERPRINT_MAX_BYTES,
                            sidecar.display()
                        );
                        return false;
                    }
                    match capture_entry(&sidecar) {
                        Ok(identity) => sidecars.push((sidecar, identity)),
                        Err(err) => {
                            remove_exit_temp(&temp_path);
                            self.message = format!("legacy state backup check: {err}");
                            return false;
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    remove_exit_temp(&temp_path);
                    self.message = format!("legacy state backup check: {err}");
                    return false;
                }
            }
        }

        let mut sources = vec![(state_path.clone(), original_identity.len)];
        sources.extend(
            sidecars
                .iter()
                .map(|(path, identity)| (path.clone(), identity.len)),
        );
        let backups = match create_backup_group(&sources, backup_fn) {
            Ok(backups) => backups,
            Err(BackupCopyError::Io(err)) => {
                remove_exit_temp(&temp_path);
                self.message = format!("legacy state backup: {err}");
                return false;
            }
            Err(BackupCopyError::Collision) => {
                unreachable!("create_backup_group retries collisions with a new suffix")
            }
        };

        // Hard-link backups bump the legacy inodes' link counts, and therefore
        // their ctime. Adopt that own ctime change only when every other
        // captured field still matches, so a concurrent permission, ACL,
        // ownership or content change still aborts before publication.
        if !original_identity.refresh_ctime_after_backup(&state_path) {
            remove_exit_temp(&temp_path);
            self.message = format!(
                "slot {} changed before publish; kept current file, legacy backup {}; staged checkpoint removed",
                self.slot,
                backups[0].display()
            );
            return false;
        }
        for (sidecar, identity) in &mut sidecars {
            if !identity.refresh_ctime_after_backup(sidecar) {
                remove_exit_temp(&temp_path);
                self.message = format!(
                    "legacy sidecar changed before cleanup: {}; backup preserved at {}; staged checkpoint removed",
                    sidecar.display(),
                    backups[0].display()
                );
                return false;
            }
        }

        if let Err(err) = sync_parent_dir(&state_path) {
            remove_exit_temp(&temp_path);
            self.message = format!(
                "legacy state backup sync: {err}; backup preserved at {}",
                backups[0].display()
            );
            return false;
        }

        before_sidecar_cleanup(&state_path);

        // Verify the captured sidecar identities before publishing: a changed
        // sidecar aborts the takeover while the legacy state and sidecars are
        // still intact.
        for (sidecar, identity) in &sidecars {
            if !identity.matches_path(sidecar) {
                remove_exit_temp(&temp_path);
                self.message = format!(
                    "legacy sidecar changed before cleanup: {}; backup preserved at {}; staged checkpoint removed",
                    sidecar.display(),
                    backups[0].display()
                );
                return false;
            }
        }

        // Record a pending sidecar-cleanup marker before publishing. If the
        // process stops after the publish and before sidecar cleanup, the next
        // start matches this magic against the live state and removes the
        // legacy sidecars.
        let primary_marker_path = store.cleanup_marker_path(self.slot);
        let mut marker_path = match store.write_cleanup_marker_path(self.slot, new_magic, &state) {
            Ok(path) => path,
            Err(err) => {
                remove_exit_temp(&temp_path);
                self.message = format!(
                    "legacy cleanup marker: {err}; backup preserved at {}",
                    backups[0].display()
                );
                return false;
            }
        };
        if let Err(err) = sync_parent_dir(&state_path) {
            let _ = store.retire_cleanup_marker_durable(self.slot, &marker_path);
            remove_exit_temp(&temp_path);
            self.message = format!(
                "legacy cleanup marker sync: {err}; backup preserved at {}",
                backups[0].display()
            );
            return false;
        }

        before_publish(&state_path);
        match publish_exit_checkpoint(&temp_path, &state_path, &original_identity) {
            Ok(()) => {
                // Leaving the now-empty owner-only staging directory behind
                // would be harmless, so removal is best-effort and never
                // turns a successful publish into a failure.
                remove_exit_temp_stage_dir(&temp_path);
                // On a case-insensitive filesystem (notably Windows) the
                // publish rename can change the stored canonical casing of the
                // live slot basename. Recompute the marker path and move the
                // marker to its post-publish name without overwriting anything
                // so lookup and later reconciliation still find it.
                let post_publish_marker_path = store.cleanup_marker_path(self.slot);
                let mut marker_diagnostic: Option<String> = None;
                // An alternate marker was installed because the primary path is
                // blocked by an unremovable untrusted entry; keep it at its
                // stable alternate candidate path instead of retargeting onto
                // that blocked primary path.
                if marker_path == primary_marker_path && post_publish_marker_path != marker_path {
                    match retarget_cleanup_marker(
                        &marker_path,
                        &post_publish_marker_path,
                        &state_path,
                    ) {
                        Ok(true) => {
                            marker_path = post_publish_marker_path;
                            if let Err(err) = sync_parent_dir(&state_path) {
                                marker_diagnostic =
                                    Some(format!("cleanup marker retarget directory sync: {err}"));
                            }
                        }
                        Ok(false) => {}
                        Err(err) => {
                            marker_diagnostic = Some(format!("cleanup marker retarget: {err}"));
                        }
                    }
                }
                // The new checkpoint is live, but sidecars and marker must
                // remain until the publish rename is durable. If the publish
                // directory sync fails, keep both so power loss cannot restore
                // the legacy state without its sidecars, and report the
                // diagnostic with the preserved backup.
                if let Err(err) = sync_parent_dir(&state_path) {
                    self.message = format!(
                        "Saved exit state slot {}; state publish directory sync: {err}; backup preserved at {}",
                        self.slot,
                        backups[0].display()
                    );
                    return true;
                }
                let mut diagnostics: Vec<String> = Vec::new();
                if let Some(diagnostic) = marker_diagnostic {
                    diagnostics.push(diagnostic);
                }
                if !dir_sync_supported {
                    // Without directory fsync the post-rename gate cannot
                    // confirm durability of sidecar/marker removals, so keep
                    // both: the marker continues to hide the matching legacy
                    // sidecars and a later start can reconcile them.
                    diagnostics.push(
                        "legacy sidecar cleanup deferred: directory sync unsupported on this platform"
                            .to_string(),
                    );
                } else {
                    let mut sidecar_cleanup_failed = false;
                    let mut directory_changed = false;
                    for (sidecar, identity) in &sidecars {
                        if !identity.matches_path(sidecar) {
                            diagnostics.push(format!(
                                "legacy sidecar changed before cleanup: {}",
                                sidecar.display()
                            ));
                            continue;
                        }
                        match fs::remove_file(sidecar) {
                            Ok(()) => directory_changed = true,
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                            Err(err) => {
                                sidecar_cleanup_failed = true;
                                diagnostics.push(format!(
                                    "legacy sidecar removal: {err}; {}",
                                    sidecar.display()
                                ));
                            }
                        }
                    }
                    if directory_changed {
                        if let Err(err) = sync_parent_dir(&state_path) {
                            diagnostics.push(format!("sidecar cleanup directory sync: {err}"));
                            // Keep the marker so a later reconciliation can
                            // retry if the sidecar removals were not durable.
                            sidecar_cleanup_failed = true;
                        }
                    }
                    if !sidecar_cleanup_failed {
                        // Retire the marker through the durable tombstone
                        // protocol so a failed directory sync leaves a
                        // tombstone that blocks fresh sidecar writes until
                        // the retirement is durable. Publication has already
                        // succeeded, so keep the success result and report a
                        // retirement failure as a diagnostic.
                        if let Err(err) =
                            store.retire_cleanup_marker_durable(self.slot, &marker_path)
                        {
                            diagnostics.push(format!(
                                "legacy cleanup marker removal: {err}; {}",
                                marker_path.display()
                            ));
                        }
                    }
                }
                if diagnostics.is_empty() {
                    self.message = format!(
                        "Saved exit state slot {}; legacy slot backed up to {}",
                        self.slot,
                        backups[0].display()
                    );
                } else {
                    self.message = format!(
                        "Saved exit state slot {}; {}; backup preserved at {}",
                        self.slot,
                        diagnostics.join("; "),
                        backups[0].display()
                    );
                }
                true
            }
            Err(PublishExitError::Occupied) => {
                remove_exit_temp(&temp_path);
                let marker_error =
                    remove_cleanup_marker_best_effort(&store, self.slot, &marker_path);
                self.message = format!(
                    "slot {} changed before publish; kept current file, legacy backup {}; staged checkpoint removed{}",
                    self.slot,
                    backups[0].display(),
                    marker_error
                );
                false
            }
            Err(PublishExitError::Io(err)) => {
                remove_exit_temp(&temp_path);
                let marker_error =
                    remove_cleanup_marker_best_effort(&store, self.slot, &marker_path);
                self.message = format!(
                    "state publish: {err}; legacy state untouched, backup preserved at {}{}",
                    backups[0].display(),
                    marker_error
                );
                false
            }
        }
    }

    /// Renames a saved slot. Empty or whitespace-only names reset the default.
    pub fn rename_slot(&mut self, slot: u8, name: &str) {
        let store = self.slots();
        let _lock = match RecoveryLock::acquire_writer(&store.state_path(slot)) {
            Ok(lock) => lock,
            Err(err) => {
                self.message = err;
                return;
            }
        };
        self.rename_slot_with_lock(slot, name, &store);
    }

    fn rename_slot_with_lock(&mut self, slot: u8, name: &str, store: &SlotStore) {
        self.rename_slot_with_lock_and_warning(slot, name, store, None);
    }

    fn rename_slot_with_lock_and_warning(
        &mut self,
        slot: u8,
        name: &str,
        store: &SlotStore,
        sidecar_warning: Option<&str>,
    ) {
        if !store.state_path(slot).is_file() {
            return;
        }
        if let Err(err) = store.reconcile_cleanup_marker(slot) {
            self.message = match sidecar_warning {
                Some(warning) => {
                    format!("slot {slot} cleanup reconciliation: {err}; {warning}")
                }
                None => format!("slot {slot} cleanup reconciliation: {err}"),
            };
            return;
        }
        let mut meta: SlotMeta = store.read_meta(slot);
        meta.name = sanitize_slot_name(name).unwrap_or_else(|| default_slot_name(slot));
        match store.write_meta(slot, &meta) {
            Ok(()) => {
                self.message = match sidecar_warning {
                    Some(warning) => {
                        format!("Renamed slot {slot} to {}; {warning}", meta.name)
                    }
                    None => format!("Renamed slot {slot} to {}", meta.name),
                };
            }
            Err(err) => {
                self.message = match sidecar_warning {
                    Some(warning) => format!("slot rename: {err}; {warning}"),
                    None => format!("slot rename: {err}"),
                };
            }
        }
    }

    /// Deletes one slot's state, thumbnail and metadata.
    pub fn delete_state(&mut self, slot: u8) {
        let store = self.slots();
        let _lock = match RecoveryLock::acquire_writer(&store.state_path(slot)) {
            Ok(lock) => lock,
            Err(err) => {
                self.message = err;
                return;
            }
        };
        match store.delete_with_diagnostic(slot) {
            Ok(None) => self.message = format!("Deleted state slot {slot}"),
            Ok(Some(diagnostic)) => {
                self.message = format!("Deleted state slot {slot}; {diagnostic}")
            }
            Err(err) => self.message = format!("slot delete: {err}"),
        }
    }

    /// Deletes every frontend slot for this game.
    pub fn clear_slots(&mut self) {
        let store = self.slots();
        let mut _locks: Vec<RecoveryLock> = Vec::with_capacity(usize::from(SLOT_COUNT));
        for slot in 0..SLOT_COUNT {
            match RecoveryLock::acquire_writer(&store.state_path(slot)) {
                Ok(Some(lock)) => _locks.push(lock),
                Ok(None) => {}
                Err(err) => {
                    self.message = err;
                    return;
                }
            }
        }
        match store.clear_with_diagnostics() {
            Ok(None) => self.message = "Deleted all save-state slots".into(),
            Ok(Some(diagnostic)) => {
                self.message = format!("Deleted all save-state slots; {diagnostic}")
            }
            Err(err) => self.message = format!("slot clear: {err}"),
        }
    }

    /// Removes sidecars whose state file is missing.
    pub fn prune_slots(&mut self) {
        let store = self.slots();
        let mut _locks: Vec<RecoveryLock> = Vec::with_capacity(usize::from(SLOT_COUNT));
        for slot in 0..SLOT_COUNT {
            match RecoveryLock::acquire_writer(&store.state_path(slot)) {
                Ok(Some(lock)) => _locks.push(lock),
                Ok(None) => {}
                Err(err) => {
                    self.message = err;
                    return;
                }
            }
        }
        match store.prune_orphans() {
            Ok(0) => self.message = "No orphaned save-state files".into(),
            Ok(pruned) => self.message = format!("Removed {pruned} orphaned save-state file(s)"),
            Err(err) => self.message = format!("slot prune: {err}"),
        }
    }

    /// Loads a state from `slot`, returning whether it was accepted.
    pub fn load_state(&mut self, slot: u8) -> bool {
        let path = self.state_path(slot);
        match fs::read(&path) {
            Ok(state) => match self.core.load_state(&state) {
                Ok(()) => {
                    self.slot = slot;
                    self.pacer.reset();
                    self.next_repaint = Duration::ZERO;
                    self.rewind.clear();
                    // The snapshot restored the devices it was saved with;
                    // reapply the configured ones so cache and core agree.
                    self.push_snes_devices(self.snes_port_devices, true);
                    self.push_rewind_keyframe();
                    self.message = format!("Loaded state slot {slot}");
                    true
                }
                Err(err) => {
                    self.message = err.to_string();
                    false
                }
            },
            Err(err) => {
                self.message = format!("state read: {err}");
                false
            }
        }
    }

    /// Path of the saved thumbnail for `slot`.
    #[must_use]
    pub fn thumb_path(&self, slot: u8) -> PathBuf {
        self.slots().thumb_path(slot)
    }

    /// Saved thumbnail (`64x60` RGBA) for `slot`, if one exists.
    ///
    /// Returns `None` while a trusted pending-cleanup marker hides the slot's
    /// legacy sidecars, so a stale thumbnail is never presented.
    #[must_use]
    pub fn thumbnail(&self, slot: u8) -> Option<Vec<u8>> {
        if self.slots().pending_cleanup_hides_thumb(slot) {
            return None;
        }
        crate::slots::read_regular_file(&self.thumb_path(slot))
            .ok()
            .flatten()
    }

    fn thumbnail_bytes(&self) -> Vec<u8> {
        const THUMB_W: usize = 64;
        const THUMB_H: usize = 60;
        let video = self.core.video();
        let mut out = Vec::with_capacity(THUMB_W * THUMB_H * 4);
        if video.width == 0 || video.height == 0 {
            return out;
        }
        for ty in 0..THUMB_H {
            for tx in 0..THUMB_W {
                let sx = tx * video.width as usize / THUMB_W;
                let sy = ty * video.height as usize / THUMB_H;
                let index = sy * video.stride + sx * 4;
                if index + 4 <= video.data.len() {
                    out.extend_from_slice(&video.data[index..index + 4]);
                } else {
                    out.extend_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        out
    }

    /// Writes the current frame as a PPM next to the save data.
    pub fn screenshot(&mut self) {
        let video = self.core.video();
        let path = self
            .save_dir
            .join(format!("{}-{:06}.ppm", self.stem, self.frames % 1_000_000));
        let mut out = Vec::with_capacity(video.width as usize * video.height as usize * 3);
        for row in 0..video.height as usize {
            let start = row * video.stride;
            let line = &video.data[start..start + video.width as usize * 4];
            for pixel in line.as_chunks::<4>().0 {
                out.extend_from_slice(&pixel[..3]);
            }
        }
        let mut file = format!("P6\n{} {}\n255\n", video.width, video.height).into_bytes();
        file.extend_from_slice(&out);
        match fs::write(&path, file) {
            Ok(()) => self.message = format!("Screenshot: {}", path.display()),
            Err(err) => self.message = format!("screenshot: {err}"),
        }
    }

    /// Flushes battery SRAM, Datach EEPROM and FDS disk data to their files.
    ///
    /// # Errors
    ///
    /// Returns every filesystem write error, joined with `"; "`.
    pub fn flush_persistent(&mut self) -> Result<(), String> {
        let sram = self.core.sram().to_vec();
        let eeprom = self.core.datach_eeprom();
        let fds_image = self.fds_disk.as_ref().map(|_| self.core.disk_image());
        let fds = self.fds_disk.as_deref().zip(fds_image.as_deref());
        write_persistent_data(&self.save_dir, &self.stem, &sram, &eeprom, fds)
    }

    /// Stops capture after a shutdown path has finished without writing state
    /// again (for example after a recovered checkpoint was created).
    pub fn finish_shutdown(&mut self) {
        self.recorder.stop();
    }

    /// Persists SRAM and a state, then drops the machine.
    ///
    /// # Errors
    ///
    /// Returns a persistent-data write error, a notice when the active slot
    /// holds an older-format state, or a state write error.
    pub fn shutdown(&mut self) -> Result<(), String> {
        self.shutdown_impl(true)
    }

    /// Like shutdown() when persistent data was already flushed by the caller
    /// (for example before constructing its replacement).
    ///
    /// # Errors
    ///
    /// Returns a notice when the active slot holds an older-format state, or a
    /// state write error.
    pub fn shutdown_preflushed(&mut self) -> Result<(), String> {
        self.shutdown_impl(false)
    }

    fn shutdown_impl(&mut self, flush: bool) -> Result<(), String> {
        if flush {
            self.flush_persistent()?;
        }
        let mut state = Vec::new();
        let save_state = match self.core.save_state(&mut state) {
            Ok(()) => true,
            Err(CoreError::Unsupported(_)) => false,
            Err(_) => false,
        };
        if !save_state {
            self.recorder.stop();
            return Ok(());
        }
        let path = self.state_path(self.slot);
        let _lock = RecoveryLock::acquire_writer_wait(&path, SHUTDOWN_WRITER_LOCK_TIMEOUT)?;
        if let Err(err) = self.slots().reconcile_cleanup_marker(self.slot) {
            return Err(format!("slot {} cleanup reconciliation: {err}", self.slot));
        }
        if slot_state_conflicts(&path, &state) {
            return Err(format!(
                "slot {} holds an older-format state; state not auto-saved",
                self.slot
            ));
        }
        match write_slot_state(&path, &state) {
            Ok(()) => {
                self.recorder.stop();
                Ok(())
            }
            Err(SlotWriteError::Conflict) => Err(format!(
                "slot {} holds an older-format state; state not auto-saved",
                self.slot
            )),
            Err(SlotWriteError::Io(err)) => Err(format!("state write: {err}")),
        }
    }

    /// Starts a capture in the save folder's `recordings` directory.
    pub fn start_recording(&mut self, modes: RecordModes) -> Result<String, String> {
        if !modes.any() {
            return Err("no recording mode selected".into());
        }
        let (width, height) = self.resolution();
        self.recorder.start(
            modes,
            &self.save_dir.join("recordings"),
            self.sample_rate,
            width,
            height,
            60.0,
        )
    }

    /// Stops the active capture.
    pub fn stop_recording(&mut self) -> bool {
        let active = self.recorder.is_active();
        self.recorder.stop();
        active
    }

    /// Frames captured so far.
    #[must_use]
    pub fn recording_frames(&self) -> u64 {
        self.recorder.frames()
    }

    /// Whether a capture is running.
    #[must_use]
    pub fn recording(&self) -> bool {
        self.recorder.is_active()
    }

    /// Path for a state slot.
    #[must_use]
    pub fn state_path(&self, slot: u8) -> PathBuf {
        self.slots().state_path(slot)
    }

    /// Requested sample rate, for the status bar.
    #[must_use]
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Whether the loaded machine is a SNES title.
    #[must_use]
    pub fn is_snes(&self) -> bool {
        self.core
            .as_any()
            .downcast_ref::<crate::snes::SnesAdapter>()
            .is_some()
    }

    /// SNES-only debugger snapshots, when a SNES title is loaded.
    #[must_use]
    pub fn snes_debug(&self) -> Option<crate::snes::SnesDebugView> {
        self.core
            .as_any()
            .downcast_ref::<crate::snes::SnesAdapter>()?
            .snes_debug()
    }

    /// Disassembles a short SNES listing starting at `address`.
    pub fn snes_listing(&mut self, address: u32, count: usize) -> Vec<unko_snes_api::Disassembly> {
        self.core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
            .map(|adapter| adapter.snes_listing(address, count))
            .unwrap_or_default()
    }

    /// Reads a SNES debug address-space byte.
    #[must_use]
    pub fn snes_debug_peek(&self, space: unko_snes_api::DebugSpace, address: u32) -> Option<u8> {
        self.core
            .as_any()
            .downcast_ref::<crate::snes::SnesAdapter>()?
            .snes_debug_peek(space, address)
    }

    /// Writes a SNES debug address-space byte.
    pub fn snes_debug_poke(
        &mut self,
        space: unko_snes_api::DebugSpace,
        address: u32,
        value: u8,
    ) -> bool {
        self.core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
            .is_some_and(|adapter| adapter.snes_debug_poke(space, address, value))
    }

    /// Executes one SNES CPU instruction.
    pub fn snes_debug_step(&mut self, ctx: &egui::Context) -> Option<u32> {
        self.apply_input(ctx);
        self.snes_debug_step_raw()
    }

    fn snes_debug_step_raw(&mut self) -> Option<u32> {
        self.core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()?
            .snes_debug_step()
    }

    /// Assembles one 65816 instruction and writes it into a SNES debug space.
    pub fn snes_patch(
        &mut self,
        space: unko_snes_api::DebugSpace,
        address: u32,
        text: &str,
    ) -> Result<Vec<u8>, String> {
        self.core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
            .ok_or_else(|| "no SNES core loaded".to_owned())?
            .snes_patch(space, address, text)
    }

    /// Current SNES program counter (`bank << 16 | pc`).
    #[must_use]
    pub fn snes_pc(&self) -> Option<u32> {
        let view = self.snes_debug()?;
        Some((u32::from(view.cpu.pbr) << 16) | u32::from(view.cpu.pc))
    }

    /// Runs single instructions until the PC matches a SNES breakpoint.
    ///
    /// `None` when no breakpoint is set or the step budget is exhausted.
    pub fn snes_run_to_breakpoint(&mut self, ctx: &egui::Context, budget: u32) -> Option<u32> {
        if self.debug.snes_breaks.is_empty() {
            return None;
        }
        self.apply_input(ctx);
        for _ in 0..budget {
            let pc = self.snes_pc()?;
            if self.debug.snes_breaks.contains(&pc) {
                return Some(pc);
            }
            self.snes_debug_step_raw()?;
        }
        None
    }
}

/// Routes one recorded frame to the core, using the SNES device layout only
/// for a SNES core and the plain four-port mask for every other system.
fn apply_logical_input(
    core: &mut dyn NesCore,
    pads: &[InputState; 4],
    snes: bool,
    devices: [SnesPortDevice; 2],
) {
    if snes {
        // Recorded masks were already gated by the live path, so replay
        // routes them unchanged as both the logical and physical view
        // regardless of the current physical ports.
        apply_snes_logical_input(core, pads, pads, devices, [true; 2]);
    } else {
        for (port, state) in pads.iter().enumerate() {
            core.set_input(port, *state);
        }
    }
}

/// Routes one frame of logical player inputs to the active device on each
/// physical SNES port.
///
/// Live input, movie playback and rewind replay all go through this helper so
/// a replayed frame updates Super Multitap slots exactly as live input did.
/// The masks are recorded after the live path gated them by the port state of
/// that frame, so they are routed unchanged here: a later port change must not
/// rewrite history. Mouse and Super Scope state is not part of the recorded
/// logical mask and is applied separately by the live input path.
fn apply_snes_logical_input(
    core: &mut dyn NesCore,
    pads: &[InputState; 4],
    physical_pads: &[InputState; 4],
    devices: [SnesPortDevice; 2],
    physical_ports: [bool; 2],
) {
    for (port, device) in devices.into_iter().enumerate() {
        match device {
            SnesPortDevice::Gamepad => {
                let state = if physical_ports[port] {
                    physical_pads[port]
                } else {
                    InputState::empty()
                };
                core.set_input(port, state);
            }
            SnesPortDevice::SuperMultitap => {
                let slots = if physical_ports[port] {
                    multitap_slot_bits(pads)
                } else {
                    [0; 4]
                };
                if let Some(adapter) = core.as_any_mut().downcast_mut::<crate::snes::SnesAdapter>()
                {
                    for (slot, buttons) in slots.into_iter().enumerate() {
                        adapter.snes_set_multitap_joypad(port, slot, buttons);
                    }
                }
            }
            SnesPortDevice::Mouse | SnesPortDevice::SuperScope => {}
        }
    }
}

/// Maps the app's four logical player inputs to a Super Multitap's slots,
/// translating the NES-layout logical mask to SNES auto-poll bits.
fn multitap_slot_bits(pads: &[InputState; 4]) -> [u16; 4] {
    [
        crate::snes::logical_to_snes_bits(pads[0]),
        crate::snes::logical_to_snes_bits(pads[1]),
        crate::snes::logical_to_snes_bits(pads[2]),
        crate::snes::logical_to_snes_bits(pads[3]),
    ]
}

/// Parses a region string from the UI.
#[must_use]
pub fn region_label(region: Region) -> &'static str {
    match region {
        Region::Auto => "Auto",
        Region::Ntsc => "NTSC",
        Region::Pal => "PAL",
        Region::Dendy => "Dendy",
    }
}

/// Stable 64-bit content fingerprint (FNV-1a).
fn rom_fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use unko_core::Core;

    /// True when neither the staged checkpoint temp nor its owner-only staging
    /// directory remain for `attempt`.
    fn exit_temp_absent(path: &Path, attempt: usize) -> bool {
        !exit_temp_path(path, attempt).exists() && !exit_temp_stage_path(path, attempt).exists()
    }

    fn pacer_at(start: Instant) -> FramePacer {
        FramePacer::new(start)
    }

    #[test]
    fn stereo_display_composes_an_anaglyph_after_both_eyes() {
        let mut display = StereoDisplay::new(true);
        let left = vec![10, 20, 30, 255];
        let right = vec![70, 80, 90, 255];
        // One eye alone stays mono; the second field supplies cyan.
        assert_eq!(
            display.compose(left.clone(), 1, 1, Some(StereoEye::Left)),
            left
        );
        assert_eq!(
            display.compose(right, 1, 1, Some(StereoEye::Right)),
            vec![10, 80, 90, 255]
        );
        // A later left field reuses the cached right field.
        assert_eq!(
            display.compose(vec![1, 2, 3, 255], 1, 1, Some(StereoEye::Left)),
            vec![1, 80, 90, 255]
        );
        display.set_enabled(false);
        let mono = vec![9, 9, 9, 255];
        assert_eq!(
            display.compose(mono.clone(), 1, 1, Some(StereoEye::Left)),
            mono
        );
    }

    #[test]
    fn windows_null_dacl_copy_decision_rejects_null_dacl() {
        assert!(windows_null_dacl_copy_error(true).is_some());
        assert!(windows_null_dacl_copy_error(false).is_none());
    }

    #[test]
    fn windows_dacl_copy_info_matches_source_protection_state() {
        // OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION |
        // PROTECTED_DACL_SECURITY_INFORMATION
        assert_eq!(windows_dacl_copy_info(true), 0x8000_0005);
        // OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION |
        // UNPROTECTED_DACL_SECURITY_INFORMATION
        assert_eq!(windows_dacl_copy_info(false), 0x2000_0005);
    }

    #[test]
    fn pacer_runs_one_frame_per_interval() {
        let start = Instant::now();
        let mut pacer = pacer_at(start);
        let frame = pacer.frame;
        // The first interval is empty, so `Player::step` presents the
        // power-on frame itself (frames == 0).
        let (ran, _, wait) = pacer.advance(start, 100);
        assert_eq!(ran, 0);
        assert_eq!(wait, frame);
        let (ran, _, wait) = pacer.advance(start + frame, 100);
        assert_eq!(ran, 1);
        assert_eq!(wait, frame);
        let (ran, _, _) = pacer.advance(start + frame * 2, 100);
        assert_eq!(ran, 1);
    }

    #[test]
    fn pacer_bounds_catch_up_and_drops_backlog() {
        let start = Instant::now();
        let mut pacer = pacer_at(start);
        let frame = pacer.frame;
        // A 10-frame UI stall must not produce 10 emulated frames.
        let (ran, _, wait) = pacer.advance(start + frame * 10, 100);
        assert_eq!(ran, MAX_CATCH_UP);
        // Backlog is discarded, so the next update waits a full frame
        // instead of immediately running more stale frames.
        assert_eq!(wait, frame);
        let (ran, _, _) = pacer.advance(start + frame * 11, 100);
        assert_eq!(ran, 1);
    }

    fn debug_player(name: &str) -> (PathBuf, Player) {
        let dir = std::env::temp_dir().join(format!("unko-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("debug.nes");
        std::fs::write(&path, debug_nrom()).expect("write rom");
        let entry = crate::library::probe_path(&path)
            .expect("probe")
            .into_iter()
            .next()
            .expect("entry");
        let settings = Settings {
            save_dir: dir.join("saves"),
            ..Settings::default()
        };
        let player =
            Player::start_with(&entry, &settings, GameProperties::default()).expect("start");
        std::fs::create_dir_all(&player.save_dir).expect("save dir");
        (dir, player)
    }

    fn fds_debug_player(name: &str) -> (PathBuf, Player) {
        let dir = std::env::temp_dir().join(format!("unko-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let disk = dir.join("game.fds");
        std::fs::write(&disk, vec![0u8; 65_500]).expect("disk");
        let bios = dir.join("disksys.rom");
        std::fs::write(&bios, vec![0u8; 8192]).expect("bios");
        let entries = unko_rom::probe_path(&disk).expect("probe");
        let settings = Settings {
            save_dir: dir.join("saves"),
            fds_bios: bios,
            ..Settings::default()
        };
        let player = Player::start_with(&entries[0], &settings, GameProperties::default())
            .expect("FDS starts");
        std::fs::create_dir_all(&player.save_dir).expect("save dir");
        (dir, player)
    }

    fn legacy_state() -> Vec<u8> {
        let mut state = b"UNKOST24".to_vec();
        state.extend_from_slice(b"legacy payload");
        state
    }

    fn legacy_state_matching(player: &mut Player) -> Vec<u8> {
        let mut current = Vec::new();
        player.core.save_state(&mut current).expect("save state");
        let mut state = current[..16].to_vec();
        state[..8].copy_from_slice(b"UNKOST24");
        state.extend_from_slice(b"legacy payload");
        state
    }

    #[cfg(target_os = "linux")]
    fn read_linux_acl(path: &Path) -> Option<Vec<u8>> {
        let file = fs::File::open(path).expect("open for ACL read");
        read_linux_access_acl_fd(&file).expect("read Linux access ACL")
    }

    fn fill_slots_with_legacy_active(player: &mut Player) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        player.slot = 0;
        let store = player.slots();
        let legacy = legacy_state_matching(player);
        let thumb = b"legacy thumbnail".to_vec();
        let meta = b"# Unko save-state metadata\nname=Legacy\nframe=1\nsaved=2\n".to_vec();
        fs::write(store.state_path(0), &legacy).expect("legacy state");
        fs::write(store.thumb_path(0), &thumb).expect("legacy thumb");
        fs::write(store.meta_path(0), &meta).expect("legacy meta");
        for slot in 1..SLOT_COUNT {
            fs::write(
                store.state_path(slot),
                format!("occupied slot {slot}").into_bytes(),
            )
            .expect("fill slot");
        }
        (legacy, thumb, meta)
    }

    #[test]
    fn save_state_refuses_to_overwrite_legacy_slot() {
        let (dir, mut player) = debug_player("save-legacy-slot");
        let legacy_path = player.state_path(0);
        let legacy = legacy_state();
        std::fs::write(&legacy_path, &legacy).expect("legacy state");

        assert!(!player.save_state(0), "legacy slot must be refused");
        assert!(
            player.message.contains("older-format"),
            "message: {}",
            player.message
        );
        assert_eq!(std::fs::read(&legacy_path).expect("legacy read"), legacy);

        assert!(player.save_state(1), "empty slot must save");
        let slot1 = player.state_path(1);
        let saved = std::fs::read(&slot1).expect("new state");
        assert!(saved.starts_with(b"UNKOST25"));
        #[cfg(unix)]
        let first_inode = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(&slot1).expect("meta").ino()
        };
        player.core.run_frame().expect("frame");
        assert!(player.save_state(1), "same-format slot must overwrite");
        let resaved = std::fs::read(&slot1).expect("resaved state");
        assert!(resaved.starts_with(b"UNKOST25"));
        assert_ne!(saved, resaved, "second save must update state bytes");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(
                std::fs::metadata(&slot1).expect("meta").ino(),
                first_inode,
                "same-format save must rewrite in place"
            );
        }

        // An unreadable existing path is also preserved rather than replaced.
        let blocked = player.state_path(2);
        std::fs::create_dir_all(&blocked).expect("blocking dir");
        assert!(!player.save_state(2), "directory slot must be refused");
        assert!(blocked.is_dir(), "blocking directory must remain");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shutdown_skips_legacy_slot_and_saves_empty_slot() {
        let (dir, mut player) = debug_player("shutdown-legacy-slot");
        player.slot = 0;
        let legacy_path = player.state_path(0);
        let legacy = legacy_state();
        std::fs::write(&legacy_path, &legacy).expect("legacy state");
        player
            .start_recording(RecordModes {
                wav: true,
                png: false,
                gif: false,
            })
            .expect("start capture");
        assert!(player.recording());
        let err = player.shutdown().expect_err("legacy active slot must warn");
        assert!(err.contains("older-format"), "err: {err}");
        assert_eq!(std::fs::read(&legacy_path).expect("legacy read"), legacy);
        assert!(
            player.recording(),
            "legacy conflict must leave the recorder running"
        );
        player.stop_recording();
        let _ = std::fs::remove_dir_all(&dir);

        let (dir, mut player) = debug_player("shutdown-empty-slot");
        player.slot = 0;
        player
            .start_recording(RecordModes {
                wav: true,
                png: false,
                gif: false,
            })
            .expect("start capture");
        assert!(player.recording());
        player.shutdown().expect("empty slot shutdown saves");
        assert!(
            !player.recording(),
            "successful shutdown stops the recorder"
        );
        let saved = std::fs::read(player.state_path(0)).expect("saved state");
        assert!(saved.starts_with(b"UNKOST25"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_state_named_returns_save_success() {
        let (dir, mut player) = debug_player("save-named-bool");
        std::fs::write(player.state_path(0), legacy_state()).expect("legacy state");
        assert!(
            !player.save_state_named(0, "Legacy"),
            "legacy slot save must fail"
        );
        assert!(
            player.save_state_named(1, "Boss"),
            "free slot save must pass"
        );
        let saved = std::fs::read(player.state_path(1)).expect("saved state");
        assert!(saved.starts_with(b"UNKOST25"));
        assert_eq!(player.slot_infos()[1].name, "Boss");
        assert_eq!(player.message, "Renamed slot 1 to Boss");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exhausted_retirement_namespace_defers_and_allows_save_and_rename() {
        let (dir, mut player) = debug_player("retirement-namespace-exhausted");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let state = fs::read(store.state_path(0)).expect("initial state");
        store
            .write_cleanup_marker(0, b"UNKOST25", &state)
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let base = marker.file_name().expect("marker name").to_os_string();
        let mut occupied_fixed = Vec::new();
        for attempt in 0..64u32 {
            let mut name = base.clone();
            if attempt == 0 {
                name.push(".retiring");
            } else {
                name.push(format!(".retiring.{attempt}"));
            }
            let path = marker.with_file_name(name);
            fs::create_dir(&path).expect("occupy fixed tombstone name");
            occupied_fixed.push(path);
        }
        let mut occupied_pending = Vec::new();
        for attempt in 0..64u32 {
            let mut name = base.clone();
            name.push(".retiring.pending");
            if attempt > 0 {
                name.push(format!(".{attempt}"));
            }
            let path = marker.with_file_name(name);
            fs::create_dir(&path).expect("occupy pending record name");
            occupied_pending.push(path);
        }

        assert!(
            player.save_state(0),
            "save must proceed when retirement namespace is exhausted: {}",
            player.message
        );
        assert!(
            !player.message.contains("sidecar update failed"),
            "save message: {}",
            player.message
        );
        assert!(marker.exists(), "deferred retirement must retain marker");

        player.rename_slot(0, "Still Works");
        assert!(
            player.message.contains("Renamed slot 0 to Still Works"),
            "rename message: {}",
            player.message
        );
        assert!(marker.exists(), "rename must retain deferred marker");
        assert_eq!(store.read_meta(0).name, "Still Works");
        for path in occupied_fixed.iter().chain(occupied_pending.iter()) {
            assert!(path.is_dir(), "untrusted entry must remain untouched");
        }

        fs::remove_dir(&occupied_fixed[0]).expect("free one tombstone name");
        assert!(
            store
                .reconcile_cleanup_marker(0)
                .expect("retry retirement after freeing a name"),
            "marker must retire once a tombstone name is free"
        );
        assert!(!marker.exists(), "retired marker must be removed");
        assert!(!store.has_cleanup_marker(0));
        for path in occupied_fixed[1..].iter().chain(occupied_pending.iter()) {
            assert!(path.is_dir(), "remaining untrusted entries stay untouched");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_state_new_slot_never_overwrites_existing_slots() {
        let (dir, mut player) = debug_player("save-new-slot");
        assert!(player.save_state(0), "occupy slot 0");
        let slot0 = std::fs::read(player.state_path(0)).expect("slot0");
        assert!(slot0.starts_with(b"UNKOST25"));

        assert!(player.save_state_new_slot(), "free slot 1 must be used");
        assert_eq!(player.slot, 1);
        assert_eq!(
            std::fs::read(player.state_path(0)).expect("slot0 after"),
            slot0,
            "occupied slot 0 must remain unchanged"
        );
        let slot1 = std::fs::read(player.state_path(1)).expect("slot1");
        assert!(slot1.starts_with(b"UNKOST25"));
        assert!(
            player.thumbnail(1).is_none(),
            "new-slot recovery must not write a thumbnail sidecar"
        );

        for slot in 2..SLOT_COUNT {
            std::fs::write(player.state_path(slot), b"occupied").expect("fill slot");
        }
        let before: Vec<Vec<u8>> = (0..SLOT_COUNT)
            .map(|slot| std::fs::read(player.state_path(slot)).expect("state"))
            .collect();
        assert!(
            !player.save_state_new_slot(),
            "no free slot must fail without writing"
        );
        assert_eq!(player.slot, 1, "slot selection unchanged on failure");
        let after: Vec<Vec<u8>> = (0..SLOT_COUNT)
            .map(|slot| std::fs::read(player.state_path(slot)).expect("state"))
            .collect();
        assert_eq!(before, after, "all slot files must remain unchanged");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shutdown_overwrites_current_format_active_slot() {
        let (dir, mut player) = debug_player("shutdown-current-slot");
        player.slot = 0;
        assert!(player.save_state(0), "create current-format active slot");
        let path = player.state_path(0);
        let before = std::fs::read(&path).expect("first state");
        assert!(before.starts_with(b"UNKOST25"));
        player.core.run_frame().expect("advance");
        player
            .shutdown()
            .expect("current-format slot shutdown saves");
        let after = std::fs::read(&path).expect("updated state");
        assert!(after.starts_with(b"UNKOST25"));
        assert_ne!(
            before, after,
            "shutdown must overwrite the current-format slot"
        );
        assert!(!legacy_backup_path(&path, 0).exists());
        assert!(exit_temp_absent(&path, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shutdown_waits_for_short_writer_lock_contention() {
        let (dir, mut player) = debug_player("shutdown-lock-wait");
        player.slot = 0;
        assert!(player.save_state(0), "create current-format active slot");
        let path = player.state_path(0);
        let before = fs::read(&path).expect("first state");
        player.core.run_frame().expect("advance");
        let held = RecoveryLock::acquire(&path).expect("hold lock");
        let (tx, rx) = std::sync::mpsc::channel();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(held);
            let _ = tx.send(());
        });
        player
            .shutdown()
            .expect("shutdown must wait for short lock contention");
        rx.recv_timeout(std::time::Duration::from_secs(2))
            .expect("releaser ran");
        releaser.join().expect("releaser joined");
        let after = fs::read(&path).expect("updated state");
        assert!(after.starts_with(b"UNKOST25"));
        assert_ne!(before, after, "shutdown must write updated state");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn acquire_writer_wait_times_out_while_lock_is_held() {
        let (dir, player) = debug_player("writer-wait-timeout");
        let state_path = player.state_path(0);
        let held = RecoveryLock::acquire(&state_path).expect("hold lock");
        let start = Instant::now();
        let err =
            RecoveryLock::acquire_writer_wait(&state_path, std::time::Duration::from_millis(20))
                .expect_err("held lock must stay exclusive");
        assert!(err.contains("recovery already in progress"), "err: {err}");
        assert!(start.elapsed() >= std::time::Duration::from_millis(10));
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_evicts_legacy_active_slot_when_all_slots_occupied() {
        let (dir, mut player) = debug_player("exit-evict-legacy");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let other_slots_before: Vec<Vec<u8>> = (1..SLOT_COUNT)
            .map(|slot| fs::read(store.state_path(slot)).expect("other slot"))
            .collect();

        assert!(
            !player.save_state_new_slot(),
            "all slots are occupied, so the empty-slot fallback fails"
        );
        assert!(player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert_eq!(player.slot, 0, "checkpoint stays in the active slot");

        let saved = fs::read(store.state_path(0)).expect("active checkpoint");
        assert!(saved.starts_with(b"UNKOST25"));
        let state_backup = legacy_backup_path(&store.state_path(0), 0);
        let thumb_backup = legacy_backup_path(&store.thumb_path(0), 0);
        let meta_backup = legacy_backup_path(&store.meta_path(0), 0);
        assert_eq!(fs::read(&state_backup).expect("state backup"), legacy);
        assert_eq!(fs::read(&thumb_backup).expect("thumb backup"), thumb);
        assert_eq!(fs::read(&meta_backup).expect("meta backup"), meta);
        assert!(
            player.message.contains(&state_backup.display().to_string()),
            "message must point to the rollback backup: {}",
            player.message
        );
        assert!(
            player.message.contains("Saved exit state slot"),
            "message: {}",
            player.message
        );
        if sync_parent_dir_supported() {
            assert!(!store.thumb_path(0).exists());
            assert!(!store.meta_path(0).exists());
            assert!(
                !store.has_cleanup_marker(0),
                "successful takeover must clear its cleanup marker"
            );
            assert!(
                !store.has_retirement_tombstone(0),
                "successful marker retirement must leave no tombstone"
            );
            assert!(
                player.message.contains("legacy slot backed up to"),
                "supported platforms must report normal cleanup: {}",
                player.message
            );
        } else {
            assert_eq!(
                fs::read(store.thumb_path(0)).expect("thumb retained"),
                thumb,
                "sidecars must be retained when directory sync is unsupported"
            );
            assert_eq!(
                fs::read(store.meta_path(0)).expect("meta retained"),
                meta,
                "sidecars must be retained when directory sync is unsupported"
            );
            assert!(
                store.has_cleanup_marker(0),
                "cleanup marker must be kept so readers hide the legacy sidecars"
            );
            assert!(
                player.message.contains("sidecar cleanup deferred"),
                "message must report deferred cleanup: {}",
                player.message
            );
        }
        let other_slots_after: Vec<Vec<u8>> = (1..SLOT_COUNT)
            .map(|slot| fs::read(store.state_path(slot)).expect("other slot"))
            .collect();
        assert_eq!(other_slots_before, other_slots_after);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_refuses_legacy_state_from_different_cartridge() {
        let (dir, mut player) = debug_player("exit-evict-wrong-cart");
        let (_legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let mut foreign = legacy_state_matching(&mut player);
        for byte in &mut foreign[8..16] {
            *byte ^= 0xFF;
        }
        fs::write(store.state_path(0), &foreign).expect("foreign legacy state");

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains(
                "slot 0 legacy state kept: existing state belongs to a different cartridge"
            ),
            "message: {}",
            player.message
        );
        assert_eq!(
            fs::read(store.state_path(0)).expect("legacy state"),
            foreign
        );
        assert_eq!(fs::read(store.thumb_path(0)).expect("legacy thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("legacy meta"), meta);
        assert!(!store.has_cleanup_marker(0));
        for attempt in [0, 1] {
            assert!(!legacy_backup_path(&store.state_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.thumb_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.meta_path(0), attempt).exists());
            assert!(exit_temp_absent(&store.state_path(0), attempt));
        }

        // A readable magic but short header (missing fingerprint) is refused too.
        let short = b"UNKOST24".to_vec();
        fs::write(store.state_path(0), &short).expect("short legacy state");
        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains(
                "slot 0 legacy state kept: existing state belongs to a different cartridge"
            ),
            "message: {}",
            player.message
        );
        assert_eq!(
            fs::read(store.state_path(0)).expect("short legacy state"),
            short
        );
        assert_eq!(fs::read(store.thumb_path(0)).expect("legacy thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("legacy meta"), meta);
        assert!(!store.has_cleanup_marker(0));
        for attempt in [0, 1] {
            assert!(!legacy_backup_path(&store.state_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.thumb_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.meta_path(0), attempt).exists());
            assert!(exit_temp_absent(&store.state_path(0), attempt));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_refuses_takeover_when_another_slot_is_empty() {
        let (dir, mut player) = debug_player("exit-evict-empty-other-slot");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        fs::remove_file(store.state_path(2)).expect("free slot 2");

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains("legacy state kept"),
            "message: {}",
            player.message
        );
        assert!(
            player.message.contains("another slot is available"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(store.state_path(0)).expect("legacy state"), legacy);
        assert_eq!(fs::read(store.thumb_path(0)).expect("legacy thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("legacy meta"), meta);
        assert!(!store.has_cleanup_marker(0));
        for attempt in [0, 1] {
            assert!(!legacy_backup_path(&store.state_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.thumb_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.meta_path(0), attempt).exists());
            assert!(exit_temp_absent(&store.state_path(0), attempt));
        }
        assert!(!store.state_path(2).exists(), "empty slot stays empty");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_refuses_when_another_slot_lock_is_held() {
        let (dir, mut player) = debug_player("exit-evict-other-slot-lock");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let held = RecoveryLock::acquire(&store.state_path(2)).expect("hold slot 2 lock");

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains("recovery already in progress"),
            "message: {}",
            player.message
        );
        assert!(
            player.message.contains("legacy state kept"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(store.state_path(0)).expect("legacy state"), legacy);
        assert_eq!(fs::read(store.thumb_path(0)).expect("legacy thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("legacy meta"), meta);
        assert_eq!(
            fs::read(store.state_path(2)).expect("slot 2 state"),
            b"occupied slot 2"
        );
        for attempt in [0, 1] {
            assert!(!legacy_backup_path(&store.state_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.thumb_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.meta_path(0), attempt).exists());
            assert!(exit_temp_absent(&store.state_path(0), attempt));
        }

        drop(held);
        assert!(
            player.save_exit_checkpoint_evicting_legacy_active_slot(),
            "eviction must succeed after the other slot lock is released: {}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_backups_preserve_source_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("exit-evict-backup-modes");
        let _ = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640)).expect("chmod state");
        fs::set_permissions(&thumb_path, fs::Permissions::from_mode(0o600)).expect("chmod thumb");
        fs::set_permissions(&meta_path, fs::Permissions::from_mode(0o644)).expect("chmod meta");

        assert!(player.save_exit_checkpoint_evicting_legacy_active_slot());
        for (source, expected) in [
            (&state_path, 0o640),
            (&thumb_path, 0o600),
            (&meta_path, 0o644),
        ] {
            let backup = legacy_backup_path(source, 0);
            let mode = fs::metadata(&backup)
                .expect("backup metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, expected, "backup mode for {}", source.display());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_temp_state_stages_inside_owner_only_dir() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("unko-exit-temp-stage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.nes.slot0.state");
        fs::write(&state_path, legacy_state()).expect("source state");
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod source state");
        let (_, identity) = read_unko_state(&state_path).expect("read legacy state");

        let temp_path =
            create_exit_temp_state(&state_path, b"UNKOST25replacement", &identity, None)
                .expect("stage exit temp");
        let parent = temp_path.parent().expect("temp parent");
        assert_ne!(
            parent, dir,
            "exit checkpoint temp must be staged in a private directory, not the slot directory"
        );
        assert_eq!(
            parent.parent(),
            Some(dir.as_path()),
            "exit staging dir must be a sibling in the slot directory"
        );
        let parent_mode = fs::metadata(parent)
            .expect("stage metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(parent_mode, 0o700, "exit staging dir must be owner-only");
        assert_eq!(
            parent_mode & 0o077,
            0,
            "exit staging dir must deny group/other access"
        );
        let temp_mode = fs::metadata(&temp_path)
            .expect("temp metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            temp_mode, 0o640,
            "staged temp must carry the legacy state policy"
        );
        remove_exit_temp(&temp_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_temp_stage_dir_replacement_does_not_leak_checkpoint() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("exit-stage-dir-race");
        let _ = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod legacy state");

        let target = dir.join("replacement-target");
        fs::create_dir(&target).expect("replacement target");
        let attempts = std::cell::Cell::new(0u32);
        let stage_dir_hook = |stage_dir: &Path| {
            let attempt = attempts.get();
            attempts.set(attempt + 1);
            if attempt == 0 {
                fs::remove_dir(stage_dir).expect("remove staging dir");
                std::os::unix::fs::symlink(&target, stage_dir)
                    .expect("symlink staging dir to replacement target");
            }
        };
        let observed_target_entries = std::cell::RefCell::new(Vec::new());
        let before_publish = |_live: &Path| {
            let entries = fs::read_dir(&target)
                .expect("read replacement target")
                .flatten()
                .map(|entry| entry.file_name())
                .collect::<Vec<_>>();
            *observed_target_entries.borrow_mut() = entries;
        };

        let saved = player
            .save_exit_checkpoint_evicting_legacy_active_slot_with_hooks_and_backup_and_support(
                &|_| {},
                &before_publish,
                &copy_new_backup,
                true,
                Some(&stage_dir_hook),
            );

        assert!(saved, "message: {}", player.message);
        assert!(
            observed_target_entries.borrow().is_empty(),
            "staged checkpoint must never be created in the replacement target: {:?}",
            observed_target_entries.borrow()
        );
        assert!(
            attempts.get() >= 2,
            "hook must have sabotaged attempt 0 and retried, saw {}",
            attempts.get()
        );
        let published = fs::read(&state_path).expect("published state");
        assert!(
            published.starts_with(b"UNKOST25"),
            "published checkpoint must be the staged checkpoint"
        );
        let mode = fs::metadata(&state_path)
            .expect("published metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o640,
            "published checkpoint must keep the source mode"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| { entry.file_name().to_string_lossy().contains(".tmpdir") }),
            "staging directories must not remain after retry and publish"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_temp_stage_dir_persistent_sabotage_is_bounded_and_cleans_up() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("exit-stage-dir-persistent-sabotage");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let slot_dir = state_path.parent().expect("slot dir").to_path_buf();
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod legacy state");

        let target = dir.join("replacement-target");
        fs::create_dir(&target).expect("replacement target");
        let attempts = std::cell::Cell::new(0u32);
        let stage_dir_hook = |stage_dir: &Path| {
            attempts.set(attempts.get() + 1);
            fs::remove_dir(stage_dir).expect("remove staging dir");
            std::os::unix::fs::symlink(&target, stage_dir)
                .expect("symlink staging dir to replacement target");
        };

        let saved = player
            .save_exit_checkpoint_evicting_legacy_active_slot_with_hooks_and_backup_and_support(
                &|_| {},
                &|_| {},
                &copy_new_backup,
                true,
                Some(&stage_dir_hook),
            );

        assert!(!saved, "permanently sabotaged staging must fail");
        assert!(
            player.message.contains("state temp staging failed"),
            "message must report staging failure: {}",
            player.message
        );
        assert_eq!(
            attempts.get(),
            EXIT_TEMP_STAGE_ATTEMPTS as u32,
            "staging retries must be bounded to the cap"
        );
        assert!(
            fs::read_dir(&target)
                .expect("read replacement target")
                .flatten()
                .next()
                .is_none(),
            "sabotaged staging must never write into the replacement target"
        );
        let leftovers: Vec<_> = fs::read_dir(&slot_dir)
            .expect("read slot dir")
            .flatten()
            .map(|entry| entry.file_name())
            .filter(|name| name.to_string_lossy().contains(".tmpdir"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no staging directory or symlink may remain in the slot dir: {leftovers:?}"
        );
        assert_eq!(fs::read(&state_path).expect("legacy state"), legacy);
        assert_eq!(fs::read(store.thumb_path(0)).expect("legacy thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("legacy meta"), meta);
        assert!(!store.has_cleanup_marker(0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_temp_stage_dir_without_read_permission_succeeds() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("unko-exit-stage-no-read-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.nes.slot0.state");
        fs::write(&state_path, legacy_state()).expect("source state");
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod source state");
        let (_, identity) = read_unko_state(&state_path).expect("read legacy state");

        let attempts = std::cell::Cell::new(0u32);
        let hook = |stage_dir: &Path| {
            attempts.set(attempts.get() + 1);
            // Emulate a restrictive umask (0477) narrowing the 0o700 staging
            // directory to owner write+execute without owner read.
            fs::set_permissions(stage_dir, fs::Permissions::from_mode(0o300))
                .expect("chmod staging dir 0300");
        };
        let temp =
            create_exit_temp_state(&state_path, b"UNKOST25replacement", &identity, Some(&hook))
                .expect("staging dir without read permission must still be usable");

        assert_eq!(
            attempts.get(),
            1,
            "staging must succeed on the first attempt without retrying"
        );
        let parent = temp.parent().expect("temp parent").to_path_buf();
        let parent_mode = fs::metadata(&parent)
            .expect("stage metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(parent_mode, 0o300, "hook must leave the staging dir 0300");
        let temp_mode = fs::metadata(&temp)
            .expect("temp metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            temp_mode, 0o640,
            "staged temp must carry the legacy state policy"
        );
        remove_exit_temp(&temp);
        assert!(
            !parent.exists(),
            "staging directory must be removed after cleanup"
        );
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .map(|entry| entry.file_name())
            .filter(|name| name.to_string_lossy().contains(".tmpdir"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no staging directory may remain after cleanup: {leftovers:?}"
        );
        assert_eq!(fs::read(&state_path).expect("source state"), legacy_state());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exit_temp_stage_dir_without_owner_search_succeeds_under_umask_0577() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("unko-exit-stage-umask-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.nes.slot0.state");
        fs::write(&state_path, legacy_state()).expect("source state");
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod source state");
        let (_, identity) = read_unko_state(&state_path).expect("read legacy state");

        let attempts = std::cell::Cell::new(0u32);
        let hooked: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
        let hook = |stage_dir: &Path| {
            attempts.set(attempts.get() + 1);
            // Emulate umask 0577 narrowing the 0o700 staging directory to
            // owner write only: the lookup-only open still succeeds, but temp
            // creation needs owner write and search, so the verified
            // descriptor must add owner search (0o200 -> 0o300) without
            // adding owner read or group/other bits.
            fs::set_permissions(stage_dir, fs::Permissions::from_mode(0o200))
                .expect("chmod staging dir 0200");
            *hooked.borrow_mut() = Some(stage_dir.to_path_buf());
        };
        let temp =
            create_exit_temp_state(&state_path, b"UNKOST25replacement", &identity, Some(&hook))
                .expect("staging dir narrowed by umask 0577 must still be usable");

        assert_eq!(
            attempts.get(),
            1,
            "staging must succeed on the first attempt without retrying"
        );
        let parent = temp.parent().expect("temp parent").to_path_buf();
        let parent_mode = fs::metadata(&parent)
            .expect("stage metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            parent_mode, 0o300,
            "verified staging dir must restore owner write+search (0o300) after the hook narrowed it to 0o200"
        );
        assert_eq!(
            fs::metadata(&temp)
                .expect("temp metadata")
                .permissions()
                .mode()
                & 0o777,
            0o640,
            "staged temp must carry the legacy state policy"
        );
        remove_exit_temp(&temp);
        assert!(
            !hooked.borrow().as_ref().expect("hook ran").exists(),
            "staging directory must be removed after cleanup"
        );
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .map(|entry| entry.file_name())
            .filter(|name| name.to_string_lossy().contains(".tmpdir"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no staging directory may remain after cleanup: {leftovers:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_temp_stage_dir_group_accessible_is_unusable_and_bounded() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("unko-exit-stage-group-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.nes.slot0.state");
        fs::write(&state_path, legacy_state()).expect("source state");
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod source state");
        let (_, identity) = read_unko_state(&state_path).expect("read legacy state");

        let attempts = std::cell::Cell::new(0u32);
        let hook = |stage_dir: &Path| {
            attempts.set(attempts.get() + 1);
            // Openable by the owner (so the lookup-only open succeeds) but not
            // private to the owner, exercising the verification-failure branch.
            fs::set_permissions(stage_dir, fs::Permissions::from_mode(0o750))
                .expect("chmod staging dir 0750");
        };
        let err =
            create_exit_temp_state(&state_path, b"UNKOST25replacement", &identity, Some(&hook))
                .expect_err("group-accessible staging directory must fail verification");

        assert!(
            err.contains("state temp staging failed"),
            "error must report staging failure: {err}"
        );
        assert!(
            err.contains("owner-only"),
            "error must preserve the verification failure: {err}"
        );
        assert_eq!(
            attempts.get(),
            EXIT_TEMP_STAGE_ATTEMPTS as u32,
            "staging retries must be bounded to the cap"
        );
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .map(|entry| entry.file_name())
            .filter(|name| name.to_string_lossy().contains(".tmpdir"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no staging directory may remain after bounded failure: {leftovers:?}"
        );
        assert_eq!(fs::read(&state_path).expect("source state"), legacy_state());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_temp_state_refuses_foreign_owner_uid_and_removes_temp() {
        let dir = std::env::temp_dir().join(format!("unko-exit-temp-owner-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.nes.slot0.state");
        fs::write(&state_path, legacy_state()).expect("source state");
        let mut identity = capture_entry(&state_path).expect("capture identity");
        identity.uid = identity.uid.wrapping_add(1);

        let err = create_exit_temp_state(&state_path, b"UNKOST25replacement", &identity, None)
            .expect_err("legacy state owned by another uid must be refused");
        assert!(
            err.contains("owner") && err.contains("uid"),
            "error must mention the owner uid mismatch: {err}"
        );
        assert!(
            exit_temp_absent(&state_path, 0),
            "refused temp checkpoint must be removed"
        );
        assert!(
            !fs::read_dir(&dir)
                .expect("read dir")
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().contains(".tmp")),
            "no temp file may remain in the slot directory"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exit_temp_state_preserves_linux_access_acl() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("unko-exit-temp-acl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.nes.slot0.state");
        fs::write(&state_path, legacy_state()).expect("source state");
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod source state");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&state_path)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let Some(source_acl) = read_linux_acl(&state_path) else {
            let _ = fs::remove_dir_all(&dir);
            return;
        };
        let source_mode = fs::metadata(&state_path)
            .expect("source metadata")
            .permissions()
            .mode()
            & 0o777;
        let (_, identity) = read_unko_state(&state_path).expect("read legacy state");
        let temp_path =
            create_exit_temp_state(&state_path, b"UNKOST25replacement", &identity, None)
                .expect("stage exit temp with source ACL");
        assert_eq!(
            read_linux_acl(&temp_path),
            Some(source_acl),
            "staged temp must copy the verified legacy state access ACL"
        );
        let temp_mode = fs::metadata(&temp_path)
            .expect("temp metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(temp_mode, source_mode, "source mode must be restored");
        remove_exit_temp(&temp_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exit_temp_state_removes_inherited_acl_when_source_has_none() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("unko-exit-temp-no-acl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.nes.slot0.state");
        fs::write(&state_path, legacy_state()).expect("source state");
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod source state");
        let status = std::process::Command::new("setfacl")
            .arg("-d")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&dir)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let probe = dir.join("ordinary-probe");
        fs::write(&probe, b"ordinary").expect("ordinary probe");
        let probe_acl = read_linux_acl(&probe);
        let _ = fs::remove_file(&probe);
        if probe_acl.is_none() {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        assert_eq!(
            read_linux_acl(&state_path),
            None,
            "source legacy state fixture must have no access ACL"
        );
        let source_mode = fs::metadata(&state_path)
            .expect("source metadata")
            .permissions()
            .mode()
            & 0o777;
        let (_, identity) = read_unko_state(&state_path).expect("read legacy state");
        let temp_path =
            create_exit_temp_state(&state_path, b"UNKOST25replacement", &identity, None)
                .expect("stage exit temp without source ACL");
        assert_eq!(
            read_linux_acl(&temp_path),
            None,
            "inherited default ACL must be removed from the staged temp"
        );
        let temp_mode = fs::metadata(&temp_path)
            .expect("temp metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(temp_mode, source_mode, "source mode must be restored");
        remove_exit_temp(&temp_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_preserves_legacy_state_permissions() {
        use std::os::unix::fs::PermissionsExt;

        for (name, expected) in [("exit-perm-600", 0o600), ("exit-perm-640", 0o640)] {
            let (dir, mut player) = debug_player(name);
            let _ = fill_slots_with_legacy_active(&mut player);
            let store = player.slots();
            let state_path = store.state_path(0);
            fs::set_permissions(&state_path, fs::Permissions::from_mode(expected))
                .expect("chmod legacy state");
            assert!(
                player.save_exit_checkpoint_evicting_legacy_active_slot(),
                "message: {}",
                player.message
            );
            let mode = fs::metadata(&state_path)
                .expect("published state metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(
                mode, expected,
                "published checkpoint must preserve the legacy state mode"
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_metadata_change_before_publish_preserves_live_policy() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("exit-evict-policy-change");
        let (legacy, _thumb, _meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o640))
            .expect("chmod legacy state");
        let hook = {
            let state_path = state_path.clone();
            move |live: &Path| {
                assert_eq!(live, state_path.as_path());
                // Tighten the live policy without touching its bytes or mtime.
                fs::set_permissions(live, fs::Permissions::from_mode(0o600))
                    .expect("tighten live state mode");
            }
        };

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot_with(&hook));
        assert!(
            player.message.contains("changed before publish"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(&state_path).expect("live legacy state"), legacy);
        let live_mode = fs::metadata(&state_path)
            .expect("live state metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(live_mode, 0o600, "tightened live policy must be preserved");
        assert!(
            exit_temp_absent(&state_path, 0),
            "staged checkpoint must be removed when publish is refused"
        );
        assert!(
            legacy_backup_path(&state_path, 0).exists(),
            "legacy backup must be preserved"
        );
        assert!(
            !store.has_cleanup_marker(0),
            "refused publish must remove its cleanup marker"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn exit_checkpoint_windows_dacl_change_before_publish_preserves_live_policy() {
        let (dir, mut player) = debug_player("exit-evict-windows-dacl-change");
        let (_legacy, _thumb, _meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let policy = dir.join("protected-policy");
        fs::write(&policy, b"policy").expect("policy file");
        let status = std::process::Command::new("icacls")
            .arg(&policy)
            .arg("/inheritance:r")
            .arg("/grant:r")
            .arg("*S-1-5-32-545:F")
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let hook = {
            let state_path = state_path.clone();
            let policy = policy.clone();
            move |live: &Path| {
                assert_eq!(live, state_path.as_path());
                // Replace the live state's DACL/protection state without
                // touching its bytes or mtime.
                copy_windows_dacl(&policy, live).expect("apply changed DACL");
            }
        };

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot_with(&hook));
        assert!(
            player.message.contains("changed before publish"),
            "message: {}",
            player.message
        );
        assert!(
            exit_temp_absent(&state_path, 0),
            "staged checkpoint must be removed when a DACL change refuses publish"
        );
        assert!(
            legacy_backup_path(&state_path, 0).exists(),
            "legacy backup must be preserved"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exit_checkpoint_succeeds_with_linux_access_acl_on_legacy_sidecar() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("exit-evict-sidecar-acl");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        fs::set_permissions(&thumb_path, fs::Permissions::from_mode(0o640))
            .expect("chmod legacy thumb");
        let status = std::process::Command::new("setfacl")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&thumb_path)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let Some(thumb_acl) = read_linux_acl(&thumb_path) else {
            let _ = fs::remove_dir_all(&dir);
            return;
        };

        assert!(
            player.save_exit_checkpoint_evicting_legacy_active_slot(),
            "sidecar access ACL must not abort takeover: {}",
            player.message
        );
        assert!(fs::read(&state_path)
            .expect("published state")
            .starts_with(b"UNKOST25"));
        assert_eq!(
            read_linux_acl(&legacy_backup_path(&thumb_path, 0)),
            Some(thumb_acl),
            "hard-link backup must preserve the sidecar access ACL"
        );
        assert_eq!(
            fs::read(legacy_backup_path(&state_path, 0)).expect("state backup"),
            legacy
        );
        assert_eq!(
            fs::read(legacy_backup_path(&thumb_path, 0)).expect("thumb backup"),
            thumb
        );
        assert_eq!(
            fs::read(legacy_backup_path(&meta_path, 0)).expect("meta backup"),
            meta
        );
        if sync_parent_dir_supported() {
            assert!(!thumb_path.exists(), "legacy thumb cleaned up");
            assert!(!meta_path.exists(), "legacy meta cleaned up");
            assert!(!store.has_cleanup_marker(0), "marker retired");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn flush_persistent_writes_existing_fds_disk_without_parent_dir_read() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = fds_debug_player("flush-fds-no-dir-read");
        let disk_path = player
            .fds_disk
            .clone()
            .expect("FDS player must have a disk path");
        let save_dir = disk_path
            .parent()
            .expect("disk must have a parent directory")
            .to_path_buf();
        player.flush_persistent().expect("create FDS disk");
        let expected = player.core.disk_image();
        let stale = vec![0xAA; expected.len()];
        assert_ne!(stale, expected, "stale image must differ from core image");
        fs::write(&disk_path, &stale).expect("stale disk image");
        fs::set_permissions(&save_dir, fs::Permissions::from_mode(0o300)).expect("chmod save dir");
        if fs::File::open(&save_dir).is_ok() {
            // Root or CAP_DAC_OVERRIDE can still open the directory.
            let _ = fs::set_permissions(&save_dir, fs::Permissions::from_mode(0o700));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        let result = player.flush_persistent();
        let _ = fs::set_permissions(&save_dir, fs::Permissions::from_mode(0o700));
        result.expect("ordinary flush must succeed without parent dir read");
        assert_eq!(fs::read(&disk_path).expect("on-disk FDS disk"), expected);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn ordinary_save_and_rename_work_in_write_execute_only_save_dir() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("ordinary-no-dir-read");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        assert!(player.save_state(1), "second slot save");
        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o300))
            .expect("chmod save dir");
        if fs::File::open(&player.save_dir).is_ok() {
            // Root or CAP_DAC_OVERRIDE can still open the directory.
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        let save_ok = player.save_state(0);
        let save_message = player.message.clone();
        player.rename_slot(1, "Fresh");
        let rename_message = player.message.clone();
        let meta_text = fs::read_to_string(store.meta_path(1)).unwrap_or_default();
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));

        assert!(
            save_ok,
            "ordinary save must succeed without parent dir read: {save_message}"
        );
        assert!(fs::read(store.state_path(0))
            .expect("saved state")
            .starts_with(b"UNKOST25"));
        assert!(
            rename_message.contains("Renamed slot 1 to Fresh"),
            "rename message: {rename_message}"
        );
        assert!(meta_text.contains("name=Fresh"), "meta: {meta_text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hard_link_sidecar_backups_survive_save_and_rename() {
        let (dir, mut player) = debug_player("hardlink-sidecar-backups");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        fs::write(&thumb_path, b"legacy thumb bytes").expect("legacy thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Original name".into(),
                    frame: 12,
                    saved_unix: 34,
                },
            )
            .expect("legacy meta");
        let original_thumb = fs::read(&thumb_path).expect("original thumb");
        let original_meta = fs::read(&meta_path).expect("original meta");
        let thumb_backup = legacy_backup_path(&thumb_path, 0);
        let meta_backup = legacy_backup_path(&meta_path, 0);
        fs::hard_link(&thumb_path, &thumb_backup).expect("thumb backup hard link");
        fs::hard_link(&meta_path, &meta_backup).expect("meta backup hard link");

        player.frames = 99;
        assert!(
            player.save_state(0),
            "save after hard-linked sidecar backups: {}",
            player.message
        );
        assert_eq!(
            fs::read(&thumb_backup).expect("thumb backup"),
            original_thumb,
            "save must not write through a hard-linked thumbnail backup"
        );
        assert_eq!(
            fs::read(&meta_backup).expect("meta backup"),
            original_meta,
            "save must not write through a hard-linked metadata backup"
        );
        let saved_meta = fs::read_to_string(&meta_path).expect("saved meta");
        assert!(saved_meta.contains("frame=99"), "saved meta: {saved_meta}");

        let rename_backup = legacy_backup_path(&meta_path, 1);
        let before_rename = fs::read(&meta_path).expect("meta before rename");
        fs::hard_link(&meta_path, &rename_backup).expect("rename meta backup hard link");
        player.rename_slot(0, "Renamed");
        assert!(
            player.message.contains("Renamed slot 0 to Renamed"),
            "rename message: {}",
            player.message
        );
        assert_eq!(
            fs::read(&rename_backup).expect("rename meta backup"),
            before_rename,
            "rename must not write through a hard-linked metadata backup"
        );
        assert!(fs::read_to_string(&meta_path)
            .expect("renamed meta")
            .contains("name=Renamed"));

        // Rollback from the preserved backup links restores the original
        // checkpoint metadata and thumbnail.
        fs::remove_file(&thumb_path).expect("remove live thumb");
        fs::copy(&thumb_backup, &thumb_path).expect("restore thumb from backup");
        fs::remove_file(&meta_path).expect("remove live meta");
        fs::copy(&meta_backup, &meta_path).expect("restore meta from backup");
        assert_eq!(
            fs::read(&thumb_path).expect("restored thumb"),
            original_thumb
        );
        let restored_meta = store.read_meta(0);
        assert_eq!(restored_meta.name, "Original name");
        assert_eq!(restored_meta.frame, 12);
        assert_eq!(restored_meta.saved_unix, 34);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_save_dir_updates_unique_sidecars_in_place() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("readonly-dir-unique-sidecars");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        fs::write(&thumb_path, b"old thumb").expect("old thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Original".into(),
                    frame: 1,
                    saved_unix: 2,
                },
            )
            .expect("old meta");

        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o555))
            .expect("chmod save dir");
        let probe = player.save_dir.join("write-probe");
        if fs::File::create(&probe).is_ok() {
            let _ = fs::remove_file(&probe);
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        player.frames = 77;
        let saved = player.save_state(0);
        let save_message = player.message.clone();
        player.rename_slot(0, "Offline");
        let rename_message = player.message.clone();
        let thumb = fs::read(&thumb_path).unwrap_or_default();
        let meta = fs::read_to_string(&meta_path).unwrap_or_default();
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));

        assert!(
            saved,
            "save with unique writable sidecars must succeed: {save_message}"
        );
        assert!(
            !save_message.contains("sidecar update failed"),
            "save message: {save_message}"
        );
        assert_ne!(thumb, b"old thumb", "thumbnail sidecar must update");
        assert!(meta.contains("frame=77"), "meta: {meta}");
        assert!(
            rename_message.contains("Renamed slot 0 to Offline"),
            "rename message: {rename_message}"
        );
        assert!(fs::read_to_string(&meta_path)
            .expect("renamed meta")
            .contains("name=Offline"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_save_dir_refuses_hard_linked_sidecars_and_reports_stale() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("readonly-dir-hardlink-sidecars");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        fs::write(&thumb_path, b"old thumb").expect("old thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Original".into(),
                    frame: 1,
                    saved_unix: 2,
                },
            )
            .expect("old meta");
        let thumb_backup = legacy_backup_path(&thumb_path, 0);
        let meta_backup = legacy_backup_path(&meta_path, 0);
        fs::hard_link(&thumb_path, &thumb_backup).expect("thumb backup link");
        fs::hard_link(&meta_path, &meta_backup).expect("meta backup link");
        let original_thumb = fs::read(&thumb_path).expect("original thumb");
        let original_meta = fs::read(&meta_path).expect("original meta");

        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o555))
            .expect("chmod save dir");
        let probe = player.save_dir.join("write-probe");
        if fs::File::create(&probe).is_ok() {
            let _ = fs::remove_file(&probe);
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        player.frames = 88;
        let saved = player.save_state(0);
        let save_message = player.message.clone();
        player.rename_slot(0, "MustNotMutateBackup");
        let rename_message = player.message.clone();
        let backup_thumb = fs::read(&thumb_backup).unwrap_or_default();
        let backup_meta = fs::read(&meta_backup).unwrap_or_default();
        let live_thumb = fs::read(&thumb_path).unwrap_or_default();
        let live_meta = fs::read(&meta_path).unwrap_or_default();
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));

        assert!(
            saved,
            "state save itself must still succeed: {save_message}"
        );
        assert!(
            save_message.contains("sidecar update failed"),
            "routine save must report stale sidecars: {save_message}"
        );
        assert_eq!(backup_thumb, original_thumb, "thumbnail backup changed");
        assert_eq!(backup_meta, original_meta, "metadata backup changed");
        assert_eq!(live_thumb, original_thumb, "live thumbnail changed");
        assert_eq!(live_meta, original_meta, "live metadata changed");
        assert!(
            rename_message.contains("slot rename:"),
            "hard-linked metadata rename must fail safely: {rename_message}"
        );
        assert_eq!(fs::read(&meta_backup).expect("meta backup"), original_meta);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_sidecar_in_writable_dir_is_not_replaced_and_rename_fails() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("readonly-sidecar-writable-dir");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        fs::write(&thumb_path, b"readonly thumb").expect("readonly thumb");
        fs::set_permissions(&thumb_path, fs::Permissions::from_mode(0o444))
            .expect("chmod read-only thumb");
        if fs::OpenOptions::new().write(true).open(&thumb_path).is_ok() {
            // Root or CAP_DAC_OVERRIDE can still write the read-only fixture.
            let _ = fs::set_permissions(&thumb_path, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        fs::write(
            &meta_path,
            b"# Unko save-state metadata\nname=Old\nframe=1\nsaved=2\n",
        )
        .expect("old meta");

        player.frames = 33;
        assert!(
            player.save_state(0),
            "state save must succeed while thumbnail rejects: {}",
            player.message
        );
        assert!(
            player.message.contains("sidecar update failed: thumbnail:"),
            "save message: {}",
            player.message
        );
        assert_eq!(
            fs::read(&thumb_path).expect("thumb"),
            b"readonly thumb",
            "read-only sidecar bytes must remain unchanged"
        );
        assert_eq!(
            fs::metadata(&thumb_path)
                .expect("thumb metadata")
                .permissions()
                .mode()
                & 0o777,
            0o444,
            "read-only sidecar mode must remain unchanged"
        );
        let meta_text = fs::read_to_string(&meta_path).expect("updated meta");
        assert!(meta_text.contains("frame=33"), "meta: {meta_text}");

        fs::set_permissions(&meta_path, fs::Permissions::from_mode(0o444))
            .expect("chmod read-only meta");
        if fs::OpenOptions::new().write(true).open(&meta_path).is_ok() {
            // Root or CAP_DAC_OVERRIDE can still write the read-only fixture.
            let _ = fs::set_permissions(&meta_path, fs::Permissions::from_mode(0o600));
            let _ = fs::set_permissions(&thumb_path, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let meta_before = fs::read(&meta_path).expect("meta before rename");
        player.message.clear();
        player.rename_slot(0, "Blocked");
        assert!(
            player.message.contains("slot rename:"),
            "rename must fail when metadata is read-only: {}",
            player.message
        );
        assert_eq!(
            fs::read(&meta_path).expect("meta after rename"),
            meta_before,
            "read-only metadata must remain unchanged"
        );
        assert_eq!(
            fs::metadata(&meta_path)
                .expect("meta metadata")
                .permissions()
                .mode()
                & 0o777,
            0o444,
            "read-only metadata mode must remain unchanged"
        );
        assert_eq!(store.read_meta(0).name, "Old");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn untrusted_marker_unlink_denied_in_read_only_dir_allows_rename() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("untrusted-marker-ro-rename");
        let store = player.slots();
        let state_path = store.state_path(0);
        fs::write(&state_path, b"UNKOST24 legacy").expect("legacy state");
        fs::write(
            store.meta_path(0),
            b"# Unko save-state metadata\nname=Old\nframe=1\nsaved=2\n",
        )
        .expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o644))
            .expect("make marker untrusted");

        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o555))
            .expect("chmod save dir");
        let probe = player.save_dir.join("write-probe");
        if fs::File::create(&probe).is_ok() {
            let _ = fs::remove_file(&probe);
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        player.message.clear();
        player.rename_slot(0, "Renewed");
        let message = player.message.clone();
        let marker_exists = marker.exists();
        let state = fs::read(&state_path).expect("legacy state");
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));

        assert!(
            message.contains("Renamed slot 0 to Renewed"),
            "rename must proceed after denied marker unlink: {message}"
        );
        assert!(marker_exists, "untrusted marker must remain in place");
        assert_eq!(state, b"UNKOST24 legacy");
        assert_eq!(store.read_meta(0).name, "Renewed");
        let _ = fs::remove_dir_all(&dir);

        // Without an existing writable metadata file, the read-only directory
        // still fails the metadata write after denied marker removal.
        let (dir, mut player) = debug_player("untrusted-marker-ro-no-meta");
        let store = player.slots();
        let state_path = store.state_path(0);
        fs::write(&state_path, b"UNKOST24 legacy").expect("legacy state");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o644))
            .expect("make marker untrusted");
        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o555))
            .expect("chmod save dir");
        let probe = player.save_dir.join("write-probe");
        if fs::File::create(&probe).is_ok() {
            let _ = fs::remove_file(&probe);
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        player.message.clear();
        player.rename_slot(0, "Blocked");
        let message = player.message.clone();
        let marker_exists = marker.exists();
        let state = fs::read(&state_path).expect("legacy state");
        let meta_exists = store.meta_path(0).exists();
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));

        assert!(
            message.contains("slot rename:"),
            "missing metadata must still fail in read-only dir: {message}"
        );
        assert!(!meta_exists, "metadata must not be created");
        assert!(marker_exists, "untrusted marker must remain in place");
        assert_eq!(state, b"UNKOST24 legacy");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn named_save_preserves_sidecar_warning_and_requested_name() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("named-save-sidecar-warning");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        fs::write(&thumb_path, b"old thumb").expect("old thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Original".into(),
                    frame: 1,
                    saved_unix: 2,
                },
            )
            .expect("old meta");
        let thumb_backup = legacy_backup_path(&thumb_path, 0);
        fs::hard_link(&thumb_path, &thumb_backup).expect("thumb backup link");
        let original_thumb = fs::read(&thumb_path).expect("original thumb");

        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o555))
            .expect("chmod save dir");
        let probe = player.save_dir.join("write-probe");
        if fs::File::create(&probe).is_ok() {
            let _ = fs::remove_file(&probe);
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        player.frames = 55;
        let saved = player.save_state_named(0, "Named Warning");
        let message = player.message.clone();
        let meta = fs::read_to_string(&meta_path).unwrap_or_default();
        let live_thumb = fs::read(&thumb_path).unwrap_or_default();
        let backup_thumb = fs::read(&thumb_backup).unwrap_or_default();
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));

        assert!(saved, "named save must succeed: {message}");
        assert!(
            message.contains("Renamed slot 0 to Named Warning"),
            "named save must keep requested name: {message}"
        );
        assert!(
            message.contains("sidecar update failed"),
            "named save must retain sidecar warning: {message}"
        );
        assert!(
            message.contains("thumbnail:"),
            "warning must identify stale thumbnail: {message}"
        );
        assert!(meta.contains("name=Named Warning"), "meta: {meta}");
        assert_eq!(live_thumb, original_thumb, "hard-linked thumbnail changed");
        assert_eq!(backup_thumb, original_thumb, "thumbnail backup changed");
        assert!(fs::read(store.state_path(0))
            .expect("saved state")
            .starts_with(b"UNKOST25"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn named_save_delimiter_in_existing_name_does_not_fake_warning() {
        let (dir, mut player) = debug_player("named-save-delimiter-no-warning");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "A; sidecar update failed: B".into(),
                    frame: 1,
                    saved_unix: 2,
                },
            )
            .expect("delimiter meta");

        assert!(player.save_state_named(0, "Clean Name"));
        assert_eq!(player.message, "Renamed slot 0 to Clean Name");
        assert_eq!(store.read_meta(0).name, "Clean Name");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn named_save_delimiter_name_keeps_only_real_sidecar_warning() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("named-save-delimiter-real-warning");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let thumb_path = store.thumb_path(0);
        fs::write(&thumb_path, b"old thumb").expect("old thumb");
        store
            .write_meta(
                0,
                &SlotMeta {
                    name: "Old; sidecar update failed: Fake".into(),
                    frame: 1,
                    saved_unix: 2,
                },
            )
            .expect("delimiter meta");
        let thumb_backup = legacy_backup_path(&thumb_path, 0);
        fs::hard_link(&thumb_path, &thumb_backup).expect("thumb backup link");

        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o555))
            .expect("chmod save dir");
        let probe = player.save_dir.join("write-probe");
        if fs::File::create(&probe).is_ok() {
            let _ = fs::remove_file(&probe);
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        player.frames = 44;
        assert!(player.save_state_named(0, "Named"));
        let message = player.message.clone();
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));

        assert!(
            message.contains("Renamed slot 0 to Named"),
            "message: {message}"
        );
        assert!(
            message.contains("sidecar update failed: thumbnail:"),
            "message: {message}"
        );
        assert!(
            !message.contains("Fake"),
            "delimiter in old name must not become a warning: {message}"
        );
        assert_eq!(store.read_meta(0).name, "Named");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn save_and_rename_work_in_write_execute_only_dir_with_pending_marker() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("pending-marker-no-dir-read");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let state = fs::read(store.state_path(0)).expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", &state)
            .expect("pending cleanup marker");
        let marker = store.cleanup_marker_path(0);
        assert!(store.pending_cleanup_hides_sidecars(0));

        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o300))
            .expect("chmod save dir");
        if fs::File::open(&player.save_dir).is_ok() {
            // Root or CAP_DAC_OVERRIDE can still open the directory.
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        let save_ok = player.save_state(0);
        let save_message = player.message.clone();
        player.rename_slot(0, "Fresh");
        let rename_message = player.message.clone();
        let meta_text = fs::read_to_string(store.meta_path(0)).unwrap_or_default();
        let marker_still_exists = marker.exists();
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));

        assert!(
            save_ok,
            "save through a pending marker must succeed without parent dir read: {save_message}"
        );
        assert!(fs::read(store.state_path(0))
            .expect("saved state")
            .starts_with(b"UNKOST25"));
        assert!(
            rename_message.contains("Renamed slot 0 to Fresh"),
            "rename message: {rename_message}"
        );
        assert!(meta_text.contains("name=Fresh"), "meta: {meta_text}");
        assert!(
            marker_still_exists,
            "deferred reconciliation must retain the pending marker"
        );

        // Once directory reads are restored, reconciliation retires the marker.
        assert!(store
            .reconcile_cleanup_marker(0)
            .expect("deferred marker reconciles after restore"));
        assert!(!marker.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_fds_refuses_legacy_eviction_keeping_legacy_state() {
        let (dir, mut player) = fds_debug_player("exit-evict-fds-refused");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let disk_path = player
            .fds_disk
            .clone()
            .expect("FDS player must have a disk path");
        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains("legacy state kept"),
            "message: {}",
            player.message
        );
        assert!(
            player.message.contains("shared disk image"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(store.state_path(0)).expect("legacy state"), legacy);
        assert_eq!(fs::read(store.thumb_path(0)).expect("legacy thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("legacy meta"), meta);
        assert!(
            !disk_path.exists(),
            "refusal must not flush or write the FDS disk"
        );
        assert!(!store.has_cleanup_marker(0));
        for attempt in [0, 1] {
            assert!(!legacy_backup_path(&store.state_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.thumb_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.meta_path(0), attempt).exists());
            assert!(exit_temp_absent(&store.state_path(0), attempt));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_backup_collision_uses_next_suffix() {
        let (dir, mut player) = debug_player("exit-evict-collision");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let existing_backup = legacy_backup_path(&store.state_path(0), 0);
        fs::write(&existing_backup, b"older backup").expect("existing backup");
        let existing_stage = exit_temp_stage_path(&store.state_path(0), 0);
        fs::create_dir(&existing_stage).expect("existing staging dir");
        let existing_temp = exit_temp_path(&store.state_path(0), 0);
        fs::write(&existing_temp, b"existing temp").expect("existing temp");

        assert!(player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert_eq!(
            fs::read(&existing_backup).expect("existing backup preserved"),
            b"older backup"
        );
        assert_eq!(
            fs::read(&existing_temp).expect("existing temp preserved"),
            b"existing temp"
        );
        assert_eq!(
            fs::read(legacy_backup_path(&store.state_path(0), 1)).expect("state backup"),
            legacy
        );
        assert_eq!(
            fs::read(legacy_backup_path(&store.thumb_path(0), 1)).expect("thumb backup"),
            thumb
        );
        assert_eq!(
            fs::read(legacy_backup_path(&store.meta_path(0), 1)).expect("meta backup"),
            meta
        );
        assert!(!legacy_backup_path(&store.thumb_path(0), 0).exists());
        assert!(exit_temp_absent(&store.state_path(0), 1));
        assert!(player.message.contains(".legacy.1"));
        assert!(fs::read(store.state_path(0))
            .expect("active checkpoint")
            .starts_with(b"UNKOST25"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_fallback_leaves_non_legacy_or_unreadable_slot_untouched() {
        let (dir, mut player) = debug_player("exit-evict-current");
        assert!(player.save_state(0), "create current-format slot");
        let store = player.slots();
        for slot in 1..SLOT_COUNT {
            fs::write(
                store.state_path(slot),
                format!("occupied slot {slot}").into_bytes(),
            )
            .expect("fill slot");
        }
        let before = (
            fs::read(store.state_path(0)).expect("state"),
            fs::read(store.thumb_path(0)).expect("thumb"),
            fs::read(store.meta_path(0)).expect("meta"),
        );
        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player
                .message
                .contains("already holds the current state format"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(store.state_path(0)).expect("state"), before.0);
        assert_eq!(fs::read(store.thumb_path(0)).expect("thumb"), before.1);
        assert_eq!(fs::read(store.meta_path(0)).expect("meta"), before.2);
        assert!(!legacy_backup_path(&store.state_path(0), 0).exists());
        assert!(exit_temp_absent(&store.state_path(0), 0));
        let _ = fs::remove_dir_all(&dir);

        let (dir, mut player) = debug_player("exit-evict-unreadable");
        fs::write(player.state_path(0), b"foreign state").expect("foreign state");
        fs::write(player.slots().thumb_path(0), b"keep thumb").expect("thumb");
        let store = player.slots();
        for slot in 1..SLOT_COUNT {
            fs::write(
                store.state_path(slot),
                format!("occupied slot {slot}").into_bytes(),
            )
            .expect("fill slot");
        }
        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player
                .message
                .contains("does not hold a readable legacy state"),
            "message: {}",
            player.message
        );
        assert_eq!(
            fs::read(player.state_path(0)).expect("foreign state"),
            b"foreign state"
        );
        assert_eq!(
            fs::read(player.slots().thumb_path(0)).expect("thumb"),
            b"keep thumb"
        );
        assert!(!legacy_backup_path(&player.state_path(0), 0).exists());
        assert!(exit_temp_absent(&player.state_path(0), 0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_refuses_read_only_legacy_state() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("exit-evict-read-only");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        fs::set_permissions(&state_path, fs::Permissions::from_mode(0o400)).expect("chmod state");
        if fs::OpenOptions::new().write(true).open(&state_path).is_ok() {
            // Root or an equivalent capability can still open it writable.
            let _ = fs::set_permissions(&state_path, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains("not writable"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(&state_path).expect("state"), legacy);
        assert_eq!(fs::read(&thumb_path).expect("thumb"), thumb);
        assert_eq!(fs::read(&meta_path).expect("meta"), meta);
        assert!(!legacy_backup_path(&state_path, 0).exists());
        assert!(!legacy_backup_path(&thumb_path, 0).exists());
        assert!(!legacy_backup_path(&meta_path, 0).exists());
        assert!(exit_temp_absent(&state_path, 0));
        let _ = fs::set_permissions(&state_path, fs::Permissions::from_mode(0o600));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_backup_failure_keeps_legacy_live_and_cleans_up() {
        let (dir, mut player) = debug_player("exit-evict-failure");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        // Hard-linking the state backup succeeds; fail the thumbnail backup
        // through the injected backup function so the state backup created
        // first must be rolled back by cleanup.
        let backup_fn = |source: &Path, backup: &Path, expected_len: u64| {
            if source == thumb_path {
                Err(BackupCopyError::Io(std::io::Error::other(
                    "simulated thumb backup failure",
                )))
            } else {
                copy_new_backup(source, backup, expected_len)
            }
        };
        assert!(
            !player.save_exit_checkpoint_evicting_legacy_active_slot_with_hooks_and_backup(
                &|_| {},
                &|_| {},
                &backup_fn,
            )
        );
        assert!(
            player.message.contains("legacy state backup:"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(&state_path).expect("legacy stays live"), legacy);
        assert_eq!(fs::read(&meta_path).expect("meta stays live"), meta);
        assert_eq!(fs::read(&thumb_path).expect("thumb stays live"), thumb);
        assert!(
            !legacy_backup_path(&state_path, 0).exists(),
            "rolled-back state backup must not remain"
        );
        assert!(!legacy_backup_path(&thumb_path, 0).exists());
        assert!(!legacy_backup_path(&meta_path, 0).exists());
        assert!(exit_temp_absent(&state_path, 0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn backup_fallback_copy_is_owner_only_and_fails_cleanly_on_unreadable_source() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("unko-backup-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let source = dir.join("source.state");
        fs::write(&source, b"backup payload").expect("write source");
        fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).expect("chmod source");
        let backup = dir.join("source.state.legacy");
        let source_len = fs::metadata(&source).expect("source metadata").len();
        copy_new_backup_fallback(&source, &backup, source_len).expect("fallback copy");
        assert_eq!(fs::read(&backup).expect("backup"), b"backup payload");
        let mode = fs::metadata(&backup)
            .expect("backup metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode, 0o600,
            "Unix fallback copy stays owner-only and must not copy source mode"
        );

        let unreadable = dir.join("unreadable.state");
        fs::write(&unreadable, b"unreadable").expect("write unreadable");
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o200))
            .expect("chmod unreadable");
        if fs::File::open(&unreadable).is_ok() {
            let _ = fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let failed = dir.join("unreadable.state.legacy");
        let unreadable_len = fs::metadata(&unreadable).expect("metadata").len();
        match copy_new_backup_fallback(&unreadable, &failed, unreadable_len) {
            Err(BackupCopyError::Io(_)) => {}
            Ok(()) => panic!("unreadable source fallback must fail"),
            Err(BackupCopyError::Collision) => panic!("fresh backup path must not collide"),
        }
        assert!(!failed.exists(), "failed fallback must not leave a backup");
        let _ = fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o600));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn backup_fallback_copy_refuses_source_that_differs_from_captured_length() {
        let dir =
            std::env::temp_dir().join(format!("unko-backup-fallback-len-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");

        let source = dir.join("source.state");
        fs::write(&source, b"backup payload").expect("write source");
        let captured_len = fs::metadata(&source).expect("metadata").len();

        // A source longer than the captured identity (grown after preflight)
        // must fail the fallback copy and leave no partial backup, instead of
        // copying the whole oversized content.
        let grown = dir.join("grown.state");
        fs::write(&grown, b"backup payload plus growth beyond capture")
            .expect("write grown source");
        assert!(
            fs::metadata(&grown).expect("metadata").len() > captured_len,
            "test source must exceed the captured length"
        );
        let grown_backup = dir.join("grown.state.legacy");
        match copy_new_backup_fallback(&grown, &grown_backup, captured_len) {
            Err(BackupCopyError::Io(err)) => {
                assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
            }
            Ok(()) => panic!("grown source must fail the fallback copy"),
            Err(BackupCopyError::Collision) => panic!("fresh backup path must not collide"),
        }
        assert!(
            !grown_backup.exists(),
            "rejected grown source must not leave a backup"
        );

        // A source shorter than the captured identity must fail too.
        let short_backup = dir.join("short.state.legacy");
        match copy_new_backup_fallback(&source, &short_backup, captured_len + 4) {
            Err(BackupCopyError::Io(_)) => {}
            Ok(()) => panic!("shorter source must fail the fallback copy"),
            Err(BackupCopyError::Collision) => panic!("fresh backup path must not collide"),
        }
        assert!(
            !short_backup.exists(),
            "rejected short source must not leave a backup"
        );

        // The exact captured length still succeeds.
        let exact_backup = dir.join("exact.state.legacy");
        copy_new_backup_fallback(&source, &exact_backup, captured_len)
            .expect("exact captured length must copy");
        assert_eq!(
            fs::read(&exact_backup).expect("exact backup"),
            b"backup payload"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn backup_fallback_copy_clears_inherited_linux_access_acl() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("unko-backup-fallback-acl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let source = dir.join("source.state");
        fs::write(&source, b"backup payload").expect("write source");
        fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).expect("chmod source");
        let status = std::process::Command::new("setfacl")
            .arg("-d")
            .arg("-m")
            .arg("u:12345:r--")
            .arg(&dir)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let probe = dir.join("ordinary-probe");
        fs::write(&probe, b"ordinary").expect("ordinary probe");
        let probe_acl = read_linux_acl(&probe);
        let _ = fs::remove_file(&probe);
        if probe_acl.is_none() {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let backup = dir.join("source.state.legacy");
        let source_len = fs::metadata(&source).expect("source metadata").len();
        copy_new_backup_fallback(&source, &backup, source_len).expect("fallback copy");
        assert_eq!(fs::read(&backup).expect("backup"), b"backup payload");
        assert_eq!(
            read_linux_acl(&backup),
            None,
            "fallback backup must not inherit directory default ACL entries"
        );
        let mode = fs::metadata(&backup)
            .expect("backup metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "fallback backup must remain owner-only");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn hard_link_backup_syncs_read_only_source_and_refuses_unreadable_source() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("unko-backup-hardlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");

        let read_only = dir.join("readonly.state");
        fs::write(&read_only, b"read-only payload").expect("write readonly");
        fs::set_permissions(&read_only, fs::Permissions::from_mode(0o400)).expect("chmod readonly");
        let read_only_backup = dir.join("readonly.state.legacy");
        let read_only_len = fs::metadata(&read_only).expect("metadata").len();
        copy_new_backup(&read_only, &read_only_backup, read_only_len)
            .expect("read-only source hard link");
        assert_eq!(
            fs::read(&read_only_backup).expect("readonly backup"),
            b"read-only payload"
        );
        let mode = fs::metadata(&read_only_backup)
            .expect("backup metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o400, "hard link preserves source mode");

        let unreadable = dir.join("unreadable.state");
        fs::write(&unreadable, b"unreadable").expect("write unreadable");
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o200))
            .expect("chmod unreadable");
        if fs::File::open(&unreadable).is_err() {
            let failed = dir.join("unreadable.state.legacy");
            let unreadable_len = fs::metadata(&unreadable).expect("metadata").len();
            match copy_new_backup(&unreadable, &failed, unreadable_len) {
                Err(BackupCopyError::Io(_)) => {}
                Ok(()) => panic!("unreadable source hard link must not skip content sync"),
                Err(BackupCopyError::Collision) => panic!("fresh backup path must not collide"),
            }
            assert!(!failed.exists(), "failed hard link backup must be removed");
            assert!(
                unreadable.exists(),
                "source must remain after failed backup"
            );
        }
        let _ = fs::set_permissions(&read_only, fs::Permissions::from_mode(0o600));
        let _ = fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o600));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(not(unix))]
    #[test]
    fn exit_checkpoint_backup_failure_keeps_legacy_live_and_cleans_up() {
        let (dir, mut player) = debug_player("exit-evict-failure");
        let (legacy, _thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        // Turning the thumbnail sidecar into a directory makes capture fail
        // before publish; the legacy state must remain live.
        fs::remove_file(store.thumb_path(0)).expect("remove thumb");
        fs::create_dir_all(store.thumb_path(0)).expect("thumb dir");

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert_eq!(
            fs::read(store.state_path(0)).expect("legacy stays live"),
            legacy
        );
        assert_eq!(fs::read(store.meta_path(0)).expect("meta stays live"), meta);
        assert!(store.thumb_path(0).is_dir());
        assert!(!legacy_backup_path(&store.state_path(0), 0).exists());
        assert!(exit_temp_absent(&store.state_path(0), 0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_recovery_lock_blocks_concurrent_and_is_released() {
        let (dir, mut player) = debug_player("exit-evict-lock");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let lock_path = legacy_lock_path(&state_path);

        // A stale lock file must not block acquisition (process exit releases
        // the OS-owned lock; the file name may persist).
        fs::write(&lock_path, b"stale").expect("write stale lock");
        {
            let _stale =
                RecoveryLock::acquire(&state_path).expect("stale lock file must not block");
        }

        let held = RecoveryLock::acquire(&state_path).expect("acquire lock");
        let err = RecoveryLock::acquire(&state_path).expect_err("second acquisition must fail");
        assert!(err.contains("recovery already in progress"), "err: {err}");

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert_eq!(fs::read(&state_path).expect("legacy state"), legacy);
        assert_eq!(fs::read(store.thumb_path(0)).expect("thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("meta"), meta);
        assert!(!legacy_backup_path(&state_path, 0).exists());
        assert!(!legacy_backup_path(&store.thumb_path(0), 0).exists());
        assert!(!legacy_backup_path(&store.meta_path(0), 0).exists());
        assert!(exit_temp_absent(&state_path, 0));
        assert!(player.message.contains("recovery already in progress"));

        drop(held);
        assert!(player.save_exit_checkpoint_evicting_legacy_active_slot());
        // The lock file name may persist; ownership must not.
        let _ = fs::remove_file(&lock_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_post_publish_sync_failure_counts_as_recovered() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("exit-evict-sync-fail");
        let _ = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let save_dir = player.save_dir.clone();
        let original_mode = fs::metadata(&save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        // Probe whether this process can bypass directory read permission.
        fs::set_permissions(&save_dir, fs::Permissions::from_mode(0o333)).expect("chmod probe dir");
        if fs::File::open(&save_dir).is_ok() {
            let _ = fs::set_permissions(&save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let _ = fs::set_permissions(&save_dir, fs::Permissions::from_mode(original_mode));

        let hook = {
            let save_dir = save_dir.clone();
            move |_live: &Path| {
                // Rename works with write+execute, but opening the directory
                // for fsync requires read permission and fails.
                fs::set_permissions(&save_dir, fs::Permissions::from_mode(0o333))
                    .expect("chmod save dir");
            }
        };
        let result = player.save_exit_checkpoint_evicting_legacy_active_slot_with(&hook);
        let _ = fs::set_permissions(&save_dir, fs::Permissions::from_mode(original_mode));
        assert!(
            result,
            "published checkpoint must count as recovered: {}",
            player.message
        );
        assert!(
            player.message.contains("directory sync"),
            "message must report the sync error: {}",
            player.message
        );
        assert!(player.message.contains("Saved exit state slot"));
        let backup = legacy_backup_path(&state_path, 0);
        assert!(
            player.message.contains(&backup.display().to_string()),
            "message must point to preserved backup: {}",
            player.message
        );
        assert!(backup.exists(), "backup must be preserved");
        assert!(fs::read(&state_path)
            .expect("checkpoint")
            .starts_with(b"UNKOST25"));
        assert!(
            store.has_cleanup_marker(0),
            "marker must be kept when the publish directory sync fails"
        );
        assert!(
            store.thumb_path(0).exists() && store.meta_path(0).exists(),
            "sidecars must be kept when the publish directory sync fails"
        );
        assert!(
            player.message.contains("state publish directory sync"),
            "message must report the publish sync failure: {}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_lock_path_blocks_routine_saves() {
        let (dir, mut player) = debug_player("slot-lock-existing");
        let store = player.slots();
        let state_path = store.state_path(0);
        let lock_path = legacy_lock_path(&state_path);
        assert!(player.save_state(0), "initial save");
        let saved = fs::read(&state_path).expect("state");
        // A directory at the lock path exists but cannot be opened as a lock
        // file (EISDIR on Unix, open failure on Windows).
        let _ = fs::remove_file(&lock_path);
        fs::create_dir_all(&lock_path).expect("lock dir");
        assert!(
            RecoveryLock::acquire(&state_path).is_err(),
            "strict recovery lock must still fail"
        );
        let err = RecoveryLock::acquire_writer(&state_path)
            .expect_err("existing inaccessible lock must not be bypassed");
        assert!(err.contains("exists but is inaccessible"), "err: {err}");
        assert!(
            !player.save_state(0),
            "routine save must refuse while the lock path exists inaccessible"
        );
        assert!(
            player.message.contains("exists but is inaccessible"),
            "message: {}",
            player.message
        );
        assert!(
            !player.save_state_named(0, "Unlocked"),
            "named save must also refuse"
        );
        assert_eq!(fs::read(&state_path).expect("state"), saved);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn fifo_lock_path_is_refused_without_opening() {
        let dir = std::env::temp_dir().join(format!("unko-lock-fifo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.NES.slot0.state");
        let lock_path = legacy_lock_path(&state_path);
        let status = std::process::Command::new("mkfifo")
            .arg(&lock_path)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let err =
            RecoveryLock::acquire_writer(&state_path).expect_err("FIFO lock path must be refused");
        assert!(err.contains("exists but is inaccessible"), "err: {err}");
        let err =
            RecoveryLock::acquire(&state_path).expect_err("strict FIFO lock path must be refused");
        assert!(err.contains("exists but is inaccessible"), "err: {err}");
        let err = RecoveryLock::acquire_writer_wait(&state_path, Duration::from_secs(1))
            .expect_err("waited FIFO lock path must be refused");
        assert!(err.contains("exists but is inaccessible"), "err: {err}");
        assert!(
            fs::symlink_metadata(&lock_path).is_ok(),
            "refused FIFO must be left in place"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_fifo_lock_path_is_refused_without_blocking() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::mpsc;
        use std::time::Duration;

        let dir = std::env::temp_dir().join(format!("unko-lock-fifo-ro-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join("game.NES.slot0.state");
        let lock_path = legacy_lock_path(&state_path);
        let status = std::process::Command::new("mkfifo")
            .arg(&lock_path)
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o400)).expect("chmod FIFO");
        if fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .is_ok()
        {
            // Root or an equivalent capability can still open the FIFO
            // read-write, so the read-only fallback is not reachable here.
            let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let (tx, rx) = mpsc::channel();
        let thread_state_path = state_path.clone();
        std::thread::spawn(move || {
            let result = RecoveryLock::acquire_writer(&thread_state_path).map(|_| ());
            let _ = tx.send(result);
        });
        let result = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("read-only FIFO lock path must be refused without blocking");
        let err = result.expect_err("read-only FIFO lock path must be refused");
        assert!(err.contains("exists but is inaccessible"), "err: {err}");
        let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_slots_respects_slot_writer_lock_and_refuses_on_contention() {
        let (dir, mut player) = debug_player("prune-locked-slot");
        let store = player.slots();
        let orphan = store.thumb_path(3);
        fs::write(&orphan, b"orphan thumb").expect("orphan sidecar");
        let held = RecoveryLock::acquire(&store.state_path(3)).expect("hold slot lock");

        player.prune_slots();
        assert!(
            orphan.exists(),
            "prune must not remove a sidecar while its slot lock is held"
        );
        assert!(
            player.message.contains("recovery already in progress"),
            "message: {}",
            player.message
        );

        drop(held);
        player.prune_slots();
        assert!(
            !orphan.exists(),
            "prune must remove the orphan after release"
        );
        assert!(
            player.message.contains("Removed 1"),
            "message: {}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn unwritable_existing_lock_file_is_acquired_read_only() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("slot-lock-mode");
        let store = player.slots();
        let state_path = store.state_path(0);
        let lock_path = legacy_lock_path(&state_path);
        assert!(player.save_state(0), "initial save");
        fs::write(&lock_path, b"lock").expect("lock file");
        fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o400)).expect("chmod lock");
        if fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .is_ok()
        {
            // Root or an equivalent capability can still open it.
            let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_file(&lock_path);
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let lock = RecoveryLock::acquire_writer(&state_path)
            .expect("free read-only lock must be acquired")
            .expect("read-only lock guard");
        drop(lock);
        drop(RecoveryLock::acquire(&state_path).expect("strict lock read-only fallback"));
        let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
        assert!(
            player.save_state(0),
            "routine save must succeed: {}",
            player.message
        );
        assert!(fs::read(&state_path)
            .expect("state")
            .starts_with(b"UNKOST25"));
        let _ = fs::remove_file(&lock_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn held_read_only_lock_file_reports_contention() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, player) = debug_player("slot-lock-mode-held");
        let state_path = player.state_path(0);
        let lock_path = legacy_lock_path(&state_path);
        let held = RecoveryLock::acquire(&state_path).expect("hold lock");
        fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o400)).expect("chmod lock");
        if fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .is_ok()
        {
            let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
            drop(held);
            let _ = fs::remove_file(&lock_path);
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let err = RecoveryLock::acquire_writer(&state_path)
            .expect_err("held read-only lock must contend, not bypass");
        assert!(err.contains("recovery already in progress"), "err: {err}");
        let _ = fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600));
        drop(held);
        let _ = fs::remove_file(&lock_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_creation_restriction_classification_fails_closed_on_transient_errors() {
        use std::io::{Error, ErrorKind};

        assert!(RecoveryLock::lock_creation_persistently_restricted(
            &Error::new(ErrorKind::PermissionDenied, "denied")
        ));
        assert!(RecoveryLock::lock_creation_persistently_restricted(
            &Error::new(ErrorKind::ReadOnlyFilesystem, "read-only")
        ));
        for kind in [
            ErrorKind::Interrupted,
            ErrorKind::NotFound,
            ErrorKind::Other,
            ErrorKind::WouldBlock,
        ] {
            assert!(
                !RecoveryLock::lock_creation_persistently_restricted(&Error::new(
                    kind,
                    "transient"
                )),
                "{kind:?} must fail closed instead of allowing lockless fallback"
            );
        }
        #[cfg(windows)]
        {
            assert!(RecoveryLock::lock_creation_persistently_restricted(
                &Error::from_raw_os_error(5)
            ));
            assert!(RecoveryLock::lock_creation_persistently_restricted(
                &Error::from_raw_os_error(19)
            ));
        }
        #[cfg(not(windows))]
        {
            // On Unix raw error 5 is EIO, a transient I/O failure, not denial.
            assert!(!RecoveryLock::lock_creation_persistently_restricted(
                &Error::from_raw_os_error(5)
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn absent_uncreatable_lock_path_still_allows_routine_saves() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("slot-lock-uncreatable");
        let store = player.slots();
        let state_path = store.state_path(0);
        let lock_path = legacy_lock_path(&state_path);
        assert!(player.save_state(0), "initial save");
        let _ = fs::remove_file(&lock_path);
        assert!(!lock_path.exists());
        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        // State exists and the lock file is absent; removing write permission
        // from the directory makes creating the lock impossible.
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o555))
            .expect("chmod save dir");
        let probe = player.save_dir.join("write-probe");
        if fs::File::create(&probe).is_ok() {
            // Root or an equivalent capability can still create files.
            let _ = fs::remove_file(&probe);
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        if fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&state_path)
            .is_err()
        {
            // Environment cannot rewrite the existing state file.
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        match RecoveryLock::acquire_writer(&state_path) {
            Ok(None) => {}
            Ok(Some(_)) => panic!("absent uncreatable lock must degrade to no lock"),
            Err(err) => panic!("absent uncreatable lock must not error: {err}"),
        }
        assert!(!lock_path.exists());
        player.core.run_frame().expect("advance");
        assert!(
            player.save_state(0),
            "routine save must proceed without the lock: {}",
            player.message
        );
        assert!(fs::read(&state_path)
            .expect("state")
            .starts_with(b"UNKOST25"));
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_backup_and_temp_paths_are_bounded_for_long_state_basenames() {
        let dir = std::env::temp_dir().join(format!("unko-suffix-long-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join(format!("{}.state", "a".repeat(240)));
        assert!(
            state_path
                .file_name()
                .expect("state file name")
                .to_string_lossy()
                .len()
                < 255
        );

        let long_candidates = [
            legacy_backup_path(&state_path, 0),
            legacy_backup_path(&state_path, 10),
            exit_temp_stage_path(&state_path, 0),
            exit_temp_stage_path(&state_path, 10),
        ];
        for (path, marker) in [
            (&long_candidates[0], ".legacy"),
            (&long_candidates[1], ".legacy.10"),
            (&long_candidates[2], ".tmpdir"),
            (&long_candidates[3], ".tmpdir.10"),
        ] {
            assert_eq!(path.parent(), state_path.parent());
            let name = path
                .file_name()
                .expect("candidate file name")
                .to_string_lossy()
                .into_owned();
            assert!(name.len() <= 255, "basename too long: {name}");
            assert!(name.ends_with(marker), "missing {marker} in {name}");
        }
        let staged_temp = exit_temp_path(&state_path, 10);
        assert_eq!(
            staged_temp.parent(),
            Some(exit_temp_stage_path(&state_path, 10).as_path()),
            "staged temp must live inside its staging directory"
        );
        assert_eq!(
            staged_temp.file_name(),
            Some(std::ffi::OsStr::new("tmp")),
            "staged temp file name must stay bounded"
        );
        for i in 0..long_candidates.len() {
            for j in (i + 1)..long_candidates.len() {
                assert_ne!(
                    long_candidates[i], long_candidates[j],
                    "suffix candidates must stay distinct"
                );
            }
        }
        let other = dir.join(format!("{}.state", "b".repeat(240)));
        assert_ne!(
            legacy_backup_path(&state_path, 10),
            legacy_backup_path(&other, 10),
            "different source basenames must hash differently"
        );
        // The bounded/hashed names round-trip through ordinary filesystem use.
        for (index, path) in long_candidates.iter().enumerate() {
            let payload = format!("payload {index}");
            fs::write(path, payload.as_bytes()).expect("write candidate");
            assert_eq!(fs::read(path).expect("read candidate"), payload.as_bytes());
            fs::remove_file(path).expect("remove candidate");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_lock_path_is_bounded_for_long_state_basenames() {
        let dir = std::env::temp_dir().join(format!("unko-lock-long-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let state_path = dir.join(format!("{}.NES.slot0.state", "a".repeat(190)));
        let lock_path = legacy_lock_path(&state_path);
        assert_eq!(lock_path.parent(), state_path.parent());
        let lock_name = lock_path
            .file_name()
            .expect("lock file name")
            .to_string_lossy()
            .into_owned();
        assert!(
            lock_name.len() < 40,
            "lock basename must stay bounded: {lock_name}"
        );
        assert!(lock_name.len() <= 255);
        assert!(
            legacy_lock_path(&dir.join(format!("{}.state", "a".repeat(240))))
                .file_name()
                .expect("lock file name")
                .to_string_lossy()
                .len()
                < 40,
            "a state basename whose old lock suffix exceeded 255 must still be bounded"
        );
        let lock = RecoveryLock::acquire_writer(&state_path)
            .expect("bounded lock path acquires")
            .expect("lock is held");
        assert!(lock_path.is_file(), "lock file created at bounded path");
        drop(lock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_lock_path_is_stable_across_state_creation_and_case() {
        let dir = std::env::temp_dir().join(format!("unko-lock-identity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let upper = SlotStore::new(&dir, "Game.nes", "Core");
        let lower = SlotStore::new(&dir, "game.nes", "core");

        // Missing state: both case aliases share one folded lock path.
        assert_eq!(
            legacy_lock_path(&upper.state_path(0)),
            legacy_lock_path(&lower.state_path(0)),
            "missing case aliases must share one lock"
        );
        let lock_before_create = legacy_lock_path(&upper.state_path(0));

        // Creating a mixed-case state file must not change the lock identity.
        fs::write(upper.state_path(0), b"UNKOST25 upper").expect("upper state");
        assert_eq!(
            legacy_lock_path(&upper.state_path(0)),
            lock_before_create,
            "lock path must stay identical before and after state creation"
        );
        assert_eq!(
            legacy_lock_path(&upper.state_path(0)),
            legacy_lock_path(&lower.state_path(0)),
            "case-distinct existing files may share one lock"
        );

        // Sharing a lock never weakens exclusion: a lock held through one
        // spelling blocks the other spelling too.
        let held = RecoveryLock::acquire(&upper.state_path(0)).expect("hold upper lock");
        let err = RecoveryLock::acquire_writer(&lower.state_path(0))
            .expect_err("case alias must not bypass a held lock");
        assert!(err.contains("recovery already in progress"), "err: {err}");
        drop(held);

        // Distinct lowercase state names keep distinct locks.
        let other = SlotStore::new(&dir, "other.nes", "core");
        assert_ne!(
            legacy_lock_path(&upper.state_path(0)),
            legacy_lock_path(&other.state_path(0)),
            "distinct lowercase state names must keep distinct locks"
        );

        // Marker identity remains canonical-when-exists and separate from the
        // lock identity; on a case-sensitive filesystem these differ.
        let same_file = match (
            fs::canonicalize(upper.state_path(0)),
            fs::canonicalize(lower.state_path(0)),
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if !same_file {
            assert_ne!(
                upper.cleanup_marker_path(0),
                lower.cleanup_marker_path(0),
                "marker identity must still distinguish case-separated existing states"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_refuses_symlink_legacy_active_state() {
        use std::os::unix::fs::symlink;

        let (dir, mut player) = debug_player("exit-evict-symlink");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let target = dir.join("legacy-target.dat");
        fs::write(&target, &legacy).expect("symlink target");
        fs::remove_file(&state_path).expect("remove regular state");
        symlink(&target, &state_path).expect("symlink active state");

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains("symlink"),
            "message: {}",
            player.message
        );
        assert!(
            fs::symlink_metadata(&state_path)
                .expect("state entry")
                .file_type()
                .is_symlink(),
            "symlink must be left in place"
        );
        assert_eq!(fs::read(&target).expect("target"), legacy);
        assert_eq!(fs::read(store.thumb_path(0)).expect("thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("meta"), meta);
        assert!(!store.has_cleanup_marker(0));
        for attempt in 0..4 {
            assert!(!legacy_backup_path(&state_path, attempt).exists());
            assert!(!legacy_backup_path(&store.thumb_path(0), attempt).exists());
            assert!(!legacy_backup_path(&store.meta_path(0), attempt).exists());
            assert!(exit_temp_absent(&state_path, attempt));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_refuses_symlink_legacy_sidecar_before_backups() {
        use std::os::unix::fs::symlink;

        let (dir, mut player) = debug_player("exit-evict-symlink-sidecar");
        let (legacy, _thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        let target = dir.join("outside-sidecar-target.dat");
        let target_bytes: Vec<u8> = (0..(SIDECAR_FINGERPRINT_MAX_BYTES + 1024))
            .map(|i| (i % 251) as u8)
            .collect();
        fs::write(&target, &target_bytes).expect("symlink sidecar target");
        fs::remove_file(&thumb_path).expect("remove regular thumb");
        symlink(&target, &thumb_path).expect("symlink legacy thumb sidecar");

        assert!(
            !player.save_exit_checkpoint_evicting_legacy_active_slot(),
            "symlink sidecar must abort takeover"
        );
        assert!(
            player.message.contains("legacy state kept")
                && player.message.contains("legacy sidecar")
                && player.message.contains("symlink"),
            "message must name the legacy sidecar refusal: {}",
            player.message
        );
        assert_eq!(fs::read(&state_path).expect("legacy state intact"), legacy);
        assert_eq!(fs::read(&meta_path).expect("meta intact"), meta);
        assert!(
            fs::symlink_metadata(&thumb_path)
                .expect("thumb entry")
                .file_type()
                .is_symlink(),
            "symlink sidecar must be left in place"
        );
        assert_eq!(
            fs::read(&target).expect("symlink target intact"),
            target_bytes,
            "target of symlink sidecar must remain untouched"
        );
        assert!(!store.has_cleanup_marker(0), "no cleanup marker");
        for attempt in 0..4 {
            assert!(!legacy_backup_path(&state_path, attempt).exists());
            assert!(!legacy_backup_path(&thumb_path, attempt).exists());
            assert!(!legacy_backup_path(&meta_path, attempt).exists());
            assert!(exit_temp_absent(&state_path, attempt));
        }
        // No staged exit temp or staging directory may remain in the slot dir.
        let leftovers: Vec<_> = fs::read_dir(&player.save_dir)
            .expect("read save dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmpdir") || name.contains(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no exit temp or staging dir may remain: {leftovers:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_refuses_oversized_legacy_sidecar_before_backups() {
        let (dir, mut player) = debug_player("exit-evict-oversized-sidecar");
        let (legacy, _thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        {
            let file = fs::File::create(&thumb_path).expect("oversized thumb");
            file.set_len(SIDECAR_FINGERPRINT_MAX_BYTES + 1)
                .expect("set sparse oversized thumb length");
        }

        assert!(
            !player.save_exit_checkpoint_evicting_legacy_active_slot(),
            "oversized sidecar must abort takeover"
        );
        assert!(
            player.message.contains("legacy sidecar too large")
                && player.message.contains("fingerprint limit"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(&state_path).expect("legacy state intact"), legacy);
        assert_eq!(
            fs::metadata(&thumb_path).expect("thumb metadata").len(),
            SIDECAR_FINGERPRINT_MAX_BYTES + 1,
            "oversized legacy thumb must remain untouched"
        );
        assert_eq!(fs::read(&meta_path).expect("meta intact"), meta);
        assert!(
            !store.has_cleanup_marker(0),
            "oversized sidecar must not publish a cleanup marker"
        );
        for attempt in 0..4 {
            assert!(!legacy_backup_path(&state_path, attempt).exists());
            assert!(!legacy_backup_path(&thumb_path, attempt).exists());
            assert!(!legacy_backup_path(&meta_path, attempt).exists());
            assert!(exit_temp_absent(&state_path, attempt));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_accepts_ordinary_thumbnail_sidecar() {
        let (dir, mut player) = debug_player("exit-evict-ordinary-thumb");
        let (legacy, _thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let thumb = vec![0xA5u8; 64 * 60 * 4];
        assert_eq!(thumb.len(), 15_360);
        fs::write(store.thumb_path(0), &thumb).expect("ordinary thumb");

        assert!(
            player.save_exit_checkpoint_evicting_legacy_active_slot(),
            "ordinary thumbnail must not block takeover: {}",
            player.message
        );
        assert!(
            fs::read(store.state_path(0))
                .expect("state")
                .starts_with(b"UNKOST25"),
            "new checkpoint must be published"
        );
        assert_eq!(
            fs::read(legacy_backup_path(&store.state_path(0), 0)).expect("state backup"),
            legacy
        );
        assert_eq!(
            fs::read(legacy_backup_path(&store.thumb_path(0), 0)).expect("thumb backup"),
            thumb
        );
        assert_eq!(
            fs::read(legacy_backup_path(&store.meta_path(0), 0)).expect("meta backup"),
            meta
        );
        if sync_parent_dir_supported() {
            assert!(!store.thumb_path(0).exists(), "legacy thumb cleaned");
            assert!(!store.meta_path(0).exists(), "legacy meta cleaned");
            assert!(!store.has_cleanup_marker(0));
            assert!(
                player.message.contains("legacy slot backed up to"),
                "message: {}",
                player.message
            );
        } else {
            assert_eq!(
                fs::read(store.thumb_path(0)).expect("thumb retained"),
                thumb,
                "sidecars must be retained when directory sync is unsupported"
            );
            assert_eq!(
                fs::read(store.meta_path(0)).expect("meta retained"),
                meta,
                "sidecars must be retained when directory sync is unsupported"
            );
            assert!(
                store.has_cleanup_marker(0),
                "cleanup marker must be kept so readers hide the legacy sidecars"
            );
            assert!(
                player.message.contains("sidecar cleanup deferred"),
                "message must report deferred cleanup: {}",
                player.message
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_defers_sidecar_cleanup_when_dir_sync_unsupported() {
        let (dir, mut player) = debug_player("exit-evict-no-dirsync");
        let (_legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();

        assert!(player
            .save_exit_checkpoint_evicting_legacy_active_slot_with_hooks_and_backup_and_support(
                &|_| {},
                &|_| {},
                &copy_new_backup,
                false,
                None,
            ));
        assert!(
            fs::read(store.state_path(0))
                .expect("state")
                .starts_with(b"UNKOST25"),
            "new checkpoint must be published"
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            thumb,
            "sidecars must be retained when directory sync is unsupported"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            meta,
            "sidecars must be retained when directory sync is unsupported"
        );
        assert!(
            store.has_cleanup_marker(0),
            "cleanup marker must be kept so readers hide the legacy sidecars"
        );
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));
        assert!(
            player.message.contains("Saved exit state slot"),
            "message: {}",
            player.message
        );
        assert!(
            player.message.contains("sidecar cleanup deferred"),
            "message must report deferred cleanup: {}",
            player.message
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn save_state_new_slot_outcome_distinguishes_write_failure_from_full_slots() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("save-new-slot-outcome");
        assert!(player.save_state(0), "occupy slot 0");
        for slot in 1..SLOT_COUNT {
            fs::write(player.state_path(slot), b"occupied").expect("fill slot");
        }
        assert_eq!(
            player.save_state_new_slot_outcome(),
            NewSlotOutcome::NoEmptySlot,
            "all slots occupied must report NoEmptySlot"
        );
        fs::remove_file(player.state_path(1)).expect("free slot 1");
        let original_mode = fs::metadata(&player.save_dir)
            .expect("save dir metadata")
            .permissions()
            .mode()
            & 0o777;
        fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(0o555))
            .expect("chmod save dir");
        let probe = player.save_dir.join("write-probe");
        if fs::File::create(&probe).is_ok() {
            // Root or an equivalent capability can still create files.
            let _ = fs::remove_file(&probe);
            let _ =
                fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        assert_eq!(
            player.save_state_new_slot_outcome(),
            NewSlotOutcome::WriteFailed,
            "empty slot write failure must report WriteFailed"
        );
        assert!(
            player.message.starts_with("state write:"),
            "message: {}",
            player.message
        );
        assert!(!player.state_path(1).exists());
        let _ = fs::set_permissions(&player.save_dir, fs::Permissions::from_mode(original_mode));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_empty_slot_write_residue_does_not_authorize_takeover() {
        let (dir, mut player) = debug_player("failed-empty-slot-residue");
        let (legacy, _thumb, _meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let empty = store.state_path(1);
        fs::remove_file(&empty).expect("free slot 1");

        let err = match create_new_slot_state_with_writer(&empty, b"partial state", |file, _| {
            file.write_all(b"partial").expect("write partial artifact");
            Err(std::io::Error::other("injected empty-slot write failure"))
        }) {
            Ok(()) => panic!("injected write failure must fail"),
            Err(err) => err,
        };
        match err {
            CreateSlotError::Io(err) => assert!(
                err.to_string()
                    .contains("injected empty-slot write failure"),
                "err: {err}"
            ),
            CreateSlotError::Taken => panic!("expected injected IO failure, not Taken"),
        }
        assert!(
            !empty.exists(),
            "failed empty-slot write must remove its partial artifact"
        );

        // The locked exit-checkpoint recheck sees the empty slot and refuses
        // to displace the legacy active checkpoint.
        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains("another slot is available"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(store.state_path(0)).expect("legacy state"), legacy);

        // Recovery saves into the still-empty slot instead of reporting full.
        assert_eq!(
            player.save_state_new_slot_outcome(),
            NewSlotOutcome::Saved(1)
        );
        assert_eq!(
            fs::read(store.state_path(0)).expect("legacy state after empty-slot save"),
            legacy
        );

        // A genuinely occupied set still permits the legacy takeover fallback.
        player.slot = 0;
        assert!(player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(fs::read(store.state_path(0))
            .expect("published state")
            .starts_with(b"UNKOST25"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_normal_save_residue_does_not_authorize_takeover() {
        let (dir, mut player) = debug_player("failed-normal-save-residue");
        let (legacy, _thumb, _meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let empty = store.state_path(1);
        fs::remove_file(&empty).expect("free slot 1");

        let err =
            match write_slot_state_with_writer(&empty, b"UNKOST25 partial state", |file, bytes| {
                file.write_all(&bytes[..8]).expect("write partial state");
                Err(std::io::Error::other("injected ordinary save failure"))
            }) {
                Ok(()) => panic!("injected ordinary save failure must fail"),
                Err(err) => err,
            };
        match err {
            SlotWriteError::Io(err) => assert!(
                err.to_string().contains("injected ordinary save failure"),
                "err: {err}"
            ),
            SlotWriteError::Conflict => panic!("expected IO failure, not Conflict"),
        }
        assert!(
            !empty.exists(),
            "failed ordinary NES save must remove its created partial artifact"
        );

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(
            player.message.contains("another slot is available"),
            "message: {}",
            player.message
        );
        assert_eq!(fs::read(store.state_path(0)).expect("legacy state"), legacy);

        assert_eq!(
            player.save_state_new_slot_outcome(),
            NewSlotOutcome::Saved(1)
        );
        assert_eq!(
            fs::read(store.state_path(0)).expect("legacy state after free-slot save"),
            legacy
        );

        // Genuinely occupied slots still permit the legacy takeover fallback.
        player.slot = 0;
        assert!(player.save_exit_checkpoint_evicting_legacy_active_slot());
        assert!(fs::read(store.state_path(0))
            .expect("published state")
            .starts_with(b"UNKOST25"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_state_new_slot_holds_candidate_lock_and_retries_after_release() {
        let (dir, mut player) = debug_player("save-new-slot-lock");
        let store = player.slots();
        for slot in 1..SLOT_COUNT {
            fs::write(store.state_path(slot), b"occupied").expect("fill slot");
        }
        let held = RecoveryLock::acquire(&store.state_path(0)).expect("hold only free slot");
        assert_eq!(
            player.save_state_new_slot_outcome(),
            NewSlotOutcome::WriteFailed,
            "a locked free slot must not be reported as saved"
        );
        assert!(
            player.message.starts_with("state write:"),
            "message: {}",
            player.message
        );
        assert!(
            player.message.contains("recovery already in progress"),
            "message: {}",
            player.message
        );
        assert!(
            !store.state_path(0).exists(),
            "locked slot must not be left with a partial state"
        );
        drop(held);
        assert_eq!(
            player.save_state_new_slot_outcome(),
            NewSlotOutcome::Saved(0),
            "save must succeed after the writer lock is released"
        );
        assert!(fs::read(store.state_path(0))
            .expect("saved state")
            .starts_with(b"UNKOST25"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_state_new_slot_retries_contention_until_short_lock_releases() {
        let (dir, mut player) = debug_player("save-new-slot-lock-release");
        let store = player.slots();
        for slot in 1..SLOT_COUNT {
            fs::write(store.state_path(slot), b"occupied").expect("fill slot");
        }
        let held = RecoveryLock::acquire(&store.state_path(0)).expect("hold only free slot");
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(held);
        });
        assert_eq!(
            player.save_state_new_slot_outcome(),
            NewSlotOutcome::Saved(0),
            "a shortly released writer lock must allow the save to complete"
        );
        release.join().expect("release thread");
        assert!(fs::read(store.state_path(0))
            .expect("saved state")
            .starts_with(b"UNKOST25"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn thumbnail_hides_sidecars_while_cleanup_pending_and_ordinary_stays_visible() {
        let (dir, mut player) = debug_player("thumbnail-pending-cleanup");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("legacy thumb");
        store
            .write_cleanup_marker(
                0,
                b"UNKOST25",
                &fs::read(store.state_path(0)).expect("saved state"),
            )
            .expect("marker");
        assert!(
            player.thumbnail(0).is_none(),
            "pending cleanup must hide the legacy thumbnail"
        );
        assert!(player.save_state(1), "second slot save");
        assert!(
            player.thumbnail(1).is_some(),
            "ordinary thumbnail must stay visible"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn retarget_cleanup_marker_moves_old_path_without_overwrite() {
        let dir = std::env::temp_dir().join(format!("unko-retarget-marker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let old_path = dir.join(".unko-slot-old.cleanup");
        let new_path = dir.join(".unko-slot-new.cleanup");
        let state_path = dir.join("game.core.slot0.state");
        fs::write(&old_path, b"marker bytes").expect("old marker");

        // Same path and an absent source are no-ops.
        assert!(!retarget_cleanup_marker(&old_path, &old_path, &state_path).expect("same path"));
        assert!(!retarget_cleanup_marker(&new_path, &old_path, &state_path).expect("missing old"));
        // A malformed marker keeps the previous byte-for-byte move.
        assert!(retarget_cleanup_marker(&old_path, &new_path, &state_path).expect("retarget"));
        assert!(!old_path.exists());
        assert_eq!(fs::read(&new_path).expect("new marker"), b"marker bytes");
        // A destination already occupied is refused without overwriting or
        // removing the source.
        fs::write(&old_path, b"next marker").expect("old marker 2");
        let err = retarget_cleanup_marker(&old_path, &new_path, &state_path)
            .expect_err("existing destination must not be overwritten");
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&new_path).expect("dest"), b"marker bytes");
        assert_eq!(fs::read(&old_path).expect("source"), b"next marker");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retarget_cleanup_marker_recomputes_state_identity_for_published_state() {
        let dir =
            std::env::temp_dir().join(format!("unko-retarget-identity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let old_path = dir.join(".unko-slot-old.cleanup");
        let new_path = dir.join(".unko-slot-new.cleanup");
        let state_path = dir.join("game.core.slot0.state");
        fs::write(&state_path, b"UNKOST25 published").expect("state");

        // Craft a complete marker payload recording the pre-publish identity
        // with one thumb and one meta fingerprint present.
        let old_identity: u64 = 0x1122_3344_5566_7788;
        let published_len: u64 = 18;
        let published_hash: u64 = 0x0102_0304_0506_0708;
        let thumb_len: u64 = 4;
        let thumb_hash: u64 = 0x1111_2222_3333_4444;
        let mut payload = Vec::new();
        payload.extend_from_slice(b"UNKOST25");
        payload.push(0x03); // thumb + meta present
        payload.extend_from_slice(&old_identity.to_le_bytes());
        payload.extend_from_slice(&published_len.to_le_bytes());
        payload.extend_from_slice(&published_hash.to_le_bytes());
        payload.extend_from_slice(&thumb_len.to_le_bytes());
        payload.extend_from_slice(&thumb_hash.to_le_bytes());
        payload.extend_from_slice(&0u64.to_le_bytes());
        payload.extend_from_slice(&0u64.to_le_bytes());
        assert_eq!(payload.len(), 65);
        fs::write(&old_path, &payload).expect("old marker");

        assert!(retarget_cleanup_marker(&old_path, &new_path, &state_path).expect("retarget"));
        assert!(!old_path.exists());
        let moved = fs::read(&new_path).expect("new marker");
        assert_eq!(moved.len(), 65);
        assert_eq!(&moved[..8], b"UNKOST25");
        let (expected_identity, folded) = crate::slots::marker_state_identity_hash(&state_path);
        assert_eq!(moved[8] & 0x03, 0x03, "sidecar presence flags preserved");
        assert_eq!(
            moved[8] & 0x04 != 0,
            folded,
            "folded-identity bit must match the filesystem"
        );
        assert_eq!(moved[8] & !0x07, 0, "no unknown marker flags");
        let identity = u64::from_le_bytes(moved[9..17].try_into().expect("identity bytes"));
        assert_eq!(
            identity, expected_identity,
            "identity recomputed from the post-publish state path"
        );
        assert_ne!(identity, old_identity);
        assert_eq!(
            u64::from_le_bytes(moved[17..25].try_into().expect("published len")),
            published_len
        );
        assert_eq!(
            u64::from_le_bytes(moved[25..33].try_into().expect("published hash")),
            published_hash
        );
        assert_eq!(
            u64::from_le_bytes(moved[33..41].try_into().expect("thumb len")),
            thumb_len
        );
        assert_eq!(
            u64::from_le_bytes(moved[41..49].try_into().expect("thumb hash")),
            thumb_hash
        );
        // Existing destination is still refused without touching source.
        fs::write(&old_path, &payload).expect("old marker 2");
        let err = retarget_cleanup_marker(&old_path, &new_path, &state_path)
            .expect_err("existing payload destination must not be overwritten");
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&new_path).expect("dest"), moved);
        assert_eq!(fs::read(&old_path).expect("source"), payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reconcile_pending_slot_cleanups_handles_interrupted_takeover() {
        let (dir, player) = debug_player("reconcile-pending-cleanup");
        let store = player.slots();
        // Process stopped after publish before sidecar cleanup: published
        // state, marker and legacy sidecars must reconcile to just the state.
        fs::write(store.state_path(0), b"UNKOST25 published").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 published")
            .expect("marker");
        reconcile_pending_slot_cleanups(&store);
        assert!(store.state_path(0).exists());
        if sync_parent_dir_supported() {
            assert!(!store.thumb_path(0).exists());
            assert!(!store.meta_path(0).exists());
            assert!(!store.has_cleanup_marker(0));
        } else {
            assert!(store.thumb_path(0).exists());
            assert!(store.meta_path(0).exists());
            assert!(
                store.has_cleanup_marker(0),
                "unsupported directory sync defers published cleanup"
            );
            assert!(store.pending_cleanup_hides_thumb(0));
            assert!(store.pending_cleanup_hides_meta(0));
        }

        // Process stopped before publish: the legacy state and sidecars stay.
        fs::write(store.state_path(1), b"UNKOST24 legacy").expect("legacy state");
        fs::write(store.thumb_path(1), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(1), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(1, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        reconcile_pending_slot_cleanups(&store);
        assert!(store.state_path(1).exists());
        assert!(store.thumb_path(1).exists());
        assert!(store.meta_path(1).exists());
        assert!(!store.has_cleanup_marker(1));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reconcile_pending_slot_cleanups_finds_raw_marker_after_mixed_case_state_disappears() {
        let dir =
            std::env::temp_dir().join(format!("unko-reconcile-mixed-raw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let store = SlotStore::new(&dir, "Game.nes", "Core");
        fs::write(store.state_path(0), b"UNKOST25 checkpoint").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        fs::remove_file(store.state_path(0)).expect("remove state");
        if marker != store.cleanup_marker_path(0) {
            assert!(
                !store.has_cleanup_marker(0),
                "primary folded path no longer finds the raw-spelling marker"
            );
            reconcile_pending_slot_cleanups(&store);
            assert!(
                !marker.exists(),
                "startup prefilter must reconcile the raw-spelling marker"
            );
            assert!(
                !store.thumb_path(0).exists(),
                "absent-state reconciliation must not leave surviving legacy sidecars"
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn malformed_cleanup_marker_over_current_state_does_not_block_save() {
        let (dir, mut player) = debug_player("malformed-marker-current-save");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let marker = store.cleanup_marker_path(0);
        store
            .write_cleanup_marker(0, b"UNK", &fs::read(store.state_path(0)).expect("state"))
            .expect("short marker");
        // A backup-looking sibling name must not make the malformed marker
        // block saves or trigger retirement.
        let mut legacy_backup = store.state_path(0).into_os_string();
        legacy_backup.push(".legacy");
        let legacy_backup = std::path::PathBuf::from(legacy_backup);
        fs::write(&legacy_backup, b"UNKOST24 legacy").expect("backup-looking sibling");
        assert!(
            !store
                .reconcile_cleanup_marker(0)
                .expect("malformed marker over current-format state is ignored"),
            "ignored malformed marker is not a pending cleanup"
        );
        assert!(marker.exists(), "ignored marker stays in place");
        assert!(
            legacy_backup.exists(),
            "backup-looking sibling stays in place"
        );

        assert!(
            player.save_state(0),
            "save must succeed with ignored malformed marker: {}",
            player.message
        );
        assert!(marker.exists(), "ignored marker stays untouched after save");
        assert!(store.state_path(0).exists());
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_state_reconciles_pending_cleanup_marker_before_sidecars() {
        let (dir, mut player) = debug_player("save-reconcile-cleanup-marker");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        // Simulate an interrupted takeover: published state, cleanup marker
        // and stale legacy sidecars.
        fs::write(store.thumb_path(0), b"legacy thumb").expect("legacy thumb");
        fs::write(
            store.meta_path(0),
            b"# Unko save-state metadata\nname=Legacy\nframe=1\nsaved=2\n",
        )
        .expect("legacy meta");
        store
            .write_cleanup_marker(
                0,
                b"UNKOST25",
                &fs::read(store.state_path(0)).expect("saved state"),
            )
            .expect("marker");
        assert_eq!(store.read_meta(0).name, "Slot 0");

        assert!(
            player.save_state(0),
            "save must reconcile: {}",
            player.message
        );
        if sync_parent_dir_supported() {
            assert!(!store.has_cleanup_marker(0), "marker must be gone");
        } else {
            assert!(
                store.has_cleanup_marker(0),
                "unsupported directory sync retains the marker for later cleanup"
            );
        }
        assert!(store.thumb_path(0).exists(), "fresh thumb must remain");
        assert_ne!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb",
            "fresh thumb must replace legacy thumb"
        );
        assert_eq!(store.read_meta(0).name, "Slot 0");
        assert!(store.info(0).has_thumb, "fresh thumbnail must be visible");
        assert!(
            !store.pending_cleanup_hides_thumb(0) && !store.pending_cleanup_hides_meta(0),
            "fresh sidecars stay visible under a retained marker"
        );

        // A later startup reconciliation must not delete fresh sidecars.
        reconcile_pending_slot_cleanups(&store);
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        assert_eq!(store.read_meta(0).name, "Slot 0");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_state_repairs_empty_state_with_pending_marker() {
        let (dir, mut player) = debug_player("save-repair-empty-state-marker");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("legacy thumb");
        fs::write(
            store.meta_path(0),
            b"# Unko save-state metadata\nname=Legacy\nframe=1\nsaved=2\n",
        )
        .expect("legacy meta");
        let full_state = fs::read(store.state_path(0)).expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", &full_state)
            .expect("marker");
        let marker = store.cleanup_marker_path(0);

        // Simulate an ordinary save interrupted after truncating the state and
        // before writing a complete header.
        fs::write(store.state_path(0), b"").expect("truncated state");
        assert!(store.pending_cleanup_hides_thumb(0));
        assert!(store.pending_cleanup_hides_meta(0));

        assert!(
            player.save_state(0),
            "save must repair an empty state despite pending marker: {}",
            player.message
        );
        assert!(
            !player.message.contains("sidecar update failed"),
            "save message: {}",
            player.message
        );
        assert!(fs::read(store.state_path(0))
            .expect("repaired state")
            .starts_with(b"UNKOST25"));
        assert_eq!(store.read_meta(0).name, "Slot 0");
        assert!(store.info(0).has_thumb);
        assert!(
            marker.exists(),
            "deferred reconciliation must retain the cleanup marker"
        );
        assert!(
            !store.pending_cleanup_hides_thumb(0) && !store.pending_cleanup_hides_meta(0),
            "fresh sidecars stay visible under retained marker"
        );

        if sync_parent_dir_supported() {
            assert!(store
                .reconcile_cleanup_marker(0)
                .expect("reconcile after state repair"));
            assert!(!marker.exists(), "marker retires after repaired save");
            assert!(
                store.thumb_path(0).exists() && store.meta_path(0).exists(),
                "fresh sidecars survive marker retirement"
            );
        } else {
            assert!(!store
                .reconcile_cleanup_marker(0)
                .expect("unsupported sync defers marker"));
            assert!(marker.exists());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn repaired_fresh_thumbnail_with_legacy_fingerprint_survives_by_mtime() {
        let (dir, mut player) = debug_player("save-repair-equal-thumb-fingerprint");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let legacy_thumb = fs::read(store.thumb_path(0)).expect("thumbnail bytes");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("legacy meta");
        let full_state = fs::read(store.state_path(0)).expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", &full_state)
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
        fs::OpenOptions::new()
            .write(true)
            .open(&marker)
            .expect("marker handle")
            .set_modified(old_time)
            .expect("age marker");

        fs::write(store.state_path(0), b"").expect("truncated state");
        assert!(
            player.save_state(0),
            "save must repair an empty state with pending marker: {}",
            player.message
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("fresh thumb"),
            legacy_thumb,
            "fresh thumbnail bytes match the recorded legacy fingerprint"
        );
        assert!(
            !store.pending_cleanup_hides_thumb(0),
            "fresh thumbnail with identical bytes must stay visible because its modification time is newer than the marker (mtime rule)"
        );

        if sync_parent_dir_supported() {
            assert!(store
                .reconcile_cleanup_marker(0)
                .expect("reconcile after repaired equal-fingerprint save"));
            assert_eq!(
                fs::read(store.thumb_path(0)).expect("thumb after reconcile"),
                legacy_thumb,
                "fresh thumbnail with identical bytes must survive reconciliation because its mtime is newer than the marker (mtime rule)"
            );
            assert!(!marker.exists());
        } else {
            assert!(!store
                .reconcile_cleanup_marker(0)
                .expect("unsupported sync defers marker"));
            assert!(marker.exists());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_marker_with_truncated_state_allows_save_repair() {
        let (dir, mut player) = debug_player("malformed-marker-truncated-state");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let state = fs::read(store.state_path(0)).expect("state");
        store
            .write_cleanup_marker(0, b"UNK", &state)
            .expect("malformed trusted marker");
        let marker = store.cleanup_marker_path(0);
        fs::write(store.state_path(0), b"UNK").expect("truncated state header");

        assert!(
            player.save_state(0),
            "save must repair a truncated state with a malformed marker: {}",
            player.message
        );
        assert!(fs::read(store.state_path(0))
            .expect("repaired state")
            .starts_with(b"UNKOST25"));
        assert!(marker.exists(), "malformed marker must remain untouched");
        player.message.clear();
        player.rename_slot(0, "Renamed After Repair");
        assert!(
            player
                .message
                .contains("Renamed slot 0 to Renamed After Repair"),
            "rename message: {}",
            player.message
        );
        assert_eq!(store.read_meta(0).name, "Renamed After Repair");
        let _ = fs::remove_dir_all(&dir);

        // Other state-read I/O errors still propagate with a malformed marker.
        let (dir, mut player) = debug_player("malformed-marker-io-error");
        let store = player.slots();
        fs::create_dir(store.state_path(0)).expect("non-regular state path");
        store
            .write_cleanup_marker(0, b"UNK", b"UNKOST25 partial")
            .expect("malformed trusted marker");
        assert!(!player.save_state(0), "I/O state read error must fail save");
        assert!(
            player.message.contains("cleanup reconciliation"),
            "message: {}",
            player.message
        );
        assert!(store.state_path(0).is_dir());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_slot_reconciles_pending_cleanup_marker_before_meta() {
        let (dir, mut player) = debug_player("rename-reconcile-cleanup-marker");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("legacy thumb");
        fs::write(
            store.meta_path(0),
            b"# Unko save-state metadata\nname=Legacy\nframe=1\nsaved=2\n",
        )
        .expect("legacy meta");
        store
            .write_cleanup_marker(
                0,
                b"UNKOST25",
                &fs::read(store.state_path(0)).expect("saved state"),
            )
            .expect("marker");

        player.rename_slot(0, "Fresh");
        assert_eq!(store.read_meta(0).name, "Fresh");
        if sync_parent_dir_supported() {
            assert!(!store.has_cleanup_marker(0), "marker must be gone");
            assert!(
                !store.thumb_path(0).exists(),
                "legacy thumbnail must be cleaned up"
            );
        } else {
            assert!(
                store.has_cleanup_marker(0),
                "unsupported directory sync retains the marker"
            );
            assert!(
                store.thumb_path(0).exists(),
                "legacy thumbnail is retained for deferred cleanup"
            );
            assert!(
                store.pending_cleanup_hides_thumb(0),
                "retained legacy thumbnail stays hidden"
            );
            assert!(
                !store.pending_cleanup_hides_meta(0),
                "fresh metadata stays visible"
            );
        }
        assert_eq!(
            player.message, "Renamed slot 0 to Fresh",
            "rename must succeed after reconciliation"
        );
        reconcile_pending_slot_cleanups(&store);
        assert_eq!(store.read_meta(0).name, "Fresh");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_and_rename_refuse_when_cleanup_reconciliation_fails() {
        let (dir, mut player) = debug_player("reconcile-failure-refuses-save");
        let store = player.slots();
        fs::create_dir(store.state_path(0)).expect("non-regular state path");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("legacy thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("legacy meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 checkpoint")
            .expect("marker");

        assert!(!player.save_state(0), "save must fail on reconcile error");
        assert!(
            player.message.contains("cleanup reconciliation"),
            "message: {}",
            player.message
        );
        assert!(store.state_path(0).is_dir());
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb"),
            b"legacy thumb"
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta"),
            b"name=Legacy\n"
        );
        assert!(store.has_cleanup_marker(0));
        let _ = fs::remove_dir_all(&dir);

        // A regular state file that cannot be read makes rename reconcile
        // fail after it passes the state-file existence check, proving rename
        // does not ignore the error and write metadata anyway.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let (dir, mut player) = debug_player("reconcile-failure-refuses-rename");
            let store = player.slots();
            assert!(player.save_state(0), "initial save");
            store
                .write_meta(
                    0,
                    &SlotMeta {
                        name: "Original".into(),
                        frame: 5,
                        saved_unix: 6,
                    },
                )
                .expect("original meta");
            let state = fs::read(store.state_path(0)).expect("state");
            store
                .write_cleanup_marker(0, b"UNKOST25", &state)
                .expect("marker");
            let marker = store.cleanup_marker_path(0);
            fs::set_permissions(store.state_path(0), fs::Permissions::from_mode(0o000))
                .expect("chmod unreadable state");
            if fs::File::open(store.state_path(0)).is_ok() {
                // Root or CAP_DAC_OVERRIDE can still read the file.
                let _ = fs::set_permissions(store.state_path(0), fs::Permissions::from_mode(0o600));
                let _ = fs::remove_dir_all(&dir);
                return;
            }

            let original_meta = fs::read(store.meta_path(0)).expect("original meta bytes");
            player.message.clear();
            player.rename_slot(0, "Blocked");
            assert!(
                player.message.contains("cleanup reconciliation"),
                "rename must report reconciliation error: {}",
                player.message
            );
            assert_ne!(
                store.read_meta(0).name,
                "Blocked",
                "failed reconciliation must not write the requested name"
            );
            assert_eq!(
                fs::read(store.meta_path(0)).expect("meta"),
                original_meta,
                "metadata file must remain untouched"
            );
            assert!(marker.exists(), "marker must remain after failed rename");
            assert!(store.state_path(0).is_file());
            let _ = fs::set_permissions(store.state_path(0), fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn untrusted_cleanup_marker_does_not_block_save_and_rename() {
        let (dir, mut player) = debug_player("untrusted-marker-save-rename");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let thumb = fs::read(store.thumb_path(0)).expect("initial thumb");
        let state = fs::read(store.state_path(0)).expect("initial state");

        // A directory at the marker path is untrusted (not a regular owner-only
        // file on Unix) and must not block saving or renaming.
        let marker = store.cleanup_marker_path(0);
        fs::create_dir(&marker).expect("untrusted marker dir");
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(store.read_meta(0).name, "Slot 0");
        assert!(store.info(0).has_thumb, "sidecars stay visible");

        assert!(
            player.save_state(0),
            "untrusted marker must not block save: {}",
            player.message
        );
        assert!(store.state_path(0).exists());
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        assert_eq!(fs::read(store.thumb_path(0)).expect("thumb"), thumb);
        assert_eq!(fs::read(store.state_path(0)).expect("state"), state);
        assert!(
            marker.is_dir(),
            "untrusted marker entry must stay untouched"
        );
        assert!(store.info(0).has_thumb, "sidecars remain visible/retained");

        player.rename_slot(0, "Fresh");
        assert_eq!(player.message, "Renamed slot 0 to Fresh");
        assert_eq!(store.read_meta(0).name, "Fresh");
        assert!(store.thumb_path(0).exists());
        assert!(store.meta_path(0).exists());
        assert!(
            marker.is_dir(),
            "untrusted marker entry must stay untouched"
        );
        assert!(store.info(0).has_thumb, "sidecars remain visible/retained");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_owner_marker_does_not_block_save_and_rename() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, mut player) = debug_player("unreadable-marker-save-rename");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let thumb = fs::read(store.thumb_path(0)).expect("initial thumb");
        let state = fs::read(store.state_path(0)).expect("initial state");

        // An owner-only marker whose owner read/write bits are missing is
        // untrusted from metadata alone, so it must not block save/rename.
        store
            .write_cleanup_marker(0, b"UNKOST25", &state)
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o000)).expect("chmod 000");
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(store.read_meta(0).name, "Slot 0");

        assert!(
            player.save_state(0),
            "unreadable owner marker must not block save: {}",
            player.message
        );
        assert_eq!(fs::read(store.state_path(0)).expect("state"), state);
        assert_eq!(fs::read(store.thumb_path(0)).expect("thumb"), thumb);
        assert!(
            marker.exists(),
            "untrusted marker entry must stay untouched"
        );

        player.rename_slot(0, "Fresh");
        assert_eq!(player.message, "Renamed slot 0 to Fresh");
        assert_eq!(store.read_meta(0).name, "Fresh");
        assert!(
            marker.exists(),
            "untrusted marker entry must stay untouched"
        );
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).expect("restore mode");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_refuses_existing_cleanup_marker_without_truncation() {
        let (dir, mut player) = debug_player("exit-evict-existing-marker");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let marker = store.cleanup_marker_path(0);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let victim = dir.join("marker-victim");
            fs::write(&victim, b"victim bytes must survive").expect("victim");
            symlink(&victim, &marker).expect("symlink marker");
            assert!(
                !player.save_exit_checkpoint_evicting_legacy_active_slot(),
                "takeover must refuse a symlink marker"
            );
            assert_eq!(
                fs::read(&victim).expect("victim"),
                b"victim bytes must survive",
                "symlink target must not be truncated"
            );
            assert!(
                fs::symlink_metadata(&marker)
                    .expect("marker")
                    .file_type()
                    .is_symlink(),
                "marker symlink must remain untouched"
            );
            assert_eq!(fs::read(&state_path).expect("legacy state"), legacy);
            assert_eq!(fs::read(store.thumb_path(0)).expect("thumb"), thumb);
            assert_eq!(fs::read(store.meta_path(0)).expect("meta"), meta);
            assert!(
                player
                    .message
                    .contains("pending cleanup marker already exists"),
                "message: {}",
                player.message
            );
            assert!(
                exit_temp_absent(&state_path, 0),
                "staged temp must be removed on marker refusal"
            );
            fs::remove_file(&marker).expect("remove symlink");
        }

        fs::write(&marker, b"existing marker").expect("regular marker");
        assert!(
            !player.save_exit_checkpoint_evicting_legacy_active_slot(),
            "takeover must refuse an existing regular marker"
        );
        assert_eq!(
            fs::read(&marker).expect("marker"),
            b"existing marker",
            "existing marker must not be truncated or overwritten"
        );
        assert_eq!(fs::read(&state_path).expect("legacy state"), legacy);
        assert_eq!(fs::read(store.thumb_path(0)).expect("thumb"), thumb);
        assert_eq!(fs::read(store.meta_path(0)).expect("meta"), meta);
        assert!(
            player
                .message
                .contains("pending cleanup marker already exists"),
            "message: {}",
            player.message
        );
        assert!(
            exit_temp_absent(&state_path, 0),
            "staged temp must be removed on marker refusal"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn exit_checkpoint_uses_owned_alternate_marker_past_unremovable_untrusted_primary() {
        let (dir, mut player) = debug_player("exit-evict-untrusted-alternate");
        // Ensure the state basename has uppercase letters so the folded
        // caller-spelling alternate marker candidate differs from the primary.
        player.stem = format!("Debug-{}", player.stem);
        let (_legacy, _thumb, _meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let primary = store.cleanup_marker_path(0);
        fs::create_dir(&primary).expect("unremovable untrusted primary marker");
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(store.read_meta(0).name, "Legacy");
        assert!(
            store.info(0).has_thumb,
            "untrusted marker must not hide legacy sidecars"
        );

        assert!(
            player.save_exit_checkpoint_evicting_legacy_active_slot(),
            "takeover must succeed through an owned alternate marker: {}",
            player.message
        );
        assert!(fs::read(&state_path)
            .expect("state")
            .starts_with(b"UNKOST25"));
        assert!(
            primary.is_dir(),
            "untrusted primary marker entry must stay untouched"
        );
        assert!(
            !store.has_cleanup_marker(0),
            "owned alternate marker must be retired after sidecar cleanup"
        );
        assert!(!store.thumb_path(0).exists());
        assert!(!store.meta_path(0).exists());
        assert!(
            player.message.contains("Saved exit state slot"),
            "message: {}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_with_reconciles_pending_cleanup_markers() {
        let dir = std::env::temp_dir().join(format!("unko-start-reconcile-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("debug.nes");
        std::fs::write(&path, debug_nrom()).expect("write rom");
        let entry = crate::library::probe_path(&path)
            .expect("probe")
            .into_iter()
            .next()
            .expect("entry");
        let settings = Settings {
            save_dir: dir.join("saves"),
            ..Settings::default()
        };
        let first =
            Player::start_with(&entry, &settings, GameProperties::default()).expect("start");
        let store = first.slots();
        drop(first);
        fs::write(store.state_path(0), b"UNKOST25 published").expect("state");
        fs::write(store.thumb_path(0), b"legacy thumb").expect("thumb");
        fs::write(store.meta_path(0), b"name=Legacy\n").expect("meta");
        store
            .write_cleanup_marker(0, b"UNKOST25", b"UNKOST25 published")
            .expect("marker");
        let restarted =
            Player::start_with(&entry, &settings, GameProperties::default()).expect("restart");
        let store = restarted.slots();
        assert!(store.state_path(0).exists());
        if sync_parent_dir_supported() {
            assert!(!store.thumb_path(0).exists());
            assert!(!store.meta_path(0).exists());
            assert!(!store.has_cleanup_marker(0));
        } else {
            assert!(store.thumb_path(0).exists());
            assert!(store.meta_path(0).exists());
            assert!(
                store.has_cleanup_marker(0),
                "unsupported directory sync defers startup cleanup"
            );
            assert!(store.pending_cleanup_hides_thumb(0));
            assert!(store.pending_cleanup_hides_meta(0));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_state_named_holds_writer_lock_across_save_and_rename() {
        let (dir, mut player) = debug_player("save-named-lock");
        let store = player.slots();
        let state_path = store.state_path(0);
        let held = RecoveryLock::acquire(&state_path).expect("hold lock");
        assert!(!player.save_state_named(0, "Blocked"));
        assert!(
            player.message.contains("recovery already in progress"),
            "message: {}",
            player.message
        );
        assert!(
            !state_path.exists(),
            "blocked named save must not write state"
        );
        assert!(
            !store.meta_path(0).exists(),
            "blocked named save must not write metadata"
        );
        drop(held);
        assert!(
            player.save_state_named(0, "Named"),
            "named save after release: {}",
            player.message
        );
        assert_eq!(store.read_meta(0).name, "Named");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn held_recovery_lock_blocks_mutating_slot_ops() {
        let (dir, mut player) = debug_player("slot-lock-mutations");
        let store = player.slots();
        let state_path = store.state_path(0);
        // Start from a saved current-format slot so delete/rename have state.
        assert!(player.save_state(0), "initial save");
        let saved = fs::read(&state_path).expect("saved state");
        let thumb = fs::read(store.thumb_path(0)).expect("thumb");
        let meta = fs::read(store.meta_path(0)).expect("meta");

        let held = RecoveryLock::acquire(&state_path).expect("hold lock");
        assert!(!player.save_state(0), "save must refuse while locked");
        assert!(
            player.message.contains("recovery already in progress"),
            "message: {}",
            player.message
        );
        assert_eq!(
            fs::read(&state_path).expect("state after blocked save"),
            saved
        );
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb after blocked save"),
            thumb
        );
        assert_eq!(
            fs::read(store.meta_path(0)).expect("meta after blocked save"),
            meta
        );

        player.delete_state(0);
        assert!(
            player.message.contains("recovery already in progress"),
            "delete message: {}",
            player.message
        );
        assert_eq!(
            fs::read(&state_path).expect("state after blocked delete"),
            saved
        );

        drop(held);
        assert!(player.save_state(0), "save must succeed after lock release");
        assert!(fs::read(store.state_path(0))
            .expect("resaved")
            .starts_with(b"UNKOST25"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_slots_retires_marker_past_full_fixed_tombstone_namespace() {
        let (dir, mut player) = debug_player("clear-slots-full-tombstones");
        let store = player.slots();
        assert!(player.save_state(0), "initial save");
        let state = fs::read(store.state_path(0)).expect("state");
        store
            .write_cleanup_marker(0, b"UNKOST25", &state)
            .expect("marker");
        let marker = store.cleanup_marker_path(0);
        let base_name = marker.file_name().expect("marker file name");
        let mut occupied = Vec::new();
        for attempt in 0..64u32 {
            let mut name = base_name.to_os_string();
            if attempt == 0 {
                name.push(".retiring");
            } else {
                name.push(format!(".retiring.{attempt}"));
            }
            let path = marker.with_file_name(name);
            fs::create_dir(&path).expect("occupy tombstone name");
            occupied.push(path);
        }

        player.clear_slots();
        assert!(
            player.message.contains("Deleted all save-state slots"),
            "message: {}",
            player.message
        );
        assert!(!store.state_path(0).exists());
        match crate::slots::directory_sync_supported_for_test() {
            true => {
                assert!(
                    !player.message.contains("cleanup record retirement pending"),
                    "reserved untrusted tombstone names must not block retirement: {}",
                    player.message
                );
                assert!(!marker.exists(), "marker must retire through fallback name");
            }
            false => {
                assert!(
                    player.message.contains("cleanup record retirement pending"),
                    "message: {}",
                    player.message
                );
                assert!(
                    marker.exists(),
                    "marker must remain pending without directory sync"
                );
            }
        }
        for path in &occupied {
            assert!(
                path.is_dir(),
                "pre-existing untrusted tombstone entries stay untouched"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_sidecar_successor_is_detected_before_cleanup() {
        let (dir, mut player) = debug_player("exit-evict-sidecar-successor");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        let hook = {
            let state_path = state_path.clone();
            let thumb_path = thumb_path.clone();
            let meta_path = meta_path.clone();
            move |_live: &Path| {
                let successor_state = state_path.with_extension("successor-state");
                let successor_thumb = thumb_path.with_extension("successor-thumb");
                let successor_meta = meta_path.with_extension("successor-meta");
                fs::write(&successor_state, b"UNKOST25successor").expect("write successor state");
                fs::write(&successor_thumb, b"successor-thumb").expect("write successor thumb");
                fs::write(&successor_meta, b"successor-meta").expect("write successor meta");
                fs::rename(&successor_state, &state_path).expect("swap successor state");
                fs::rename(&successor_thumb, &thumb_path).expect("swap successor thumb");
                fs::rename(&successor_meta, &meta_path).expect("swap successor meta");
            }
        };

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot_with_hooks(&hook, &|_| {}));
        assert_eq!(
            fs::read(&state_path).expect("successor state stays live"),
            b"UNKOST25successor"
        );
        assert_eq!(
            fs::read(&thumb_path).expect("successor thumb stays live"),
            b"successor-thumb"
        );
        assert_eq!(
            fs::read(&meta_path).expect("successor meta stays live"),
            b"successor-meta"
        );
        assert_eq!(
            fs::read(legacy_backup_path(&state_path, 0)).expect("state backup"),
            legacy
        );
        assert_eq!(
            fs::read(legacy_backup_path(&thumb_path, 0)).expect("thumb backup"),
            thumb
        );
        assert_eq!(
            fs::read(legacy_backup_path(&meta_path, 0)).expect("meta backup"),
            meta
        );
        assert!(
            exit_temp_absent(&state_path, 0),
            "staged checkpoint must be removed when sidecar check refuses publish"
        );
        assert!(
            !store.has_cleanup_marker(0),
            "a pre-publish sidecar abort must not leave a cleanup marker"
        );
        // The lock file name may persist, but the OS-owned lock must be released.
        drop(RecoveryLock::acquire(&state_path).expect("lock must be released"));
        assert!(player.message.contains("sidecar changed before cleanup"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_preserves_concurrent_successor_and_backup() {
        let (dir, mut player) = debug_player("exit-evict-successor");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let successor_path = state_path.with_extension("successor");
        let hook = move |live: &Path| {
            fs::write(&successor_path, b"UNKOST25successor").expect("write successor");
            fs::rename(&successor_path, live).expect("install successor");
        };

        assert!(!player.save_exit_checkpoint_evicting_legacy_active_slot_with(&hook));
        assert_eq!(
            fs::read(&state_path).expect("successor survives"),
            b"UNKOST25successor"
        );
        // A failed publish must not strip the live slot's sidecars either.
        assert_eq!(
            fs::read(store.thumb_path(0)).expect("thumb stays live"),
            thumb
        );
        assert_eq!(fs::read(store.meta_path(0)).expect("meta stays live"), meta);
        let state_backup = legacy_backup_path(&state_path, 0);
        let temp = exit_temp_path(&state_path, 0);
        let temp_stage = exit_temp_stage_path(&state_path, 0);
        assert_eq!(
            fs::read(&state_backup).expect("state backup preserved"),
            legacy
        );
        assert_eq!(
            fs::read(legacy_backup_path(&store.thumb_path(0), 0)).expect("thumb backup"),
            thumb
        );
        assert_eq!(
            fs::read(legacy_backup_path(&store.meta_path(0), 0)).expect("meta backup"),
            meta
        );
        assert!(
            !temp.exists() && !temp_stage.exists(),
            "staged checkpoint and its staging dir must be removed when publish is refused"
        );
        assert!(player.message.contains("changed before publish"));
        assert!(player.message.contains(&state_backup.display().to_string()));
        assert!(
            !player.message.contains(&temp.display().to_string()),
            "refusal message must not report a retained temp checkpoint: {}",
            player.message
        );
        assert!(
            !store.has_cleanup_marker(0),
            "a failed publish must remove its cleanup marker"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_process_stop_before_publish_leaves_sidecars_intact() {
        let (dir, mut player) = debug_player("exit-evict-stop-before-publish");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        let hook = |_live: &Path| {
            // Simulate the process stopping right before the publish step:
            // the legacy state and both sidecars must still be live.
            panic!("simulated process stop before publish");
        };
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            player.save_exit_checkpoint_evicting_legacy_active_slot_with(&hook)
        }));
        assert!(
            stopped.is_err(),
            "hook must stop the takeover before publish"
        );
        assert_eq!(fs::read(&state_path).expect("legacy state intact"), legacy);
        assert_eq!(fs::read(&thumb_path).expect("thumb intact"), thumb);
        assert_eq!(fs::read(&meta_path).expect("meta intact"), meta);
        assert!(
            exit_temp_path(&state_path, 0).exists(),
            "staged checkpoint remains until publish"
        );
        let stage_dir = exit_temp_stage_path(&state_path, 0);
        assert!(
            stage_dir.exists(),
            "staged checkpoint staging dir remains until publish"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&stage_dir)
                .expect("stage metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700, "staging dir left by a stop must be owner-only");
            assert_eq!(mode & 0o077, 0, "staging dir must deny group/other access");
        }
        assert!(
            legacy_backup_path(&state_path, 0).exists(),
            "backup group was created before the stop"
        );
        assert!(
            store.has_cleanup_marker(0),
            "marker must be staged before publish so recovery can reconcile"
        );
        // The process-wide locks are released when the unwind drops them.
        drop(RecoveryLock::acquire(&state_path).expect("slot lock must be released"));
        // Reconciliation after a pre-publish stop discards the marker and
        // leaves the legacy state and sidecars untouched.
        reconcile_pending_slot_cleanups(&store);
        assert!(!store.has_cleanup_marker(0));
        assert_eq!(fs::read(&state_path).expect("legacy state intact"), legacy);
        assert_eq!(fs::read(&thumb_path).expect("thumb intact"), thumb);
        assert_eq!(fs::read(&meta_path).expect("meta intact"), meta);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_checkpoint_post_publish_sidecar_change_keeps_checkpoint_saved() {
        let (dir, mut player) = debug_player("exit-evict-sidecar-after-publish");
        let (legacy, thumb, meta) = fill_slots_with_legacy_active(&mut player);
        let store = player.slots();
        let state_path = store.state_path(0);
        let thumb_path = store.thumb_path(0);
        let meta_path = store.meta_path(0);
        let hook = {
            let thumb_path = thumb_path.clone();
            let meta_path = meta_path.clone();
            move |_live: &Path| {
                // Replace the sidecars after the pre-publish identity check so
                // the post-publish cleanup must leave the successor files.
                let successor_thumb = thumb_path.with_extension("successor-thumb");
                let successor_meta = meta_path.with_extension("successor-meta");
                fs::write(&successor_thumb, b"successor-thumb").expect("write successor thumb");
                fs::write(&successor_meta, b"successor-meta").expect("write successor meta");
                fs::rename(&successor_thumb, &thumb_path).expect("swap successor thumb");
                fs::rename(&successor_meta, &meta_path).expect("swap successor meta");
            }
        };
        assert!(
            player.save_exit_checkpoint_evicting_legacy_active_slot_with(&hook),
            "published checkpoint must stay saved: {}",
            player.message
        );
        assert!(fs::read(&state_path)
            .expect("published checkpoint")
            .starts_with(b"UNKOST25"));
        assert_eq!(
            fs::read(&thumb_path).expect("successor thumb survives"),
            b"successor-thumb"
        );
        assert_eq!(
            fs::read(&meta_path).expect("successor meta survives"),
            b"successor-meta"
        );
        let state_backup = legacy_backup_path(&state_path, 0);
        assert_eq!(fs::read(&state_backup).expect("backup preserved"), legacy);
        assert_eq!(
            fs::read(legacy_backup_path(&thumb_path, 0)).expect("thumb backup"),
            thumb
        );
        assert_eq!(
            fs::read(legacy_backup_path(&meta_path, 0)).expect("meta backup"),
            meta
        );
        if sync_parent_dir_supported() {
            assert!(
                !store.has_cleanup_marker(0),
                "changed sidecars are successors, not pending legacy cleanup"
            );
            assert!(
                player.message.contains("sidecar changed before cleanup"),
                "message: {}",
                player.message
            );
        } else {
            assert!(
                store.has_cleanup_marker(0),
                "unsupported directory sync must keep the marker for later cleanup"
            );
            assert!(
                player.message.contains("sidecar cleanup deferred"),
                "message must report deferred cleanup: {}",
                player.message
            );
        }
        assert!(
            player.message.contains(&state_backup.display().to_string()),
            "message must point to the backup: {}",
            player.message
        );
        assert!(
            player.message.contains("Saved exit state slot"),
            "message must not claim the state is unsaved: {}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_state_new_slot_skips_orphan_sidecars() {
        let (dir, mut player) = debug_player("save-new-slot-orphans");
        assert!(player.save_state(0), "occupy slot 0");
        let store = player.slots();
        let orphan_meta = store.meta_path(1);
        let orphan_thumb = store.thumb_path(1);
        store
            .write_meta(
                1,
                &SlotMeta {
                    name: "Orphan".into(),
                    frame: 7,
                    saved_unix: 1,
                },
            )
            .expect("orphan meta");
        fs::write(&orphan_thumb, b"orphan thumb").expect("orphan thumb");
        assert!(!store.state_path(1).exists());
        let meta_bytes = fs::read(&orphan_meta).expect("meta bytes");

        assert!(player.save_state_new_slot(), "recover into slot 2");
        assert_eq!(player.slot, 2);
        assert!(fs::read(player.state_path(2))
            .expect("slot 2 state")
            .starts_with(b"UNKOST25"));
        assert_eq!(fs::read(&orphan_meta).expect("meta after"), meta_bytes);
        assert_eq!(
            fs::read(&orphan_thumb).expect("thumb after"),
            b"orphan thumb"
        );
        assert!(!player.state_path(1).exists(), "slot 1 stays untouched");
        assert_eq!(player.message, "Saved state slot 2");
        assert!(!player.message.contains("Orphan"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flush_persistent_attempts_all_destinations_after_failures() {
        let dir = std::env::temp_dir().join(format!("unko-flush-all-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::create_dir_all(dir.join("game.sav")).expect("blocking SRAM dir");
        std::fs::create_dir_all(dir.join("datach.eeprom")).expect("blocking EEPROM dir");
        let fds = dir.join("disk.fds");
        let err =
            write_persistent_data(&dir, "game", b"sram", b"eeprom", Some((&fds, b"fds image")))
                .expect_err("directory destinations must fail");
        assert!(err.contains("SRAM write"), "err: {err}");
        assert!(err.contains("Datach EEPROM write"), "err: {err}");
        assert!(err.contains("; "), "errors should be joined: {err}");
        assert!(!err.contains("FDS disk write"), "FDS write must succeed");
        assert_eq!(fs::read(&fds).expect("fds"), b"fds image");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finish_shutdown_stops_recorder_without_rewriting_recovered_state() {
        let (dir, mut player) = debug_player("finish-shutdown");
        player.slot = 0;
        player
            .start_recording(RecordModes {
                wav: true,
                png: false,
                gif: false,
            })
            .expect("start capture");
        assert!(player.recording());
        assert!(player.save_state_new_slot(), "create a recovered slot");
        let saved_path = player.state_path(player.slot);
        let saved = std::fs::read(&saved_path).expect("saved state");
        assert!(saved.starts_with(b"UNKOST25"));
        player.core.run_frame().expect("advance");
        player.finish_shutdown();
        assert!(!player.recording(), "finish_shutdown stops the recorder");
        assert_eq!(
            std::fs::read(&saved_path).expect("state after finish"),
            saved,
            "finish_shutdown must not rewrite the recovered checkpoint"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn create_new_cleanup_keeps_replacement_checkpoint() {
        let dir = std::env::temp_dir().join(format!("unko-create-cleanup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("slot.state");
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .expect("create A");
        fs::remove_file(&path).expect("remove A path");
        fs::write(&path, b"successor").expect("create B");
        remove_created_file_if_same(&file, &path);
        assert!(path.exists(), "successor checkpoint must remain");
        assert_eq!(fs::read(&path).expect("read B"), b"successor");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_slot_state_allows_write_only_non_unko_target() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("unko-write-only-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("slot.state");
        fs::write(&path, b"old").expect("old state");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o200)).expect("chmod 200");
        if fs::File::open(&path).is_ok() {
            // Root or an equivalent capability can still read a write-only
            // file, so this test cannot observe the write-only path.
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        assert!(
            write_slot_state(&path, b"SNES state").is_ok(),
            "write-only non-UNKOST target must be writable"
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("restore mode");
        assert_eq!(fs::read(&path).expect("read"), b"SNES state");
        let _ = fs::remove_dir_all(&dir);
    }

    fn debug_nrom() -> Vec<u8> {
        let prg = 16 * 1024;
        let mut rom = vec![0u8; 16 + prg + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[5] = 1;
        // LDA #$10 / STA $00 / JMP $8005
        rom[16..21].copy_from_slice(&[0xA9, 0x10, 0x85, 0x00, 0x4C]);
        rom[21..23].copy_from_slice(&[0x05, 0x80]);
        let vector = 16 + prg - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        rom
    }

    #[test]
    fn breakpoints_stop_before_the_instruction() {
        let dir = std::env::temp_dir().join("unko-app-debug-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("debug.nes");
        std::fs::write(&path, debug_nrom()).expect("write rom");
        let entry = crate::library::probe_path(&path)
            .expect("probe")
            .into_iter()
            .next()
            .expect("entry");
        let settings = Settings {
            save_dir: dir.join("saves"),
            ..Settings::default()
        };
        let mut player =
            Player::start_with(&entry, &settings, GameProperties::default()).expect("start");

        let view = player.debug_view().expect("debug view");
        assert_eq!(view.cpu.pc, 0x8000);
        assert_eq!(
            view.listing.first().map(|line| line.text.as_str()),
            Some("LDA #$10")
        );

        player.debug.breakpoints.push(0x8002);
        assert_eq!(player.run_to_breakpoint().expect("run"), Some(0x8002));
        let view = player.debug_view().expect("debug view");
        assert_eq!(view.cpu.pc, 0x8002);
        assert_eq!(view.cpu.a, 0x10, "the LDA before the breakpoint executed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn netplay_step_sends_frames_and_rolls_back_a_late_input() {
        let dir = std::env::temp_dir().join(format!("unko-netplay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("netplay.nes");
        std::fs::write(&path, minimal_nrom()).expect("write rom");
        let entry = crate::library::probe_path(&path)
            .expect("probe")
            .into_iter()
            .next()
            .expect("entry");
        let settings = Settings {
            save_dir: dir.join("saves"),
            ..Settings::default()
        };
        let mut player =
            Player::start_with(&entry, &settings, GameProperties::default()).expect("start");
        let (transport, mut peer) = unko_netplay::channel_pair();
        player.start_netplay(Box::new(transport), 8);
        let ctx = egui::Context::default();

        player.step(&ctx, None);
        let (frame, sent, _, _) = player.netplay_stats().expect("netplay");
        assert!(frame >= 1);
        assert_eq!(sent, frame, "one local input per frame");

        // A remote frame-0 input arrives after frame 1; it must roll back.
        peer.send(
            &InputFrame {
                frame: 0,
                player: 1,
                input: InputState::A,
            }
            .encode(),
        )
        .expect("peer send");
        std::thread::sleep(std::time::Duration::from_millis(20));
        player.step(&ctx, None);
        let (frame_after, _, received, rollbacks) = player.netplay_stats().expect("netplay");
        assert!(frame_after > frame);
        assert_eq!(received, 1);
        assert_eq!(rollbacks, 1);
        player.stop_netplay();
        assert!(!player.netplay_active());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejected_state_snapshot_stops_waiting_for_transfer() {
        let rom = minimal_nrom();
        let mut core = unko_nes_host::AccuracyCore::new();
        core.load(&rom, &unko_core::LoadOptions::default())
            .expect("load");
        let mut state = Vec::new();
        core.save_state(&mut state).expect("save state");
        // A snapshot from another build or state format fails to load.
        state[..8].copy_from_slice(b"UNKOSTXX");
        let (transport, mut peer) = unko_netplay::channel_pair();
        let mut netplay = Netplay {
            session: RollbackSession::with_config(SessionConfig {
                local_player: 1,
                ..SessionConfig::default()
            }),
            transport: Box::new(transport),
            sent: 0,
            received: 0,
            rollbacks: 0,
            monitor: DesyncMonitor::default(),
            desync: None,
            last_hash_sent: None,
            reassembler: StateReassembler::default(),
            state_sender: None,
            pending_state: None,
            awaiting_state: true,
            last_error: None,
        };
        assert!(netplay.resyncing());
        assert!(netplay
            .accept_state(&mut core, &state, 12, 0xfeed, 1)
            .is_err());
        assert!(!netplay.awaiting_state);
        assert!(!netplay.resyncing(), "failed load must stop waiting");
        assert_eq!(netplay.frame(), 0, "failed load must not resync history");
        assert!(peer.recv().expect("recv").is_none(), "no ack on failure");
    }

    #[test]
    fn state_transfer_keeps_sender_timeline_until_matching_ack() {
        let rom = minimal_nrom();
        let mut core = unko_nes_host::AccuracyCore::new();
        core.load(&rom, &unko_core::LoadOptions::default())
            .expect("load");
        let (transport, _peer) = unko_netplay::channel_pair();
        let mut netplay = Netplay {
            session: RollbackSession::with_config(SessionConfig::default()),
            transport: Box::new(transport),
            sent: 0,
            received: 0,
            rollbacks: 0,
            monitor: DesyncMonitor::default(),
            desync: None,
            last_hash_sent: None,
            reassembler: StateReassembler::default(),
            state_sender: None,
            pending_state: None,
            awaiting_state: false,
            last_error: None,
        };
        for _ in 0..3 {
            netplay.session.step(&mut core, [0; 4]).expect("step");
        }
        let frame_before = netplay.frame();
        assert_eq!(frame_before, 3);
        let mut live_before = Vec::new();
        core.save_state(&mut live_before).expect("save live");
        let (snapshot_frame, snapshot) = netplay.session.transfer_snapshot().expect("snapshot");
        assert!(snapshot_frame < frame_before);

        assert!(netplay
            .start_state_transfer(&mut core)
            .expect("start transfer"));
        assert_eq!(netplay.frame(), frame_before, "sender timeline untouched");
        let mut live_after = Vec::new();
        core.save_state(&mut live_after).expect("save live");
        assert_eq!(live_after, live_before, "live core state untouched");
        let checksum = netplay.state_sender.as_ref().expect("sender").checksum();
        assert!(netplay.resyncing());
        assert_eq!(
            netplay.pending_state.as_ref().map(|(f, _)| *f),
            Some(snapshot_frame)
        );

        // A mismatched acknowledgement must change nothing.
        let wrong = StateAck {
            frame: snapshot_frame,
            checksum: checksum ^ 1,
            player: 1,
        };
        assert!(!netplay.handle_ack(&mut core, wrong).expect("ack"));
        assert_eq!(netplay.frame(), frame_before);
        assert!(netplay.state_sender.is_some());
        assert!(netplay.resyncing());

        // The matching acknowledgement applies the snapshot and clears the send.
        let ack = StateAck {
            frame: snapshot_frame,
            checksum,
            player: 1,
        };
        assert!(netplay.handle_ack(&mut core, ack).expect("ack"));
        assert_eq!(
            netplay.frame(),
            snapshot_frame,
            "timeline resumes at snapshot"
        );
        let mut restored = Vec::new();
        core.save_state(&mut restored).expect("save restored");
        assert_eq!(restored, snapshot, "snapshot loaded into the core");
        assert!(netplay.state_sender.is_none());
        assert!(netplay.pending_state.is_none());
        assert!(!netplay.resyncing());
    }

    #[test]
    fn state_ack_keeps_remote_input_received_on_the_resumed_timeline() {
        let rom = minimal_nrom();
        let mut core = unko_nes_host::AccuracyCore::new();
        core.load(&rom, &unko_core::LoadOptions::default())
            .expect("load");
        let (transport, _peer) = unko_netplay::channel_pair();
        let mut netplay = Netplay {
            session: RollbackSession::with_config(SessionConfig::default()),
            transport: Box::new(transport),
            sent: 0,
            received: 0,
            rollbacks: 0,
            monitor: DesyncMonitor::default(),
            desync: None,
            last_hash_sent: None,
            reassembler: StateReassembler::default(),
            state_sender: None,
            pending_state: None,
            awaiting_state: false,
            last_error: None,
        };
        for frame in 0..3u32 {
            netplay
                .session
                .receive_remote(&mut core, 1, frame, 0)
                .expect("remote");
            netplay.session.step(&mut core, [0; 4]).expect("step");
        }
        assert!(netplay
            .start_state_transfer(&mut core)
            .expect("start transfer"));
        let (snapshot_frame, _) = netplay.pending_state.as_ref().expect("pending snapshot");
        let snapshot_frame = *snapshot_frame;
        assert_eq!(snapshot_frame, 2);
        let checksum = netplay.state_sender.as_ref().expect("sender").checksum();

        // A remote InputFrame for the resumed timeline arrives before the ack.
        netplay
            .session
            .receive_remote(&mut core, 1, snapshot_frame, 0x40)
            .expect("receive remote");
        assert!(netplay.session.remote_inputs_through(snapshot_frame));

        let ack = StateAck {
            frame: snapshot_frame,
            checksum,
            player: 1,
        };
        assert!(netplay.handle_ack(&mut core, ack).expect("ack"));
        assert_eq!(netplay.frame(), snapshot_frame);
        assert!(
            netplay.session.remote_inputs_through(snapshot_frame),
            "received remote input must survive ack-time adoption"
        );
        assert!(
            !netplay.session.remote_inputs_through(snapshot_frame - 1),
            "old-timeline remote inputs are dropped"
        );
        let predicted = netplay.session.stats().predicted;
        netplay.session.step(&mut core, [1, 0, 0, 0]).expect("step");
        assert_eq!(
            netplay.session.stats().predicted,
            predicted,
            "no extra prediction for the received input"
        );
    }

    fn minimal_nrom() -> Vec<u8> {
        let mut rom = vec![0u8; 16 + 0x8000 + 0x2000];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 2; // 32 KiB PRG
        rom[5] = 1; // 8 KiB CHR
        for byte in &mut rom[16..16 + 0x8000] {
            *byte = 0xEA;
        }
        // JMP $8000 at the reset vector.
        rom[16..19].copy_from_slice(&[0x4C, 0x00, 0x80]);
        let vector = 16 + 0x8000 - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        rom
    }

    #[test]
    fn netplay_configures_prediction_and_delay() {
        let dir = std::env::temp_dir().join(format!("unko-netcfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("netcfg.nes");
        std::fs::write(&path, minimal_nrom()).expect("write rom");
        let entry = crate::library::probe_path(&path)
            .expect("probe")
            .into_iter()
            .next()
            .expect("entry");
        let settings = Settings {
            save_dir: dir.join("saves"),
            ..Settings::default()
        };
        let mut player =
            Player::start_with(&entry, &settings, GameProperties::default()).expect("start");
        let (transport, _peer) = unko_netplay::channel_pair();
        player.start_netplay_with(
            Box::new(transport),
            SessionConfig {
                buffer_frames: 4,
                input_delay: 2,
                prediction: PredictionMode::Neutral,
                players: 3,
                local_player: 1,
                hash_states: true,
            },
        );
        let (config, stats) = player.netplay_session_stats().expect("session");
        assert_eq!(config.input_delay, 2);
        assert_eq!(config.prediction, PredictionMode::Neutral);
        assert_eq!(config.players, 3);
        assert_eq!(config.local_player, 1);
        assert_eq!(stats.frame, 0);
        player.set_netplay_input_delay(5);
        player.set_netplay_prediction(PredictionMode::LastInput);
        let (config, _) = player.netplay_session_stats().expect("session");
        assert_eq!(config.input_delay, 5);
        assert_eq!(config.prediction, PredictionMode::LastInput);
        player.stop_netplay();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mapper_override_recovers_a_bad_header() {
        let dir = std::env::temp_dir().join(format!("unko-app-mapper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("bad-header.nes");
        let mut rom = minimal_nrom();
        // NES 2.0 with mapper 4095: the core must reject it until the
        // per-game override rewrites the header to NROM.
        rom[6] = (rom[6] & 0x0F) | 0xF0;
        rom[7] = (rom[7] & 0x0F) | 0xF8;
        rom[8] = (rom[8] & 0xF0) | 0x0F;
        std::fs::write(&path, rom).expect("write rom");
        let entry = crate::library::probe_path(&path)
            .expect("probe")
            .into_iter()
            .next()
            .expect("entry");
        let settings = Settings {
            save_dir: dir.join("saves"),
            ..Settings::default()
        };
        assert!(
            Player::start_with(&entry, &settings, GameProperties::default()).is_err(),
            "mapper 4095 must not load without the override"
        );
        let properties = GameProperties {
            mapper: Some(0),
            ..GameProperties::default()
        };
        let player = Player::start_with(&entry, &settings, properties).expect("override loads");
        assert!(player.title.contains("bad-header"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewind_replays_to_the_exact_state() {
        let rom = minimal_nrom();
        let mut core = unko_nes_host::AccuracyCore::new();
        core.load(&rom, &unko_core::LoadOptions::default())
            .expect("load");

        let mut rewind = RewindBuffer::new(64);
        let mut initial = Vec::new();
        core.save_state(&mut initial).expect("initial state");
        rewind.push_keyframe(0, initial);

        let input_at =
            |frame: u64| InputState::from_bits(if frame.is_multiple_of(2) { 1 } else { 2 });
        let mut state_at_45 = Vec::new();
        for frame in 1..=60u64 {
            let input = input_at(frame);
            rewind.push_input(frame, [input; 4]);
            for port in 0..4 {
                core.set_input(port, input);
            }
            core.run_frame().expect("frame");
            if frame == 45 {
                core.save_state(&mut state_at_45).expect("state 45");
            }
            if frame.is_multiple_of(30) {
                let mut state = Vec::new();
                core.save_state(&mut state).expect("keyframe");
                rewind.push_keyframe(frame, state);
            }
        }

        assert_eq!(
            rewind.restore(&mut core, 45, false, [SnesPortDevice::Gamepad; 2]),
            Some(45)
        );
        let mut restored = Vec::new();
        core.save_state(&mut restored).expect("restored state");
        assert_eq!(restored, state_at_45, "rewind replay must be exact");
    }

    #[test]
    fn rewind_message_does_not_blame_a_peripheral_when_rewind_is_off_for_speed() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-rewind-message-speed",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        player.set_speed(50);
        player.update_rewind_enabled();
        assert!(!player.rewind_enabled);
        let ctx = egui::Context::default();
        assert!(!player.rewind_step(&ctx));
        let message = player.message.to_lowercase();
        assert!(
            !message.contains("peripheral") && !message.contains("movie"),
            "a speed restriction must not blame a peripheral or movie: {}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn bench_state_and_frame_cost() {
        let rom = minimal_nrom();
        let mut core = unko_nes_host::AccuracyCore::new();
        core.load(&rom, &unko_core::LoadOptions::default())
            .expect("load");
        for _ in 0..10 {
            core.run_frame().expect("warm");
        }
        let mut state = Vec::new();
        let start = Instant::now();
        for _ in 0..100 {
            state.clear();
            core.save_state(&mut state).expect("save");
        }
        println!(
            "save_state: {:?} each, {} bytes",
            start.elapsed() / 100,
            state.len()
        );
        let start = Instant::now();
        for _ in 0..100 {
            core.load_state(&state).expect("load");
        }
        println!("load_state: {:?} each", start.elapsed() / 100);
        let start = Instant::now();
        for _ in 0..600 {
            core.run_frame().expect("frame");
        }
        println!("run_frame: {:?} each", start.elapsed() / 600);
    }

    #[test]
    fn fds_checkpoint_loads_after_restart_from_flushed_canonical_disk() {
        let (dir, mut player) = fds_debug_player("fds-restart-canonical");
        let disk_path = player
            .fds_disk
            .clone()
            .expect("FDS player must have a disk path");
        player.flush_persistent().expect("flush FDS disk");
        assert!(player.save_state(0), "message: {}", player.message);
        let entry = crate::library::probe_path(&dir.join("game.fds"))
            .expect("probe")
            .into_iter()
            .next()
            .expect("entry");
        let settings = Settings {
            save_dir: player.save_dir.clone(),
            fds_bios: dir.join("disksys.rom"),
            ..Settings::default()
        };
        player.shutdown().expect("shutdown");
        let mut restarted = Player::start_with(&entry, &settings, GameProperties::default())
            .expect("restart from flushed canonical disk");
        assert_eq!(
            fs::read(&disk_path).expect("flushed FDS disk"),
            restarted.core.disk_image(),
            "restart must load the flushed canonical disk"
        );
        assert!(restarted.load_state(0), "message: {}", restarted.message);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base_era_headerless_fds_checkpoint_loads_after_canonical_reload() {
        let (dir, mut player) = fds_debug_player("fds-base-era-alias");
        assert!(player.save_state(0), "message: {}", player.message);
        let state_path = player.state_path(0);
        let mut state = fs::read(&state_path).expect("saved state");
        let mut legacy_input = vec![0u8; 65_500];
        legacy_input.extend_from_slice(&[0u8; 8192]);
        let base_era_fingerprint = rom_fingerprint(&legacy_input);
        state[8..16].copy_from_slice(&base_era_fingerprint.to_le_bytes());
        fs::write(&state_path, &state).expect("rewrite state");
        assert!(
            player.load_state(0),
            "base-era headerless FDS checkpoint must load: {}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fds_entry_loads_with_a_user_bios() {
        let dir = std::env::temp_dir().join("unko-fds-player-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let disk = dir.join("game.fds");
        std::fs::write(&disk, vec![0u8; 65_500]).expect("disk");
        let bios = dir.join("disksys.rom");
        std::fs::write(&bios, vec![0u8; 8192]).expect("bios");
        let entries = unko_rom::probe_path(&disk).expect("probe");
        let settings = Settings {
            save_dir: dir.join("saves"),
            fds_bios: bios,
            ..Settings::default()
        };
        let mut player = Player::start_with(&entries[0], &settings, GameProperties::default())
            .expect("FDS starts");
        assert_eq!(player.disk_sides(), 1);
        assert_eq!(player.current_disk_side(), 0);
        player.shutdown().expect("shutdown");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A headerless FDS image that resolves to 256 sides cannot be represented
    /// by the one-byte fwNES side count; startup must fail instead of loading
    /// it and silently collapsing to 255 sides on the canonical reload.
    #[test]
    fn fds_entry_with_more_than_255_sides_is_rejected() {
        let dir = std::env::temp_dir().join(format!(
            "unko-fds-too-many-sides-player-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let disk = dir.join("game.fds");
        std::fs::write(&disk, vec![0u8; 256 * 65_500]).expect("disk");
        let bios = dir.join("disksys.rom");
        std::fs::write(&bios, vec![0u8; 8192]).expect("bios");
        let entries = unko_rom::probe_path(&disk).expect("probe");
        let settings = Settings {
            save_dir: dir.join("saves"),
            fds_bios: bios,
            ..Settings::default()
        };
        let err = Player::start_with(&entries[0], &settings, GameProperties::default())
            .err()
            .expect("256-side FDS must be rejected at startup");
        assert!(
            err.contains("more than 255 sides"),
            "error must name the 255-side limit: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncated_fds_entry_starts_without_panicking() {
        let dir = std::env::temp_dir().join(format!(
            "unko-fds-truncated-player-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let disk = dir.join("game.fds");
        let mut image = Vec::new();
        image.extend_from_slice(b"FDS\x1a");
        image.push(2);
        image.extend(std::iter::repeat_n(0, 11));
        assert_eq!(image.len(), 16);
        std::fs::write(&disk, &image).expect("disk");
        let bios = dir.join("disksys.rom");
        std::fs::write(&bios, vec![0u8; 8192]).expect("bios");
        let entries = unko_rom::probe_path(&disk).expect("probe");
        let settings = Settings {
            save_dir: dir.join("saves"),
            fds_bios: bios,
            ..Settings::default()
        };
        let mut player = Player::start_with(&entries[0], &settings, GameProperties::default())
            .expect("truncated FDS starts");
        assert_eq!(player.disk_sides(), 2);
        let core_image = player.core.disk_image();
        assert_eq!(core_image.len(), 16 + 2 * 65_500);
        assert_eq!(&core_image[0..4], b"FDS\x1a");
        assert_eq!(core_image[4], 2);
        assert!(core_image[16..].iter().all(|&byte| byte == 0));
        player.flush_persistent().expect("flush truncated FDS");
        let flushed = std::fs::read(player.fds_disk.clone().expect("FDS disk path")).expect("read");
        assert_eq!(flushed.len(), 16 + 2 * 65_500);
        assert_eq!(&flushed[0..4], b"FDS\x1a");
        assert_eq!(flushed[4], 2);
        assert!(flushed[16..].iter().all(|&byte| byte == 0));
        player.shutdown().expect("shutdown");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_ahead_restore_matches_plain_emulation() {
        let rom = minimal_nrom();
        let mut plain = unko_nes_host::AccuracyCore::new();
        plain
            .load(&rom, &unko_core::LoadOptions::default())
            .expect("load plain");
        let mut ahead = unko_nes_host::AccuracyCore::new();
        ahead
            .load(&rom, &unko_core::LoadOptions::default())
            .expect("load ahead");

        for frame in 0..90u64 {
            let input = InputState::from_bits(if frame.is_multiple_of(2) { 0x01 } else { 0x02 });
            for core in [&mut plain, &mut ahead] {
                for port in 0..4 {
                    core.set_input(port, input);
                }
                core.run_frame().expect("frame");
            }
            // The committed frame is done; run three prediction frames and
            // restore, exactly like the frontend does for 4-frame run-ahead.
            let mut state = Vec::new();
            ahead.save_state(&mut state).expect("save lead");
            for _ in 1..4 {
                ahead.run_frame().expect("extra");
            }
            ahead.load_state(&state).expect("restore lead");

            if frame.is_multiple_of(10) {
                let mut a = Vec::new();
                let mut b = Vec::new();
                plain.save_state(&mut a).expect("plain state");
                ahead.save_state(&mut b).expect("ahead state");
                assert_eq!(a, b, "run-ahead drifted at frame {frame}");
            }
        }
    }

    #[test]
    fn pacer_stays_locked_over_a_long_run() {
        let start = Instant::now();
        let mut pacer = pacer_at(start);
        let frame = pacer.frame;
        let mut now = start;
        let mut frames = 0;
        for _ in 0..600 {
            now += frame;
            let (ran, _, wait) = pacer.advance(now, 100);
            frames += ran;
            assert!(ran <= 1, "steady 60 Hz input ran {ran} frames");
            assert!(wait <= frame, "wait {wait:?} exceeds one frame");
        }
        assert_eq!(frames, 600);
    }

    fn snes_lorom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        let offset = 0x7FC0;
        rom[offset..offset + 21].copy_from_slice(b"TEST ROM             ");
        rom[offset + 0x15] = 0x20;
        rom[offset + 0x16] = 0x02;
        rom[offset + 0x17] = 5;
        rom[offset + 0x18] = 0x03;
        rom[offset + 0x1A] = 0x01;
        rom[offset + 0x3C..offset + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        let mut source = rom.clone();
        source[offset + 0x1C..offset + 0x20].fill(0);
        let base: u32 = source.iter().map(|&b| u32::from(b)).sum();
        let checksum = ((base + 0x01FE) & 0xFFFF) as u16;
        rom[offset + 0x1C..offset + 0x1E].copy_from_slice(&(!checksum).to_le_bytes());
        rom[offset + 0x1E..offset + 0x20].copy_from_slice(&checksum.to_le_bytes());
        rom
    }

    #[test]
    fn snes_image_starts_through_the_gui_entry() {
        let dir = std::env::temp_dir().join(format!("unko-snes-start-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let rom_path = dir.join("Snes.sfc");
        fs::write(&rom_path, snes_lorom()).expect("rom");
        let ipl_path = dir.join("ipl.rom");
        fs::write(&ipl_path, [0u8; 64]).expect("ipl");
        let entries = crate::library::probe_path_any(&rom_path).expect("probe");
        assert_eq!(entries[0].system, "snes");
        let settings = Settings {
            save_dir: dir.join("saves"),
            snes_ipl: ipl_path.clone(),
            ..Settings::default()
        };
        let mut player = Player::start_with(&entries[0], &settings, GameProperties::default())
            .expect("start SNES title");
        assert_eq!(player.core_id, "snes_accuracy_core");
        player.core.run_frame().expect("frame");
        assert_eq!(player.core.video().width, 256);
        let debug = player.snes_debug().expect("SNES debug snapshots");
        assert_eq!(debug.ppu.width, 256);
        assert!(debug.dsp.samples > 0);
        assert_eq!(debug.cpu.pbr, 0);
        let listing = player.snes_listing(0x00_8000, 4);
        assert_eq!(listing.len(), 4);
        assert_eq!(listing[0].address, 0x00_8000);
        assert!(!listing[0].text.is_empty());
        assert!(player.snes_debug_poke(unko_snes_api::DebugSpace::Wram, 0x100, 0xAB));
        assert_eq!(
            player.snes_debug_peek(unko_snes_api::DebugSpace::Wram, 0x100),
            Some(0xAB)
        );
        let bytes = player
            .snes_patch(unko_snes_api::DebugSpace::Wram, 0x200, "LDA #$10")
            .expect("assemble and patch");
        assert_eq!(bytes, [0xA9, 0x10]);
        assert_eq!(
            player.snes_debug_peek(unko_snes_api::DebugSpace::Wram, 0x200),
            Some(0xA9)
        );
        assert_eq!(
            player.snes_debug_peek(unko_snes_api::DebugSpace::Wram, 0x201),
            Some(0x10)
        );
        assert!(player
            .snes_patch(unko_snes_api::DebugSpace::Rom, 0, "NOP")
            .is_ok());
        assert_eq!(
            player.snes_debug_peek(unko_snes_api::DebugSpace::Rom, 0),
            Some(0xEA)
        );
        let pc = player.snes_pc().expect("pc");
        player.debug.snes_breaks.push(pc);
        assert_eq!(
            player.snes_run_to_breakpoint(&egui::Context::default(), 4),
            Some(pc)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multitap_slots_translate_the_four_logical_players_to_snes_bits() {
        let pads = [
            InputState::from_bits(
                InputState::A | InputState::B | InputState::START | InputState::UP,
            ),
            InputState::from_bits(InputState::DOWN),
            InputState::from_bits(InputState::LEFT | InputState::SELECT),
            InputState::from_bits(InputState::RIGHT),
        ];
        assert_eq!(
            multitap_slot_bits(&pads),
            [
                (1 << 7) | (1 << 15) | (1 << 12) | (1 << 11),
                1 << 10,
                (1 << 9) | (1 << 13),
                1 << 8,
            ]
        );
        let unmapped = [InputState::from_bits(0xFF00); 4];
        assert_eq!(multitap_slot_bits(&unmapped), [0; 4]);
    }

    #[test]
    fn snes_player_wires_devices_peripherals_and_controls() {
        let dir =
            std::env::temp_dir().join(format!("unko-snes-peripherals-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let rom_path = dir.join("Snes.sfc");
        fs::write(&rom_path, snes_lorom()).expect("rom");
        let ipl_path = dir.join("ipl.rom");
        fs::write(&ipl_path, [0u8; 64]).expect("ipl");
        let entries = crate::library::probe_path_any(&rom_path).expect("probe");
        let settings = Settings {
            save_dir: dir.join("saves"),
            snes_ipl: ipl_path,
            snes_port1_device: SnesPortDevice::SuperScope,
            snes_port2_device: SnesPortDevice::Mouse,
            snes_mouse_sensitivity: SnesMouseSensitivity::Normal,
            ..Settings::default()
        };
        let mut player = Player::start_with(&entries[0], &settings, GameProperties::default())
            .expect("start SNES title");
        assert!(player.is_snes());
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::SuperScope, SnesPortDevice::Mouse]
        );
        assert_eq!(
            player.snes_mouse_sensitivity,
            [SnesMouseSensitivity::Normal; 2]
        );

        fn state(player: &mut Player) -> Vec<u8> {
            let mut bytes = Vec::new();
            player.core.save_state(&mut bytes).expect("state");
            bytes
        }

        let scope_input = SuperScopeInput {
            x: 64,
            y: 56,
            trigger: true,
            cursor: false,
            turbo: false,
            pause: false,
        };
        let baseline = state(&mut player);
        player.set_snes_mouse(0, 5, 5, true, false);
        assert_eq!(state(&mut player), baseline, "scope port ignores mouse");
        player.set_snes_super_scope(1, scope_input);
        assert_eq!(state(&mut player), baseline, "mouse port ignores scope");
        player.set_snes_multitap_joypad(0, 0, 0x8000);
        assert_eq!(
            state(&mut player),
            baseline,
            "non-multitap port ignores slots"
        );

        player.set_snes_super_scope(0, scope_input);
        let with_scope = state(&mut player);
        assert_ne!(with_scope, baseline);
        player.set_snes_mouse(1, 8, -4, true, false);
        let with_mouse = state(&mut player);
        assert_ne!(with_mouse, with_scope);

        let before_sensitivity = state(&mut player);
        player.set_snes_mouse_sensitivity(1, SnesMouseSensitivity::Fast);
        let fast = state(&mut player);
        assert_ne!(fast, before_sensitivity);
        player.set_snes_mouse_sensitivity(1, SnesMouseSensitivity::Fast);
        assert_eq!(state(&mut player), fast, "unchanged sensitivity is a no-op");

        player.set_snes_port_devices(SnesPortDevice::SuperMultitap, SnesPortDevice::Mouse);
        let switched = state(&mut player);
        assert_ne!(switched, fast);
        let before_slot = state(&mut player);
        player.set_snes_multitap_joypad(0, 2, 0x8000);
        assert_ne!(state(&mut player), before_slot);

        // Switching away resets the stored scope state and ignores scope input.
        let before_stale = state(&mut player);
        player.set_snes_super_scope(0, scope_input);
        assert_eq!(state(&mut player), before_stale);

        player.set_snes_port_devices(SnesPortDevice::SuperMultitap, SnesPortDevice::SuperScope);
        player.set_snes_super_scope(1, scope_input);
        assert!(!player.snes_scope[1].pause);
        let pads = [InputState::empty(); 4];
        player.apply_snes_input(&pads, &pads, InputState::from_bits(InputState::START));
        assert!(player.snes_scope[1].pause);
        assert!(!player.snes_scope[1].turbo);
        player.apply_snes_input(&pads, &pads, InputState::from_bits(InputState::SELECT));
        assert!(!player.snes_scope[1].pause);
        assert!(player.snes_scope[1].turbo);

        player.set_snes_port_devices(SnesPortDevice::SuperMultitap, SnesPortDevice::Mouse);
        player.set_snes_mouse(1, 3, 4, true, false);
        assert_eq!(
            player.snes_scope[1],
            SuperScopeInput::default(),
            "device switch resets the scope state"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snes_multitap_slots_reach_the_core_as_snes_auto_poll_bits() {
        let dir =
            std::env::temp_dir().join(format!("unko-snes-multitap-core-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let rom_path = dir.join("Snes.sfc");
        fs::write(&rom_path, snes_lorom()).expect("rom");
        let ipl_path = dir.join("ipl.rom");
        fs::write(&ipl_path, [0u8; 64]).expect("ipl");
        let entries = crate::library::probe_path_any(&rom_path).expect("probe");
        let settings = Settings {
            save_dir: dir.join("saves"),
            snes_ipl: ipl_path,
            snes_port1_device: SnesPortDevice::SuperMultitap,
            snes_port2_device: SnesPortDevice::Mouse,
            ..Settings::default()
        };
        let mut player = Player::start_with(&entries[0], &settings, GameProperties::default())
            .expect("start SNES title");
        fn state(player: &mut Player) -> Vec<u8> {
            let mut bytes = Vec::new();
            player.core.save_state(&mut bytes).expect("state");
            bytes
        }

        let baseline = state(&mut player);
        let logical = [
            InputState::from_bits(
                InputState::A | InputState::B | InputState::START | InputState::UP,
            ),
            InputState::from_bits(InputState::DOWN),
            InputState::from_bits(InputState::LEFT),
            InputState::from_bits(InputState::RIGHT),
        ];
        player.apply_snes_input(&logical, &logical, InputState::empty());
        let applied = state(&mut player);
        assert_ne!(applied, baseline);

        for slot in 0..4 {
            player.set_snes_multitap_joypad(0, slot, 0);
        }
        let expected = [
            (1 << 7) | (1 << 15) | (1 << 12) | (1 << 11),
            1 << 10,
            1 << 9,
            1 << 8,
        ];
        for (slot, bits) in expected.into_iter().enumerate() {
            player.set_snes_multitap_joypad(0, slot, bits);
        }
        assert_eq!(state(&mut player), applied);
        let _ = fs::remove_dir_all(&dir);
    }

    fn snes_test_player(
        name: &str,
        port1: SnesPortDevice,
        port2: SnesPortDevice,
    ) -> (PathBuf, Player) {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let rom_path = dir.join("Snes.sfc");
        fs::write(&rom_path, snes_lorom()).expect("rom");
        let ipl_path = dir.join("ipl.rom");
        fs::write(&ipl_path, [0u8; 64]).expect("ipl");
        let entries = crate::library::probe_path_any(&rom_path).expect("probe");
        let settings = Settings {
            save_dir: dir.join("saves"),
            snes_ipl: ipl_path,
            snes_port1_device: port1,
            snes_port2_device: port2,
            ..Settings::default()
        };
        let player = Player::start_with(&entries[0], &settings, GameProperties::default())
            .expect("start SNES title");
        (dir, player)
    }

    fn snes_state(player: &mut Player) -> Vec<u8> {
        let mut bytes = Vec::new();
        player.core.save_state(&mut bytes).expect("state");
        bytes
    }

    #[test]
    fn movie_playback_refuses_single_multitap_with_gamepad() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-movie-multitap",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::Gamepad,
        );
        let err = player
            .start_movie_recording()
            .expect_err("single multitap + gamepad recording refused");
        assert!(err.contains("Super Multitap"), "{err}");
        let state = snes_state(&mut player);
        let movie = crate::movie::Movie {
            stem: player.stem.clone(),
            state,
            inputs: vec![[InputState::from_bits(InputState::B).bits(), 0, 0, 0]],
        };
        let err = player
            .start_movie_playback(movie)
            .expect_err("single multitap + gamepad playback refused");
        assert!(err.contains("Super Multitap"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewind_refuses_single_multitap_with_gamepad() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-rewind-multitap",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::Gamepad,
        );
        player.update_rewind_enabled();
        assert!(
            !player.rewind_enabled,
            "single multitap + gamepad disables rewind"
        );
        let state0 = snes_state(&mut player);
        player.rewind.push_keyframe(0, state0);
        let ctx = egui::Context::default();
        assert!(
            !player.rewind_step(&ctx),
            "rewind refuses a layout whose views can differ"
        );
        assert!(
            player.message.contains("Super Multitap"),
            "{}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn views_differ_layouts_refuse_movies_and_rewind_while_gamepads_allow() {
        let layouts = [
            (
                "mt-gp",
                SnesPortDevice::SuperMultitap,
                SnesPortDevice::Gamepad,
            ),
            (
                "gp-mt",
                SnesPortDevice::Gamepad,
                SnesPortDevice::SuperMultitap,
            ),
            (
                "mt-scope",
                SnesPortDevice::SuperMultitap,
                SnesPortDevice::SuperScope,
            ),
            (
                "scope-mt",
                SnesPortDevice::SuperScope,
                SnesPortDevice::SuperMultitap,
            ),
            (
                "mt-mt",
                SnesPortDevice::SuperMultitap,
                SnesPortDevice::SuperMultitap,
            ),
        ];
        for (name, port1, port2) in layouts {
            let (dir, mut player) =
                snes_test_player(&format!("unko-snes-views-{name}"), port1, port2);
            player.update_rewind_enabled();
            assert!(
                !player.rewind_enabled,
                "{name}: views-differ layout disables rewind"
            );
            assert!(
                player.start_movie_recording().is_err(),
                "{name}: views-differ layout refuses recording"
            );
            let state = snes_state(&mut player);
            let movie = crate::movie::Movie {
                stem: player.stem.clone(),
                state,
                inputs: Vec::new(),
            };
            assert!(
                player.start_movie_playback(movie).is_err(),
                "{name}: views-differ layout refuses playback"
            );
            let ctx = egui::Context::default();
            assert!(!player.rewind_step(&ctx), "{name}");
            assert!(
                player.message.contains("unavailable"),
                "{name}: clear reason, got {}",
                player.message
            );
            let _ = fs::remove_dir_all(&dir);
        }

        let (dir, mut pad) = snes_test_player(
            "unko-snes-views-gamepad",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        pad.update_rewind_enabled();
        assert!(pad.rewind_enabled, "ordinary gamepads allow rewind");
        pad.start_movie_recording()
            .expect("gamepads allow recording");
        pad.stop_movie_recording(&dir.join("pad.movie"))
            .expect("save recording");
        let _ = fs::remove_dir_all(&dir);

        let (dir, mut both) = snes_test_player(
            "unko-snes-views-both-multitap-disabled",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::SuperMultitap,
        );
        both.physical_port_enabled[1] = false;
        both.update_rewind_enabled();
        assert!(
            !both.rewind_enabled,
            "two multitaps with a disabled physical port disable rewind"
        );
        assert!(
            both.start_movie_recording().is_err(),
            "two multitaps with a disabled physical port refuse recording"
        );
        let state = snes_state(&mut both);
        let movie = crate::movie::Movie {
            stem: both.stem.clone(),
            state,
            inputs: Vec::new(),
        };
        assert!(
            both.start_movie_playback(movie).is_err(),
            "two multitaps with a disabled physical port refuse playback"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_state_reapplies_configured_snes_devices() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-load-reconcile",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        let saved = snes_state(&mut player);
        assert!(player.save_state(0), "message: {}", player.message);
        player.set_snes_port_devices(SnesPortDevice::Mouse, SnesPortDevice::Gamepad);
        assert!(player.load_state(0), "message: {}", player.message);
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::Mouse, SnesPortDevice::Gamepad],
            "cache keeps the configured devices"
        );

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &saved).expect("state");
        expected.snes_set_port_device(0, SnesPortDevice::Mouse);
        expected.snes_reset_host_input(0);
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            expected_bytes,
            "core must carry the configured Mouse device after a state load"
        );

        let before_mouse = snes_state(&mut player);
        player.set_snes_mouse(0, 8, 0, true, false);
        assert_ne!(
            snes_state(&mut player),
            before_mouse,
            "mouse routing works after the load"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_state_preserves_restored_snes_mouse_sensitivity() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-load-sensitivity",
            SnesPortDevice::Mouse,
            SnesPortDevice::Gamepad,
        );
        // Cached app sensitivity stays at the default Slow; the core value is
        // changed to Fast (as a game latch cycle would) and then saved.
        let adapter = player
            .core
            .as_any_mut()
            .downcast_mut::<crate::snes::SnesAdapter>()
            .expect("SNES adapter");
        adapter.snes_set_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        let saved = snes_state(&mut player);
        assert!(player.save_state(0), "message: {}", player.message);
        assert!(player.load_state(0), "message: {}", player.message);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &saved).expect("state");
        expected.snes_set_port_device(0, SnesPortDevice::Mouse);
        expected.snes_reset_host_input(0);
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut player) == expected_bytes,
            "state load must keep the sensitivity restored by the snapshot"
        );

        let mut slow = crate::snes::SnesAdapter::new();
        Core::load(&mut slow, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut slow, &saved).expect("state");
        slow.snes_set_port_device(0, SnesPortDevice::Mouse);
        slow.snes_reset_host_input(0);
        slow.snes_set_mouse_sensitivity(0, SnesMouseSensitivity::Slow);
        let mut slow_bytes = Vec::new();
        Core::save_state(&mut slow, &mut slow_bytes).expect("save");
        assert!(
            snes_state(&mut player) != slow_bytes,
            "the cached Slow sensitivity must not overwrite the restored Fast value"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_state_applies_cached_sensitivity_when_switching_to_mouse() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-load-mouse-sensitivity",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        // Snapshot a Gamepad port at the default Slow sensitivity.
        let saved = snes_state(&mut player);
        assert!(player.save_state(0), "message: {}", player.message);
        // Configure Mouse + Fast in the app cache, then reload the Gamepad
        // snapshot: the forced device reapply must switch to Mouse with Fast.
        player.set_snes_port_devices(SnesPortDevice::Mouse, SnesPortDevice::Gamepad);
        player.set_snes_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        assert_eq!(player.snes_mouse_sensitivity[0], SnesMouseSensitivity::Fast);
        assert!(player.load_state(0), "message: {}", player.message);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &saved).expect("state");
        expected.snes_set_port_device(0, SnesPortDevice::Mouse);
        expected.snes_set_mouse(0, 0, 0, false, false);
        expected.snes_set_super_scope(0, SuperScopeInput::default());
        expected.snes_set_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        expected.snes_reset_host_input(0);
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            expected_bytes,
            "switching to Mouse must apply the cached Fast sensitivity"
        );

        let mut slow = crate::snes::SnesAdapter::new();
        Core::load(&mut slow, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut slow, &saved).expect("state");
        slow.snes_set_port_device(0, SnesPortDevice::Mouse);
        slow.snes_set_mouse(0, 0, 0, false, false);
        slow.snes_set_super_scope(0, SuperScopeInput::default());
        slow.snes_reset_host_input(0);
        let mut slow_bytes = Vec::new();
        Core::save_state(&mut slow, &mut slow_bytes).expect("save");
        assert!(
            snes_state(&mut player) != slow_bytes,
            "the snapshot Slow sensitivity must not win over the cached Fast value"
        );

        player.set_snes_mouse_sensitivity(0, SnesMouseSensitivity::Normal);
        expected.snes_set_mouse_sensitivity(0, SnesMouseSensitivity::Normal);
        let mut normal_bytes = Vec::new();
        Core::save_state(&mut expected, &mut normal_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            normal_bytes,
            "sensitivity updates still reach the core after the load"
        );
        player.set_snes_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        expected.snes_set_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        let mut fast_bytes = Vec::new();
        Core::save_state(&mut expected, &mut fast_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            fast_bytes,
            "restoring Fast after the load reaches the core"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn movie_workflows_reject_snes_peripherals() {
        let (dir, mut mouse) = snes_test_player(
            "unko-snes-movie-mouse",
            SnesPortDevice::Mouse,
            SnesPortDevice::Gamepad,
        );
        let err = mouse
            .start_movie_recording()
            .expect_err("mouse recording rejected");
        assert!(
            err.to_lowercase().contains("mouse") || err.contains("peripheral"),
            "{err}"
        );
        let state = snes_state(&mut mouse);
        let movie = crate::movie::Movie {
            stem: mouse.stem.clone(),
            state,
            inputs: Vec::new(),
        };
        let err = mouse
            .start_movie_playback(movie.clone())
            .expect_err("mouse playback rejected");
        assert!(
            err.to_lowercase().contains("mouse") || err.contains("peripheral"),
            "{err}"
        );
        let _ = fs::remove_dir_all(&dir);

        let (dir, mut scope) = snes_test_player(
            "unko-snes-movie-scope",
            SnesPortDevice::Gamepad,
            SnesPortDevice::SuperScope,
        );
        let err = scope
            .start_movie_recording()
            .expect_err("scope recording rejected");
        assert!(
            err.to_lowercase().contains("scope") || err.contains("peripheral"),
            "{err}"
        );
        let state = snes_state(&mut scope);
        let movie = crate::movie::Movie {
            stem: scope.stem.clone(),
            state,
            inputs: Vec::new(),
        };
        let err = scope
            .start_movie_playback(movie)
            .expect_err("scope playback rejected");
        assert!(
            err.to_lowercase().contains("scope") || err.contains("peripheral"),
            "{err}"
        );
        let _ = fs::remove_dir_all(&dir);

        let (dir, mut pad) = snes_test_player(
            "unko-snes-movie-pad",
            SnesPortDevice::Gamepad,
            SnesPortDevice::SuperMultitap,
        );
        let err = pad
            .start_movie_recording()
            .expect_err("single multitap + gamepad recording refused");
        assert!(err.contains("Super Multitap"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewind_suspends_while_snes_peripherals_are_active() {
        let (dir, mut mouse) = snes_test_player(
            "unko-snes-rewind-mouse",
            SnesPortDevice::Mouse,
            SnesPortDevice::Gamepad,
        );
        mouse.update_rewind_enabled();
        assert!(!mouse.rewind_enabled, "rewind must be off with a Mouse");
        mouse.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
        mouse.update_rewind_enabled();
        assert!(mouse.rewind_enabled, "rewind returns with gamepads");
        mouse.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::SuperScope);
        mouse.update_rewind_enabled();
        assert!(
            !mouse.rewind_enabled,
            "rewind must be off with a Super Scope"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabling_a_port_releases_held_mouse_and_scope_input() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-disable-release",
            SnesPortDevice::Mouse,
            SnesPortDevice::SuperScope,
        );
        let (dir_base, mut baseline) = snes_test_player(
            "unko-snes-disable-baseline",
            SnesPortDevice::Mouse,
            SnesPortDevice::SuperScope,
        );
        let baseline_bytes = snes_state(&mut baseline);
        active.set_snes_mouse(0, 0, 0, true, true);
        active.set_snes_super_scope(
            1,
            SuperScopeInput {
                x: 64,
                y: 56,
                trigger: true,
                cursor: true,
                turbo: false,
                pause: false,
            },
        );
        assert_ne!(snes_state(&mut active), baseline_bytes);
        active.set_physical_port_enabled(0, false);
        active.set_physical_port_enabled(1, false);
        assert_eq!(
            snes_state(&mut active),
            baseline_bytes,
            "disabling a physical port releases held mouse buttons and scope input"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir_base);
    }

    #[test]
    fn multitap_owner_off_keeps_the_other_ports_gamepad() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-multitap-other-gamepad",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::Gamepad,
        );
        let baseline = snes_state(&mut active);
        // App routing with the multitap owner's port disabled: all four
        // logical players are off, but physical port 1 stays enabled.
        for port in 0..4 {
            active.set_port_enabled(port, false);
        }
        active.set_physical_port_enabled(0, false);
        active.set_physical_port_enabled(1, true);
        active.set_gamepad(1, InputState::from_bits(InputState::B));
        active.set_physical_gamepad(1, InputState::from_bits(InputState::B));
        let ctx = egui::Context::default();
        active.apply_input(&ctx);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("state");
        expected.set_input(1, InputState::from_bits(InputState::B));
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "the other port's Gamepad must still reach the core"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multitap_pads_ignore_a_disabled_other_port_gamepad() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-multitap-disabled-gamepad",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::Gamepad,
        );
        let baseline = snes_state(&mut active);
        // App routing with the Super Multitap owner on and the other physical
        // port disabled: all four logical players stay enabled for the
        // multitap, while physical port 1's Gamepad is off.
        for port in 0..4 {
            active.set_port_enabled(port, true);
        }
        active.set_physical_port_enabled(0, true);
        active.set_physical_port_enabled(1, false);
        let logical = [
            InputState::from_bits(InputState::B),
            InputState::from_bits(InputState::A),
            InputState::from_bits(InputState::START),
            InputState::from_bits(InputState::SELECT),
        ];
        for (port, state) in logical.into_iter().enumerate() {
            active.set_gamepad(port, state);
        }
        let ctx = egui::Context::default();
        active.apply_input(&ctx);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("state");
        for (slot, state) in logical.into_iter().enumerate() {
            expected.snes_set_multitap_joypad(0, slot, crate::snes::logical_to_snes_bits(state));
        }
        expected.set_input(1, InputState::empty());
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "all four multitap slots must stay live and the disabled Gamepad ignored"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_multitap_disabled_physical_port_touch_stays_off_the_enabled_multitap() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-single-multitap-disabled-touch",
            SnesPortDevice::Gamepad,
            SnesPortDevice::SuperMultitap,
        );
        let (dir_ref, mut reference) = snes_test_player(
            "unko-snes-single-multitap-disabled-touch-ref",
            SnesPortDevice::Gamepad,
            SnesPortDevice::SuperMultitap,
        );
        let baseline = snes_state(&mut reference);
        // App routing with physical port 0 (Gamepad) disabled and port 1
        // (Super Multitap) enabled: all four logical players follow the
        // multitap owner, so port_enabled[0] stays true while physical port 0
        // is off. Touch from the disabled physical port must not reach the
        // enabled multitap's slot 0.
        for port in 0..4 {
            active.set_port_enabled(port, true);
        }
        active.set_physical_port_enabled(0, false);
        active.set_physical_port_enabled(1, true);
        active.set_keyboard_ports([false; 4]);
        active.set_touch(InputState::from_bits(InputState::B));
        let ctx = egui::Context::default();
        active.apply_input(&ctx);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("state");
        for slot in 0..4 {
            expected.snes_set_multitap_joypad(1, slot, 0);
        }
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "touch from disabled physical port 0 must not reach the port 1 multitap"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir_ref);
    }

    #[test]
    fn dual_multitap_disabled_port_keeps_the_enabled_ports_four_slots() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-dual-multitap-enabled-port",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::SuperMultitap,
        );
        let (dir_ref, mut reference) = snes_test_player(
            "unko-snes-dual-multitap-reference",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::SuperMultitap,
        );
        let baseline = snes_state(&mut reference);
        // App routing with both ports holding a Super Multitap and physical
        // port 1 disabled: all four shared logical players stay enabled and
        // each physical multitap is gated by its own port.
        for port in 0..4 {
            active.set_port_enabled(port, true);
        }
        active.set_physical_port_enabled(0, true);
        active.set_physical_port_enabled(1, false);
        let logical = [
            InputState::from_bits(InputState::B),
            InputState::from_bits(InputState::A),
            InputState::from_bits(InputState::START),
            InputState::from_bits(InputState::SELECT),
        ];
        for (port, state) in logical.into_iter().enumerate() {
            active.set_gamepad(port, state);
        }
        let ctx = egui::Context::default();
        active.apply_input(&ctx);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("state");
        for (slot, state) in logical.into_iter().enumerate() {
            expected.snes_set_multitap_joypad(0, slot, crate::snes::logical_to_snes_bits(state));
            expected.snes_set_multitap_joypad(1, slot, 0);
        }
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "the enabled multitap keeps all four slots while the disabled one is neutral"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir_ref);
    }

    #[test]
    fn dual_multitap_enabled_port_ignores_disabled_ports_keyboard_and_touch() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-dual-multitap-disabled-sources",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::SuperMultitap,
        );
        let (dir_ref, mut reference) = snes_test_player(
            "unko-snes-dual-multitap-disabled-sources-ref",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::SuperMultitap,
        );
        let baseline = snes_state(&mut reference);
        // App routing with both ports holding a Super Multitap, physical
        // port 0 disabled and port 1 on Keyboard: all four shared logical
        // players stay enabled, but only port 1's keyboard source counts.
        for port in 0..4 {
            active.set_port_enabled(port, true);
        }
        active.set_physical_port_enabled(0, false);
        active.set_physical_port_enabled(1, true);
        // Port 0's gamepad view is empty because route_inputs drops a
        // disabled physical port's source; its keyboard and touch flags are
        // forced on here to prove the player gates them by physical port too.
        active.set_gamepad(0, InputState::empty());
        active.set_keyboard_ports([true, true, false, false]);
        active.set_touch(InputState::from_bits(InputState::B));
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::X,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let _ = ctx.run(input, |ctx| {
            active.apply_input(ctx);
        });

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("state");
        for slot in 0..4 {
            expected.snes_set_multitap_joypad(0, slot, 0);
            expected.snes_set_multitap_joypad(
                1,
                slot,
                if slot == 1 {
                    crate::snes::logical_to_snes_bits(InputState::from_bits(InputState::A))
                } else {
                    0
                },
            );
        }
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "only port 1's keyboard reaches the enabled multitap"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir_ref);
    }

    #[test]
    fn physical_gamepad_drives_the_other_port_independently_of_logical_pads() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-physical-gamepad",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::Gamepad,
        );
        let (dir_ref, mut reference) = snes_test_player(
            "unko-snes-physical-gamepad-ref",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::Gamepad,
        );
        let baseline = snes_state(&mut reference);
        for port in 0..4 {
            active.set_port_enabled(port, true);
        }
        active.set_physical_port_enabled(0, true);
        active.set_physical_port_enabled(1, true);
        let ctx = egui::Context::default();

        // Only the physical view of port 1 has input: the other port's
        // Gamepad must still reach the core.
        active.set_physical_gamepad(1, InputState::from_bits(InputState::B));
        active.apply_input(&ctx);
        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("state");
        expected.set_input(1, InputState::from_bits(InputState::B));
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "the other port's Gamepad reads the physical_gamepad view"
        );

        // Only the logical pads have input: the multitap slots follow them
        // while the other port's Gamepad stays neutral.
        active.set_physical_gamepad(1, InputState::empty());
        let logical = [
            InputState::from_bits(InputState::B),
            InputState::from_bits(InputState::A),
            InputState::from_bits(InputState::START),
            InputState::from_bits(InputState::SELECT),
        ];
        for (port, state) in logical.into_iter().enumerate() {
            active.set_gamepad(port, state);
        }
        active.apply_input(&ctx);
        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("state");
        for (slot, state) in logical.iter().enumerate() {
            expected.snes_set_multitap_joypad(0, slot, crate::snes::logical_to_snes_bits(*state));
        }
        expected.set_input(1, InputState::empty());
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "multitap slots follow the logical pads, not the physical view"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir_ref);
    }

    #[test]
    fn disabling_the_mouse_port_keeps_the_multitap_pads() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-multitap-mouse-off",
            SnesPortDevice::SuperMultitap,
            SnesPortDevice::Mouse,
        );
        let baseline = snes_state(&mut active);
        active.set_snes_mouse(1, 0, 0, true, true);
        assert!(
            snes_state(&mut active) != baseline,
            "held mouse input changes the core state"
        );
        active.set_physical_port_enabled(1, false);
        assert!(
            snes_state(&mut active) == baseline,
            "disabling the Mouse port releases its held input"
        );
        // The multitap's four logical pads stay enabled because its own port
        // is still on.
        for port in 0..4 {
            active.set_port_enabled(port, true);
        }
        let pads = [
            InputState::from_bits(InputState::B),
            InputState::from_bits(InputState::A),
            InputState::from_bits(InputState::START),
            InputState::from_bits(InputState::SELECT),
        ];
        active.apply_snes_input(&pads, &pads, InputState::empty());
        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("state");
        for (slot, state) in pads.iter().enumerate() {
            expected.snes_set_multitap_joypad(0, slot, crate::snes::logical_to_snes_bits(*state));
        }
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "the multitap's four pads still work with the other port disabled"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn netplay_validation_rejects_snes_peripherals() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-netplay-validate",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        assert!(player.validate_snes_netplay_devices().is_ok());
        for device in [
            SnesPortDevice::Mouse,
            SnesPortDevice::SuperScope,
            SnesPortDevice::SuperMultitap,
        ] {
            player.set_snes_port_devices(device, SnesPortDevice::Gamepad);
            assert!(
                player.validate_snes_netplay_devices().is_err(),
                "port 1 {device:?} must be rejected"
            );
            player.set_snes_port_devices(SnesPortDevice::Gamepad, device);
            assert!(
                player.validate_snes_netplay_devices().is_err(),
                "port 2 {device:?} must be rejected"
            );
            player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
        }

        // The start methods report the device error before any bind error.
        player.set_snes_port_devices(SnesPortDevice::Mouse, SnesPortDevice::Gamepad);
        let err = player
            .start_ggrs_netplay(0, &[], SessionConfig::default())
            .expect_err("mouse must be rejected before binding");
        assert!(err.to_lowercase().contains("mouse"), "{err}");
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
        let err = player
            .start_ggrs_netplay(0, &[], SessionConfig::default())
            .expect_err("gamepads reach the bind check");
        assert!(err.contains("bind port"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_netplay_refuses_peripheral_switches() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-netplay-switch",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        let (transport, _peer) = unko_netplay::channel_pair();
        player.start_netplay(Box::new(transport), 8);
        assert!(player.netplay_active());
        player.set_snes_port_devices(SnesPortDevice::Mouse, SnesPortDevice::Gamepad);
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::Gamepad, SnesPortDevice::Gamepad],
            "switch to Mouse must be ignored during netplay"
        );
        assert!(
            player.message.to_lowercase().contains("netplay"),
            "message explains the refusal: {}",
            player.message
        );
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::SuperMultitap);
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::Gamepad, SnesPortDevice::Gamepad]
        );
        player.stop_netplay();
        player.set_snes_port_devices(SnesPortDevice::Mouse, SnesPortDevice::Gamepad);
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::Mouse, SnesPortDevice::Gamepad]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn netplay_normalizes_dormant_snes_mouse_state_across_peers() {
        let (dir_a, mut slow) = snes_test_player(
            "unko-snes-netplay-mouse-slow",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        let (dir_b, mut fast) = snes_test_player(
            "unko-snes-netplay-mouse-fast",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        fast.set_snes_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        fast.set_snes_mouse_sensitivity(1, SnesMouseSensitivity::Normal);
        let (slow_transport, _slow_peer) = unko_netplay::channel_pair();
        let (fast_transport, _fast_peer) = unko_netplay::channel_pair();
        slow.start_netplay(Box::new(slow_transport), 8);
        fast.start_netplay(Box::new(fast_transport), 8);
        assert_eq!(
            snes_state(&mut slow),
            snes_state(&mut fast),
            "peers must serialize identical dormant Mouse state"
        );
        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn netplay_defers_snes_mouse_sensitivity_until_stop() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-netplay-mouse-defer",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        player.set_snes_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        let (transport, _peer) = unko_netplay::channel_pair();
        player.start_netplay(Box::new(transport), 8);
        let baseline = snes_state(&mut player);

        player.set_snes_mouse_sensitivity(0, SnesMouseSensitivity::Normal);
        assert_eq!(
            player.snes_mouse_sensitivity,
            [SnesMouseSensitivity::Normal, SnesMouseSensitivity::Slow]
        );
        assert_eq!(
            snes_state(&mut player),
            baseline,
            "sensitivity change is deferred during netplay"
        );

        player.stop_netplay();
        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &baseline).expect("baseline");
        expected.snes_set_mouse_sensitivity(0, SnesMouseSensitivity::Normal);
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            expected_bytes,
            "stop applies the cached sensitivity"
        );

        player.set_snes_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        expected.snes_set_mouse_sensitivity(0, SnesMouseSensitivity::Fast);
        let mut expected_fast = Vec::new();
        Core::save_state(&mut expected, &mut expected_fast).expect("save");
        assert_eq!(
            snes_state(&mut player),
            expected_fast,
            "outside netplay the setter still writes the core"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snes_device_switch_clears_the_rewind_buffer() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-device-rewind-clear",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        player.push_rewind_keyframe();
        assert!(player.rewind.oldest().is_some(), "keyframe recorded");
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
        assert!(
            player.rewind.oldest().is_some(),
            "unchanged devices keep it"
        );
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Mouse);
        assert!(
            player.rewind.oldest().is_none(),
            "device change clears replayed history"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snes_player_device_switch_releases_pending_mouse_delta() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-switch-delta",
            SnesPortDevice::Mouse,
            SnesPortDevice::Gamepad,
        );
        player.set_snes_mouse(0, 40, 0, true, false);
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
        player.set_snes_port_devices(SnesPortDevice::Mouse, SnesPortDevice::Gamepad);
        let after = snes_state(&mut player);
        let (dir_fresh, mut fresh) = snes_test_player(
            "unko-snes-switch-fresh",
            SnesPortDevice::Mouse,
            SnesPortDevice::Gamepad,
        );
        let fresh_bytes = snes_state(&mut fresh);
        assert_eq!(
            after, fresh_bytes,
            "switching away and back must not carry the old displacement"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir_fresh);
    }

    #[test]
    fn movie_playback_adopts_the_restored_device_layout() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-movie-adopt",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        // The movie state carries a Super Multitap layout (as recorded before
        // multitap movies were refused); the settings cache is gamepads, so
        // playback itself is allowed.
        player.set_snes_port_devices(SnesPortDevice::SuperMultitap, SnesPortDevice::SuperMultitap);
        let start = snes_state(&mut player);
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::Gamepad, SnesPortDevice::Gamepad]
        );
        let movie = crate::movie::Movie {
            stem: player.stem.clone(),
            state: start.clone(),
            inputs: vec![[InputState::from_bits(InputState::B).bits(), 0, 0, 0]],
        };
        player.start_movie_playback(movie).expect("playback");
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::SuperMultitap, SnesPortDevice::SuperMultitap],
            "playback adopts the layout restored by the movie state"
        );
        let adapter = player
            .core
            .as_any()
            .downcast_ref::<crate::snes::SnesAdapter>()
            .expect("SNES adapter");
        assert_eq!(adapter.snes_port_device(0), SnesPortDevice::SuperMultitap);
        assert_eq!(adapter.snes_port_device(1), SnesPortDevice::SuperMultitap);

        let ctx = egui::Context::default();
        player.advance_frame(&ctx);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &start).expect("state");
        let b = crate::snes::logical_to_snes_bits(InputState::from_bits(InputState::B));
        for port in 0..2 {
            expected.snes_set_multitap_joypad(port, 0, b);
        }
        Core::run_frame(&mut expected).expect("frame");
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            expected_bytes,
            "replay must write the recorded B to the restored multitap layout, not the cache gamepads"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn movie_playback_refuses_a_state_restoring_a_mouse_or_super_scope() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-movie-restored-peripheral",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        for device in [SnesPortDevice::Mouse, SnesPortDevice::SuperScope] {
            player.set_snes_port_devices(device, SnesPortDevice::Gamepad);
            let recorded = snes_state(&mut player);
            player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
            assert_eq!(
                player.snes_port_devices,
                [SnesPortDevice::Gamepad, SnesPortDevice::Gamepad]
            );
            let prior = snes_state(&mut player);
            let movie = crate::movie::Movie {
                stem: player.stem.clone(),
                state: recorded,
                inputs: vec![[InputState::from_bits(InputState::B).bits(), 0, 0, 0]],
            };
            let err = player
                .start_movie_playback(movie)
                .expect_err("playback must refuse a restored peripheral");
            assert_eq!(
                err,
                "Movie playback is unavailable while a SNES Mouse or Super Scope is active"
            );
            assert!(!player.movie_playing(), "no playback starts after refusal");
            assert_eq!(
                player.snes_port_devices,
                [SnesPortDevice::Gamepad, SnesPortDevice::Gamepad],
                "the device cache is restored after refusal"
            );
            assert_eq!(
                snes_state(&mut player),
                prior,
                "the prior machine state is restored after refusal"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn device_changes_are_refused_during_movies() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-movie-lock",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        player.start_movie_recording().expect("record");
        let before = snes_state(&mut player);
        player.message.clear();
        player.set_snes_port_devices(SnesPortDevice::Mouse, SnesPortDevice::Gamepad);
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::Gamepad, SnesPortDevice::Gamepad],
            "recording refuses device changes"
        );
        assert_eq!(snes_state(&mut player), before, "core stays untouched");
        assert!(
            player.message.contains("recording") || player.message.contains("movie"),
            "message explains the refusal: {}",
            player.message
        );
        // The same layout the app pushes every frame is a silent no-op.
        player.message.clear();
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
        assert!(player.message.is_empty(), "{}", player.message);

        let start = player.movie_state.clone().expect("movie start state");
        player
            .stop_movie_recording(&dir.join("recording.movie"))
            .expect("save recording");
        let movie = crate::movie::Movie {
            stem: player.stem.clone(),
            state: start,
            inputs: vec![[0; 4]],
        };
        player.start_movie_playback(movie).expect("playback");
        let before = snes_state(&mut player);
        player.message.clear();
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Mouse);
        assert_eq!(
            player.snes_port_devices,
            [SnesPortDevice::Gamepad, SnesPortDevice::Gamepad],
            "playback refuses device changes"
        );
        assert_eq!(snes_state(&mut player), before, "core stays untouched");
        assert!(
            player.message.contains("play") || player.message.contains("movie"),
            "message explains the refusal: {}",
            player.message
        );
        player.message.clear();
        player.set_snes_port_devices(SnesPortDevice::Gamepad, SnesPortDevice::Gamepad);
        assert!(player.message.is_empty(), "{}", player.message);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recorded_input_reaches_a_port_disabled_after_recording() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-port-disable-rewind",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        let state0 = snes_state(&mut player);
        player.rewind.push_keyframe(0, state0);
        let mut input1 = [InputState::empty(); 4];
        input1[0] = InputState::from_bits(InputState::B);
        player.apply_snes_input(&input1, &input1, InputState::empty());
        player.rewind.push_input(1, input1);
        player.core.run_frame().expect("frame 1");
        let state1 = snes_state(&mut player);

        player.apply_snes_input(
            &[InputState::empty(); 4],
            &[InputState::empty(); 4],
            InputState::empty(),
        );
        player.rewind.push_input(2, [InputState::empty(); 4]);
        player.core.run_frame().expect("frame 2");
        player.frames = 2;
        player.set_port_enabled(0, false);

        let ctx = egui::Context::default();
        assert!(player.rewind_step(&ctx), "{}", player.message);
        assert_eq!(
            snes_state(&mut player),
            state1,
            "recorded B survives a port disabled after it was recorded"
        );

        // The live path still zeroes a disabled port.
        let (dir2, mut live) = snes_test_player(
            "unko-snes-port-disable-live",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        let (dir3, mut reference) = snes_test_player(
            "unko-snes-port-disable-reference",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        live.set_port_enabled(0, false);
        reference.set_port_enabled(0, false);
        live.set_gamepad(0, InputState::from_bits(InputState::B));
        live.apply_input(&ctx);
        reference.apply_input(&ctx);
        assert_eq!(
            snes_state(&mut live),
            snes_state(&mut reference),
            "live input on a disabled port is dropped"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
        let _ = fs::remove_dir_all(&dir3);
    }

    #[test]
    fn movie_input_reaches_a_port_disabled_after_recording() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-port-disable-movie",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        let start = snes_state(&mut player);
        player.set_port_enabled(0, false);
        let movie = crate::movie::Movie {
            stem: player.stem.clone(),
            state: start.clone(),
            inputs: vec![[InputState::from_bits(InputState::B).bits(), 0, 0, 0]],
        };
        player.start_movie_playback(movie).expect("playback");
        let ctx = egui::Context::default();
        player.advance_frame(&ctx);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &start).expect("state");
        expected.set_input(0, InputState::from_bits(InputState::B));
        Core::run_frame(&mut expected).expect("frame");
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            expected_bytes,
            "playback passes the recorded mask unchanged"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn advance_frame_refreshes_super_scope_pause_from_live_input() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-advance-scope-pause",
            SnesPortDevice::SuperScope,
            SnesPortDevice::Gamepad,
        );
        player.paused = true;
        let start = snes_state(&mut player);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let _ = ctx.run(input, |ctx| {
            player.advance_frame(ctx);
        });
        assert!(
            player.snes_scope[0].pause,
            "Start must reach the Super Scope pause overlay on the advanced frame"
        );

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &start).expect("state");
        expected.snes_set_super_scope(
            0,
            SuperScopeInput {
                pause: true,
                ..SuperScopeInput::default()
            },
        );
        Core::run_frame(&mut expected).expect("frame");
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            expected_bytes,
            "the core must run the frame with pause=true from the live Start input"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snes_debug_step_refreshes_super_scope_pause_from_live_input() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-debug-step-scope-pause",
            SnesPortDevice::SuperScope,
            SnesPortDevice::Gamepad,
        );
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let ctx = egui::Context::default();
        let _ = ctx.run(input, |ctx| {
            player.snes_debug_step(ctx);
        });
        assert!(
            player.snes_scope[0].pause,
            "Start must reach the Super Scope pause overlay on a debug step"
        );

        // run_to_breakpoint refreshes live input once before its loop, and the
        // core sees the pause state on the first breakpoint check.
        let (dir2, mut runner) = snes_test_player(
            "unko-snes-debug-run-scope-pause",
            SnesPortDevice::SuperScope,
            SnesPortDevice::Gamepad,
        );
        let start = snes_state(&mut runner);
        let pc = runner.snes_pc().expect("pc");
        runner.debug.snes_breaks.push(pc);
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let ctx = egui::Context::default();
        let _ = ctx.run(input, |ctx| {
            assert_eq!(runner.snes_run_to_breakpoint(ctx, 4), Some(pc));
        });
        assert!(
            runner.snes_scope[0].pause,
            "Start must reach the Super Scope pause overlay on a breakpoint run"
        );
        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &start).expect("state");
        expected.snes_set_super_scope(
            0,
            SuperScopeInput {
                pause: true,
                ..SuperScopeInput::default()
            },
        );
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert_eq!(
            snes_state(&mut runner),
            expected_bytes,
            "the core receives pause=true from the refreshed live input"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn advance_frame_movie_playback_overrides_live_keyboard() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-advance-movie-live",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        player.paused = true;
        let start = snes_state(&mut player);
        let movie = crate::movie::Movie {
            stem: player.stem.clone(),
            state: start.clone(),
            inputs: vec![[InputState::from_bits(InputState::B).bits(), 0, 0, 0]],
        };
        player.start_movie_playback(movie).expect("playback");
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let _ = ctx.run(input, |ctx| {
            player.advance_frame(ctx);
        });

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &start).expect("state");
        expected.set_input(0, InputState::from_bits(InputState::B));
        Core::run_frame(&mut expected).expect("frame");
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert_eq!(
            snes_state(&mut player),
            expected_bytes,
            "movie playback must override the live Start key held during advance_frame"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabling_the_multitap_port_neutralizes_all_four_slots() {
        let (dir, mut active) = snes_test_player(
            "unko-snes-multitap-disabled",
            SnesPortDevice::Gamepad,
            SnesPortDevice::SuperMultitap,
        );
        let (dir_fresh, mut fresh) = snes_test_player(
            "unko-snes-multitap-fresh",
            SnesPortDevice::Gamepad,
            SnesPortDevice::SuperMultitap,
        );
        let fresh_state = snes_state(&mut fresh);
        // The app routes an all-disabled logical layout and disables the
        // multitap owner's physical port when it is off.
        for port in 0..4 {
            active.set_gamepad(port, InputState::from_bits(InputState::B));
            active.set_port_enabled(port, false);
        }
        active.set_physical_gamepad(0, InputState::from_bits(InputState::B));
        active.set_physical_port_enabled(1, false);
        let ctx = egui::Context::default();
        active.apply_input(&ctx);

        let mut expected = crate::snes::SnesAdapter::new();
        Core::load(&mut expected, &snes_lorom(), &LoadOptions::default()).expect("load");
        Core::load_state(&mut expected, &fresh_state).expect("state");
        expected.set_input(0, InputState::from_bits(InputState::B));
        let mut expected_bytes = Vec::new();
        Core::save_state(&mut expected, &mut expected_bytes).expect("save");
        assert!(
            snes_state(&mut active) == expected_bytes,
            "all four multitap slots stay neutral while the other port's gamepad stays live"
        );
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dir_fresh);
    }

    #[test]
    fn mouse_player_starts_without_rewind_history() {
        let (dir, player) = snes_test_player(
            "unko-snes-start-mouse-rewind",
            SnesPortDevice::Mouse,
            SnesPortDevice::Gamepad,
        );
        assert!(
            !player.rewind_enabled,
            "a configured SNES Mouse disables rewind from startup"
        );
        assert!(
            player.rewind.oldest().is_none(),
            "startup pushes no rewind keyframe while a peripheral is active"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_with_mouse_records_no_rewind_keyframe() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-reset-mouse-rewind",
            SnesPortDevice::Mouse,
            SnesPortDevice::Gamepad,
        );
        player.reset();
        assert!(
            player.rewind.oldest().is_none(),
            "reset must not push a rewind keyframe while rewind is disabled"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn paused_device_switch_updates_rewind_eligibility_and_stops_history() {
        let (dir, mut player) = snes_test_player(
            "unko-snes-paused-rewind",
            SnesPortDevice::Gamepad,
            SnesPortDevice::Gamepad,
        );
        player.paused = true;
        player.update_rewind_enabled();
        assert!(player.rewind_enabled, "gamepads allow rewind");
        player.push_rewind_keyframe();
        assert!(player.rewind.oldest().is_some(), "keyframe recorded");

        player.set_snes_port_devices(SnesPortDevice::Mouse, SnesPortDevice::Gamepad);
        assert!(!player.rewind_enabled, "mouse disables rewind immediately");
        assert!(
            player.rewind.oldest().is_none(),
            "device switch clears rewind history while paused"
        );

        let ctx = egui::Context::default();
        player.advance_frame(&ctx);
        assert!(
            player.rewind.oldest().is_none(),
            "paused stepping with a mouse records no rewind keyframe"
        );
        assert!(player.rewind.inputs.is_empty());
        assert!(
            !player.rewind_step(&ctx),
            "rewind refuses while a peripheral is active"
        );
        assert!(
            player.message.contains("Mouse") || player.message.contains("peripheral"),
            "{}",
            player.message
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snes_without_ipl_is_a_clear_error() {
        let dir = std::env::temp_dir().join(format!("unko-snes-noipl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let rom_path = dir.join("Snes.sfc");
        fs::write(&rom_path, snes_lorom()).expect("rom");
        let entries = crate::library::probe_path_any(&rom_path).expect("probe");
        let settings = Settings {
            save_dir: dir.join("saves"),
            ..Settings::default()
        };
        match Player::start_with(&entries[0], &settings, GameProperties::default()) {
            Ok(_) => panic!("missing IPL must fail"),
            Err(error) => assert!(error.contains("SNES IPL"), "{error}"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn n64_image_boots_to_blank_frames() {
        let dir = std::env::temp_dir().join(format!("unko-n64-start-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let rom_path = dir.join("Game.z64");
        let mut rom = vec![0u8; 0x100];
        rom[0x00..0x04].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        rom[0x20..0x20 + 8].copy_from_slice(b"Game    ");
        rom[0x3C] = b'N';
        rom[0x3D] = b'D';
        rom[0x3E] = b'E';
        // IPL3: beq zero,zero,-1 ; nop (a valid endless loop).
        rom[0x80..0x84].copy_from_slice(&0x1000_FFFFu32.to_be_bytes());
        fs::write(&rom_path, &rom).expect("rom");
        let entries = crate::library::probe_path_any(&rom_path).expect("probe");
        assert_eq!(entries[0].system, "n64");
        let settings = Settings {
            save_dir: dir.join("saves"),
            ..Settings::default()
        };
        let mut player = Player::start_with(&entries[0], &settings, GameProperties::default())
            .expect("start N64 scaffold");
        assert_eq!(player.core.info().system, unko_core::SystemId::Other("n64"));
        let stats = player.core.run_frame().expect("placeholder frame");
        assert_eq!(stats.frames, 1);
        assert_eq!(player.core.video().width, 640);
        let adapter = player
            .core
            .as_any()
            .downcast_ref::<crate::n64::N64Adapter>()
            .expect("N64 adapter");
        assert_eq!(
            adapter.inner().cartridge().expect("cart").header().title,
            "Game"
        );
        assert_eq!(adapter.inner().machine().expect("machine").frames, 1);
        let state_path = player.state_path(player.slot);
        fs::create_dir_all(&player.save_dir).expect("save dir");
        // A held slot lock or an uncreatable lock path must not break an N64
        // stop: there is no state to write, so no lock is needed.
        let held = RecoveryLock::acquire(&state_path).expect("hold lock");
        player
            .shutdown()
            .expect("N64 stop should succeed without a state");
        assert!(!state_path.exists(), "N64 must not write a state file");
        drop(held);
        let lock_path = legacy_lock_path(&state_path);
        let _ = fs::remove_file(&lock_path);
        fs::create_dir_all(&lock_path).expect("lock dir");
        player
            .shutdown()
            .expect("N64 stop should succeed with uncreatable lock path");
        assert!(!state_path.exists(), "N64 must not write a state file");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Real-title verification through `start_with`; opt in with env vars:
    /// UNKO_SNES_ROM, UNKO_SNES_IPL, optional UNKO_SNES_CX4/UNKO_SNES_OUT.
    #[test]
    #[ignore = "requires a commercial SNES ROM and firmware (env paths)"]
    fn snes_real_title_through_start_with() {
        let (Ok(rom_path), Ok(ipl_path)) = (
            std::env::var("UNKO_SNES_ROM"),
            std::env::var("UNKO_SNES_IPL"),
        ) else {
            return;
        };
        let frames: u32 = std::env::var("UNKO_SNES_FRAMES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(600);
        let out = std::env::var("UNKO_SNES_OUT")
            .unwrap_or_else(|_| "/tmp/unko-snes-start.f32".to_owned());
        // Discover through the recursive library scan, exactly as the GUI does,
        // and fall back to a direct probe if the parent scan misses it.
        let rom_file = std::path::Path::new(&rom_path);
        let parent = rom_file
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."));
        let entry = crate::library::scan_any(parent)
            .into_iter()
            .find(|entry| entry.source.display_path() == rom_path)
            .or_else(|| {
                crate::library::probe_path_any(rom_file)
                    .ok()
                    .and_then(|entries| entries.into_iter().next())
            })
            .expect("discover SNES entry");
        let mut settings = Settings {
            save_dir: std::env::temp_dir().join("unko-snes-start-saves"),
            snes_ipl: PathBuf::from(ipl_path),
            ..Settings::default()
        };
        if let Ok(cx4) = std::env::var("UNKO_SNES_CX4") {
            settings.snes_cx4 = PathBuf::from(cx4);
        }
        let mut player = Player::start_with(&entry, &settings, GameProperties::default())
            .expect("start SNES title");
        let mut bytes = Vec::new();
        for _ in 0..frames {
            player.core.run_frame().expect("frame");
            for sample in player.core.audio().samples {
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
        }
        fs::write(&out, &bytes).expect("write audio");
        // Debugger exercise after the audio capture so the gate is unaffected.
        let before = player
            .snes_debug_peek(unko_snes_api::DebugSpace::Wram, 0x100)
            .unwrap_or(0);
        player.snes_debug_poke(unko_snes_api::DebugSpace::Wram, 0x100, before ^ 0xFF);
        let after = player
            .snes_debug_peek(unko_snes_api::DebugSpace::Wram, 0x100)
            .unwrap_or(0);
        player.snes_debug_poke(unko_snes_api::DebugSpace::Wram, 0x100, before);
        println!("poke wram 000100: {before:02X} -> {after:02X}");
        let rom_before = player
            .snes_debug_peek(unko_snes_api::DebugSpace::Rom, 0)
            .unwrap_or(0);
        player.snes_debug_poke(unko_snes_api::DebugSpace::Rom, 0, rom_before ^ 0xFF);
        let rom_after = player
            .snes_debug_peek(unko_snes_api::DebugSpace::Rom, 0)
            .unwrap_or(0);
        player.snes_debug_poke(unko_snes_api::DebugSpace::Rom, 0, rom_before);
        println!("poke rom 000000: {rom_before:02X} -> {rom_after:02X}");
        if let Ok(bytes) = player.snes_patch(unko_snes_api::DebugSpace::Wram, 0x300, "LDA #$42") {
            println!("assembled at 000300: {bytes:02X?}");
        }
        if let Some(pc) = player.snes_pc() {
            player.debug.snes_breaks.push(pc);
            let hit = player.snes_run_to_breakpoint(&egui::Context::default(), 4);
            player.debug.snes_breaks.clear();
            println!("breakpoint {pc:06X} -> {hit:?}");
        }
        let debug = player.snes_debug();
        if let Some(view) = debug {
            let pc = (u32::from(view.cpu.pbr) << 16) | u32::from(view.cpu.pc);
            let listing = player.snes_listing(pc, 4);
            println!(
                "listing at {:02X}:{:04X}: {}",
                view.cpu.pbr,
                view.cpu.pc,
                listing
                    .iter()
                    .map(|row| row.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
        }
        println!(
            "wrote {out} frames={frames} core={} video={}x{} debug={}",
            player.core_id,
            player.core.video().width,
            player.core.video().height,
            debug.map_or_else(
                || "none".to_owned(),
                |view| format!(
                    "cpu={:02X}:{:04X} ppu line={} dot={} dsp_samples={}",
                    view.cpu.pbr, view.cpu.pc, view.ppu.line, view.ppu.dot, view.dsp.samples
                )
            )
        );
    }
}
