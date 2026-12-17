//! Save-state slot naming, metadata and pruning.
//!
//! A game's states already live at `<stem>.<core>.slotN.state` with a
//! `64x60` RGBA `.thumb` sidecar. This module adds a `.meta` sidecar with a
//! user-visible name, the emulated frame and the save time, and keeps the
//! three files of a slot in sync.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// Eight-byte magic prefix of an Unko save state, when it is a safe filename
/// component.
fn state_magic(state: &[u8]) -> Option<&str> {
    if state.len() < 8 || &state[..6] != b"UNKOST" {
        return None;
    }
    let magic = std::str::from_utf8(&state[..8]).ok()?;
    if magic.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        Some(magic)
    } else {
        None
    }
}

/// Reads only the 8-byte magic header of an existing state file.
fn read_state_magic(path: &Path) -> io::Result<Option<String>> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let mut header = [0u8; 8];
    match file.read_exact(&mut header) {
        Ok(()) => {}
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::NotFound
            ) =>
        {
            return Ok(None);
        }
        Err(err) => return Err(err),
    }
    Ok(state_magic(&header).map(str::to_owned))
}

fn is_backup_state_name(name: &str) -> bool {
    let Some(magic) = name.strip_suffix(".state") else {
        return false;
    };
    !magic.is_empty() && magic.chars().all(|ch| ch.is_ascii_alphanumeric())
}

fn validate_backup_destination(backup: &Path) -> io::Result<()> {
    match fs::symlink_metadata(backup) {
        Ok(meta) if meta.file_type().is_file() => Ok(()),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "state backup path exists and is not a regular file",
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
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

    /// Backup path for a state written in an older Unko format.
    fn backup_path(&self, slot: u8, magic: &str) -> Option<PathBuf> {
        if magic.is_empty() || !magic.chars().all(|ch| ch.is_ascii_alphanumeric()) {
            return None;
        }
        Some(
            self.directory
                .join(format!("{}.slot{slot}.{magic}.state", self.prefix)),
        )
    }

    /// Creates a uniquely named file in the store directory.
    fn create_temp_file(&self, slot: u8, label: &str) -> io::Result<(PathBuf, fs::File)> {
        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        for _ in 0..32 {
            let seq = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = self.directory.join(format!(
                "{}.slot{slot}.{pid}-{seq}-{nanos}.{label}.tmp",
                self.prefix
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => return Ok((path, file)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create a unique state temporary file",
        ))
    }

    /// Writes `state` to a uniquely named temporary file in the store directory.
    fn write_temp_state(&self, slot: u8, state: &[u8]) -> io::Result<PathBuf> {
        let (path, mut file) = self.create_temp_file(slot, "state")?;
        if let Err(err) = file.write_all(state) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(err);
        }
        Ok(path)
    }

    /// Copies the live old-format state into the backup path atomically.
    ///
    /// The copy goes through a uniquely named temporary file and is published
    /// with fs::rename, so it works without hard-link support and never exposes
    /// a partial backup. A regular existing backup is replaced with the latest
    /// old-format checkpoint; a non-file destination is an error.
    fn preserve_backup(
        &self,
        slot: u8,
        live: &Path,
        backup: &Path,
        expected_magic: &str,
    ) -> io::Result<()> {
        validate_backup_destination(backup)?;
        let mut source = match fs::File::open(live) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };
        let permissions = source.metadata()?.permissions();
        let (temp_backup, mut destination) = self.create_temp_file(slot, "backup")?;
        if let Err(err) = fs::set_permissions(&temp_backup, permissions) {
            drop(destination);
            let _ = fs::remove_file(&temp_backup);
            return Err(err);
        }
        if let Err(err) = io::copy(&mut source, &mut destination) {
            drop(destination);
            let _ = fs::remove_file(&temp_backup);
            return Err(err);
        }
        drop(destination);
        drop(source);
        let copied_magic = match read_state_magic(&temp_backup) {
            Ok(magic) => magic,
            Err(err) => {
                let _ = fs::remove_file(&temp_backup);
                return Err(err);
            }
        };
        if copied_magic.as_deref() != Some(expected_magic) {
            // Another writer replaced the live file with a different format;
            // that writer owns the backup for the new format.
            let _ = fs::remove_file(&temp_backup);
            return Ok(());
        }
        if let Err(err) = validate_backup_destination(backup) {
            let _ = fs::remove_file(&temp_backup);
            return Err(err);
        }
        if let Err(err) = fs::rename(&temp_backup, backup) {
            let _ = fs::remove_file(&temp_backup);
            return Err(err);
        }
        Ok(())
    }

    /// Writes a slot's state, preserving an older format in a backup sibling.
    ///
    /// The new state is written to a temporary file and renamed into place.
    /// When the slot already holds an Unko `UNKOST` state with a different
    /// 8-byte format magic, the existing file is copied to the latest backup at
    /// `<stem>.<core>.slotN.<old_magic>.state` before the rename. Same-format
    /// and non-Unko files are overwritten normally.
    ///
    /// # Errors
    ///
    /// Returns the filesystem error when the backup or state write fails.
    pub fn write_state(&self, slot: u8, state: &[u8]) -> io::Result<()> {
        let live = self.state_path(slot);
        let live_permissions = match fs::metadata(&live) {
            Ok(meta) => Some(meta.permissions()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let old_magic = read_state_magic(&live)?;
        let backup = match (old_magic.as_deref(), state_magic(state)) {
            (Some(old), Some(new)) if old != new => self
                .backup_path(slot, old)
                .map(|path| (path, old.to_owned())),
            _ => None,
        };
        let temp = self.write_temp_state(slot, state)?;
        if let Some(permissions) = live_permissions {
            if let Err(err) = fs::set_permissions(&temp, permissions) {
                let _ = fs::remove_file(&temp);
                return Err(err);
            }
        }
        if let Some((backup, expected_magic)) = backup {
            if let Err(err) = self.preserve_backup(slot, &live, &backup, &expected_magic) {
                let _ = fs::remove_file(&temp);
                return Err(err);
            }
        }
        if let Err(err) = fs::rename(&temp, &live) {
            let _ = fs::remove_file(&temp);
            return Err(err);
        }
        Ok(())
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

    /// Reads a slot's metadata, falling back to the default name.
    #[must_use]
    pub fn read_meta(&self, slot: u8) -> SlotMeta {
        let mut meta = fs::read_to_string(self.meta_path(slot))
            .map(|text| SlotMeta::from_text(&text))
            .unwrap_or(SlotMeta {
                name: String::new(),
                frame: 0,
                saved_unix: 0,
            });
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
        fs::write(self.meta_path(slot), meta.to_text())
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
            has_thumb: self.thumb_path(slot).is_file(),
        }
    }

    /// Information for every frontend slot.
    #[must_use]
    pub fn list(&self) -> Vec<SlotInfo> {
        (0..SLOT_COUNT).map(|slot| self.info(slot)).collect()
    }

    /// Versioned backup files owned by one slot.
    fn backup_paths(&self, slot: u8) -> io::Result<Vec<PathBuf>> {
        let prefix = format!("{}.slot{slot}.", self.prefix);
        let entries = match fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix(&prefix) else {
                continue;
            };
            if is_backup_state_name(rest) && entry.file_type()?.is_file() {
                paths.push(entry.path());
            }
        }
        Ok(paths)
    }

    /// Removes a state, its versioned backups and both sidecars. Missing files
    /// are ignored.
    ///
    /// # Errors
    ///
    /// Returns any filesystem error other than "not found".
    pub fn delete(&self, slot: u8) -> io::Result<()> {
        let mut paths = vec![
            self.state_path(slot),
            self.thumb_path(slot),
            self.meta_path(slot),
        ];
        paths.extend(self.backup_paths(slot)?);
        for path in paths {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    /// Deletes thumbnail/metadata sidecars and versioned backups whose live
    /// state file is missing.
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
            if kind != "thumb" && kind != "meta" && !is_backup_state_name(kind) {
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
    /// # Errors
    ///
    /// Returns the first filesystem error.
    pub fn clear(&self) -> io::Result<()> {
        for slot in 0..SLOT_COUNT {
            self.delete(slot)?;
        }
        Ok(())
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
mod tests {
    use super::*;

    fn temp_store(name: &str) -> (PathBuf, SlotStore) {
        let dir = std::env::temp_dir().join(format!("unko-slots-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        let store = SlotStore::new(&dir, "Contra (USA)-deadbeef", "nes_accuracy_core");
        (dir, store)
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
        let magic = legacy_magic();
        let backup = store.backup_path(1, &magic).expect("backup path");
        fs::write(store.state_path(1), b"state").expect("state");
        fs::write(store.thumb_path(1), b"thumb").expect("thumb");
        fs::write(store.meta_path(1), b"meta").expect("meta");
        fs::write(&backup, b"backup").expect("backup");
        store.delete(1).expect("delete");
        assert!(!store.state_path(1).exists());
        assert!(!store.thumb_path(1).exists());
        assert!(!store.meta_path(1).exists());
        assert!(!backup.exists());
        // A second delete is a no-op.
        store.delete(1).expect("repeat delete");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_removes_only_orphaned_sidecars() {
        let (dir, store) = temp_store("prune");
        let magic = legacy_magic();
        let backup1 = store.backup_path(1, &magic).expect("backup path");
        let backup2 = store.backup_path(2, &magic).expect("backup path");
        let backup3 = store.backup_path(3, &magic).expect("backup path");
        // Complete slot 1, with an older-format backup.
        fs::write(store.state_path(1), b"state").expect("state1");
        fs::write(store.thumb_path(1), b"thumb").expect("thumb1");
        fs::write(store.meta_path(1), b"meta").expect("meta1");
        fs::write(&backup1, b"backup1").expect("backup1");
        // Slot 2 has sidecars and a backup but no state.
        fs::write(store.thumb_path(2), b"thumb").expect("thumb2");
        fs::write(store.meta_path(2), b"meta").expect("meta2");
        fs::write(&backup2, b"backup2").expect("backup2");
        // Slot 3 has a state and backup but no sidecars.
        fs::write(store.state_path(3), b"state").expect("state3");
        fs::write(&backup3, b"backup3").expect("backup3");
        assert_eq!(store.prune_orphans().expect("prune"), 3);
        assert!(store.state_path(1).exists());
        assert!(store.thumb_path(1).exists());
        assert!(store.meta_path(1).exists());
        assert!(backup1.exists());
        assert!(!store.thumb_path(2).exists());
        assert!(!store.meta_path(2).exists());
        assert!(!backup2.exists());
        assert!(store.state_path(3).exists());
        assert!(backup3.exists());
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
        let magic = legacy_magic();
        let mut backups = Vec::new();
        for slot in [0u8, 5, 9] {
            fs::write(store.state_path(slot), b"state").expect("state");
            fs::write(store.thumb_path(slot), b"thumb").expect("thumb");
            let backup = store.backup_path(slot, &magic).expect("backup path");
            fs::write(&backup, b"backup").expect("backup");
            backups.push(backup);
        }
        store.clear().expect("clear");
        for slot in 0..SLOT_COUNT {
            assert!(!store.state_path(slot).exists());
            assert!(!store.thumb_path(slot).exists());
        }
        for backup in backups {
            assert!(!backup.exists());
        }
        let _ = fs::remove_dir_all(dir);
    }

    fn state_with_version(version: u8, payload: &[u8]) -> Vec<u8> {
        let mut state = format!("UNKOST2{version}").into_bytes();
        state.extend_from_slice(payload);
        state
    }

    fn legacy_magic() -> String {
        state_magic(&state_with_version(3, b""))
            .expect("magic")
            .to_owned()
    }

    #[test]
    fn write_state_backs_up_an_older_state_version() {
        let (dir, store) = temp_store("write-backup");
        let old = state_with_version(3, b"old payload");
        let new = state_with_version(4, b"new payload");
        store.write_state(1, &old).expect("first write");
        assert_eq!(fs::read(store.state_path(1)).expect("old state"), old);

        store.write_state(1, &new).expect("second write");
        assert_eq!(fs::read(store.state_path(1)).expect("new state"), new);
        let old_magic = state_magic(&old).expect("old magic");
        let backup = store.backup_path(1, old_magic).expect("backup path");
        let expected = format!("Contra (USA)-deadbeef.nes_accuracy_core.slot1.{old_magic}.state");
        assert_eq!(
            backup.file_name().and_then(|name| name.to_str()),
            Some(expected.as_str())
        );
        assert_eq!(fs::read(&backup).expect("backup state"), old);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn write_state_overwrites_same_version_and_non_unko_states() {
        let (dir, store) = temp_store("write-overwrite");
        let first = state_with_version(4, b"first");
        let second = state_with_version(4, b"second");
        store.write_state(2, &first).expect("first write");
        store.write_state(2, &second).expect("same version");
        assert_eq!(fs::read(store.state_path(2)).expect("state"), second);
        let magic = state_magic(&second).expect("magic");
        let backup = store.backup_path(2, magic).expect("backup path");
        assert!(!backup.exists());
        assert_eq!(fs::read_dir(&dir).expect("dir").count(), 1);

        // A non-Unko file is replaced normally with no backup.
        fs::write(store.state_path(2), b"not a state").expect("raw state");
        store.write_state(2, &second).expect("overwrite raw");
        assert_eq!(fs::read(store.state_path(2)).expect("state"), second);
        assert_eq!(fs::read_dir(&dir).expect("dir").count(), 1);

        // A short header (UnexpectedEof) is also treated as no known magic.
        fs::write(store.state_path(2), b"tiny").expect("short state");
        store.write_state(2, &second).expect("overwrite short");
        assert_eq!(fs::read(store.state_path(2)).expect("state"), second);
        assert_eq!(fs::read_dir(&dir).expect("dir").count(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn write_state_replaces_existing_regular_backup_with_live_old_state() {
        let (dir, store) = temp_store("write-existing-backup");
        let old = state_with_version(3, b"live old");
        let new = state_with_version(4, b"new");
        store.write_state(1, &old).expect("first write");
        let old_magic = state_magic(&old).expect("old magic");
        let backup = store.backup_path(1, old_magic).expect("backup path");
        fs::write(&backup, b"earlier preserved state").expect("existing backup");
        store.write_state(1, &new).expect("replace old version");
        assert_eq!(fs::read(&backup).expect("backup"), old);
        assert_eq!(fs::read(store.state_path(1)).expect("live"), new);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_state_propagates_permission_denied_live_state_error() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("write-live-permission");
        let live = store.state_path(1);
        let old = state_with_version(3, b"old");
        fs::write(&live, &old).expect("old state");
        fs::set_permissions(&live, fs::Permissions::from_mode(0o000)).expect("chmod 000");
        if fs::File::open(&live).is_ok() {
            // Root (or a process with equivalent capabilities) can still read
            // a mode-000 file, so this test cannot observe PermissionDenied.
            let _ = fs::set_permissions(&live, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let new = state_with_version(4, b"new");
        let err = store.write_state(1, &new).expect_err("must fail");
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        fs::set_permissions(&live, fs::Permissions::from_mode(0o600)).expect("restore mode");
        assert_eq!(fs::read(&live).expect("live unchanged"), old);
        let names: Vec<_> = fs::read_dir(&dir)
            .expect("dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(
            names.len(),
            1,
            "no temp file should be left behind: {names:?}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn write_state_errors_when_backup_path_is_a_directory() {
        let (dir, store) = temp_store("write-backup-dir");
        let old = state_with_version(3, b"old");
        let new = state_with_version(4, b"new");
        store.write_state(1, &old).expect("first write");
        let old_magic = state_magic(&old).expect("old magic");
        let backup = store.backup_path(1, old_magic).expect("backup path");
        fs::create_dir_all(&backup).expect("blocking dir");
        let err = store.write_state(1, &new).expect_err("must fail");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(store.state_path(1)).expect("live intact"), old);
        let names: Vec<_> = fs::read_dir(&dir)
            .expect("dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(
            names.len(),
            2,
            "only live state and blocking dir should remain: {names:?}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn write_state_propagates_unreadable_live_state_error() {
        let (dir, store) = temp_store("write-live-dir");
        let live = store.state_path(1);
        fs::create_dir_all(&live).expect("live dir");
        let new = state_with_version(4, b"new");
        store
            .write_state(1, &new)
            .expect_err("directory live state must error");
        assert!(live.is_dir(), "live directory must remain untouched");
        let names: Vec<_> = fs::read_dir(&dir)
            .expect("dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(
            names.len(),
            1,
            "no temp file should be left behind: {names:?}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_state_preserves_live_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, store) = temp_store("write-permissions");
        let old = state_with_version(3, b"old");
        let new = state_with_version(4, b"new");
        let live = store.state_path(1);
        fs::write(&live, &old).expect("old state");
        fs::set_permissions(&live, fs::Permissions::from_mode(0o600)).expect("chmod live");
        store.write_state(1, &new).expect("replace old version");
        assert_eq!(fs::read(&live).expect("live"), new);
        let live_mode = fs::metadata(&live)
            .expect("live metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(live_mode, 0o600);
        let old_magic = state_magic(&old).expect("old magic");
        let backup = store.backup_path(1, old_magic).expect("backup path");
        let backup_mode = fs::metadata(&backup)
            .expect("backup metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(backup_mode, 0o600);
        let _ = fs::remove_dir_all(dir);
    }
}
