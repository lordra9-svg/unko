//! Per-platform emulator profiles (Phase 0: presets, schema and pure logic).
//!
//! A platform is one compiled-in preset (NES, SNES, N64) with one independent
//! profile file under the portable data root:
//!
//! ```text
//! <data_root>/profiles/<preset-id>.conf
//! ```
//!
//! Profile files use the same small explicit `key=value` format as
//! `unko.conf`: comments start with `#`, blank lines are ignored, unknown
//! keys are ignored for forward compatibility, and serialization is
//! deterministic. Relative paths are stored relative to the portable data root
//! when possible and resolved through `paths::resolve_from`; moving the data
//! root keeps them valid.
//!
//! This module is intentionally pure: it does not touch `Settings`, the
//! library, the player, the UI or a running process. External argument
//! templates are tokenized without invoking a shell, and each placeholder
//! expands to literal argument text (one argument, safe for spaces and quotes).

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::paths;

/// Subdirectory of the portable data root that holds profile files.
pub const PROFILES_DIR: &str = "profiles";

/// Built-in content probe identifier for NES/FDS/UNIF (existing `unko-rom` probe).
pub const PROBE_NES: &str = "unko-rom-nes-fds-unif";
/// Built-in content probe identifier for SNES cartridge headers.
pub const PROBE_SNES: &str = "snes-header";
/// Built-in content probe identifier for N64 image signatures.
pub const PROBE_N64: &str = "n64-signature";

/// Legacy `unko.conf` keys that describe NES core options and belong to the
/// NES profile after migration.
pub const NES_CORE_OPTION_KEYS: &[&str] = &[
    "region",
    "fds_speed",
    "fds_auto_side",
    "ppu_reset",
    "mmc3_alternate",
    "ram_clear",
];

/// Placeholders supported in external argument templates.
pub const SUPPORTED_PLACEHOLDERS: &[&str] = &[
    "rom",
    "title",
    "platform",
    "core",
    "save_dir",
    "profile_dir",
    "game_path",
];

/// Default wait-for-exit setting for external profiles.
pub const DEFAULT_WAIT: bool = true;

/// A compiled-in platform preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformPreset {
    /// Stable lowercase preset identifier (also the profile file stem).
    pub id: &'static str,
    /// Human-readable display name.
    pub name: &'static str,
    /// Default built-in core identifier.
    pub default_core: &'static str,
    /// Default lowercase ROM extensions for this platform.
    pub extensions: &'static [&'static str],
    /// Stable identifier of the built-in content probe.
    pub probe: &'static str,
    /// BIOS/firmware keys (`bios_<key>`) valid for built-in profiles.
    pub bios_keys: &'static [&'static str],
    /// Built-in core-option keys valid in profiles for this platform.
    pub core_option_keys: &'static [&'static str],
}

/// The compiled-in platform preset table, in display order.
pub static PRESETS: &[PlatformPreset] = &[
    PlatformPreset {
        id: "nes",
        name: "NES / Famicom",
        default_core: "nes_accuracy_core",
        extensions: &["nes", "fds", "unf"],
        probe: PROBE_NES,
        bios_keys: &["fds"],
        core_option_keys: NES_CORE_OPTION_KEYS,
    },
    PlatformPreset {
        id: "snes",
        name: "Super Nintendo",
        default_core: "snes_accuracy_core",
        extensions: &["sfc", "smc", "fig", "swc"],
        probe: PROBE_SNES,
        bios_keys: &["ipl", "cx4", "dsp1"],
        core_option_keys: &[],
    },
    PlatformPreset {
        id: "n64",
        name: "Nintendo 64",
        default_core: "n64_accuracy_core",
        extensions: &["z64", "n64", "v64"],
        probe: PROBE_N64,
        bios_keys: &[],
        core_option_keys: &[],
    },
];

/// Looks up a preset by its stable lowercase id.
#[must_use]
pub fn preset(id: &str) -> Option<&'static PlatformPreset> {
    PRESETS.iter().find(|preset| preset.id == id)
}

/// Which backend a profile selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    /// Built-in Unko core selected from the registry.
    BuiltIn,
    /// User-supplied external emulator executable.
    External,
}

impl BackendKind {
    /// Stable configuration name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::BuiltIn => "built-in",
            Self::External => "external",
        }
    }

    /// Parses a configuration name.
    #[must_use]
    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "built-in" => Some(Self::BuiltIn),
            "external" => Some(Self::External),
            _ => None,
        }
    }
}

/// Archive handling policy for external profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArchivePolicy {
    /// Extract a single-file archive member to the external cache directory.
    #[default]
    Temp,
    /// Reject archives instead of extracting them.
    Reject,
}

impl ArchivePolicy {
    /// Stable configuration name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Temp => "temp",
            Self::Reject => "reject",
        }
    }

    /// Parses a configuration name.
    #[must_use]
    pub fn from_name(value: &str) -> Option<Self> {
        match value {
            "temp" => Some(Self::Temp),
            "reject" | "off" | "never" => Some(Self::Reject),
            _ => None,
        }
    }
}

/// Built-in backend fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltInBackend {
    /// Core identifier that must exist in the built-in registry.
    pub core: String,
    /// Preset-filtered BIOS/firmware paths keyed without the `bios_` prefix
    /// (for example `fds` for `bios_fds`).
    pub bios: BTreeMap<String, PathBuf>,
    /// Core-specific option key/value entries (unknown keys tolerated on read).
    pub options: BTreeMap<String, String>,
}

/// External-emulator backend fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalBackend {
    /// Emulator executable path.
    pub executable: PathBuf,
    /// Optional working directory; `None` defaults to the executable folder at launch.
    pub working_dir: Option<PathBuf>,
    /// Optional emulator core path exposed as `{core}`.
    pub core: Option<PathBuf>,
    /// Argument template string.
    pub arguments: String,
    /// Whether to wait/track the child until exit.
    pub wait: bool,
    /// Archive handling policy.
    pub extract_archives: ArchivePolicy,
    /// Explicit environment additions keyed by variable name.
    pub env: BTreeMap<String, String>,
}

impl Default for ExternalBackend {
    fn default() -> Self {
        Self {
            executable: PathBuf::new(),
            working_dir: None,
            core: None,
            arguments: String::new(),
            wait: DEFAULT_WAIT,
            extract_archives: ArchivePolicy::Temp,
            env: BTreeMap::new(),
        }
    }
}

/// Backend-specific profile configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileBackend {
    /// Built-in Unko core.
    BuiltIn(BuiltInBackend),
    /// User-configured external emulator.
    External(ExternalBackend),
}

impl ProfileBackend {
    /// Which backend kind this configuration selects.
    #[must_use]
    pub const fn kind(&self) -> BackendKind {
        match self {
            Self::BuiltIn(_) => BackendKind::BuiltIn,
            Self::External(_) => BackendKind::External,
        }
    }
}

/// One platform profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformProfile {
    /// Platform preset id (must match a known preset to be valid).
    pub id: String,
    /// Display name shown in the UI.
    pub name: String,
    /// Selected backend and its fields.
    pub backend: ProfileBackend,
    /// Additional ROM root folders (relative paths resolve under the data root).
    pub rom_roots: Vec<PathBuf>,
    /// Optional extension override; `None` uses the preset defaults.
    pub extensions: Option<Vec<String>>,
    /// Optional per-platform save directory; `None` inherits the global one.
    pub save_dir: Option<PathBuf>,
}

impl PlatformProfile {
    /// Creates a default built-in profile for `preset`.
    #[must_use]
    pub fn new(preset: &PlatformPreset) -> Self {
        Self {
            id: preset.id.to_string(),
            name: preset.name.to_string(),
            backend: ProfileBackend::BuiltIn(BuiltInBackend {
                core: preset.default_core.to_string(),
                bios: BTreeMap::new(),
                options: BTreeMap::new(),
            }),
            rom_roots: Vec::new(),
            extensions: None,
            save_dir: None,
        }
    }

    /// Looks up the preset for this profile's id.
    #[must_use]
    pub fn preset(&self) -> Option<&'static PlatformPreset> {
        preset(&self.id)
    }

    /// The selected backend kind.
    #[must_use]
    pub const fn backend_kind(&self) -> BackendKind {
        self.backend.kind()
    }

    /// Extensions after applying preset defaults when no override is set.
    #[must_use]
    pub fn effective_extensions(&self) -> Vec<String> {
        if let Some(extensions) = &self.extensions {
            return extensions.clone();
        }
        self.preset().map_or_else(Vec::new, |preset| {
            preset
                .extensions
                .iter()
                .map(|extension| (*extension).to_string())
                .collect()
        })
    }

    /// Parses profile text, resolving relative paths against `data_root`.
    pub fn parse(text: &str, source: &str, data_root: &Path) -> Result<Self, ProfileError> {
        parse_profile(text, source, data_root)
    }

    /// Reads and parses a profile file.
    pub fn load(path: &Path, data_root: &Path) -> Result<Self, ProfileError> {
        load_profile(path, data_root)
    }

    /// Serializes the profile deterministically.
    #[must_use]
    pub fn to_text(&self, data_root: &Path) -> String {
        let mut text = String::new();
        text.push_str(&format!("id={}\n", self.id));
        text.push_str(&format!("name={}\n", self.name));
        text.push_str(&format!("backend={}\n", self.backend.kind().name()));
        for root in &self.rom_roots {
            text.push_str(&format!(
                "rom_root={}\n",
                paths::store_relative(root, data_root)
            ));
        }
        if let Some(extensions) = &self.extensions {
            text.push_str(&format!("extensions={}\n", extensions.join(",")));
        }
        if let Some(save_dir) = &self.save_dir {
            text.push_str(&format!(
                "save_dir={}\n",
                paths::store_relative(save_dir, data_root)
            ));
        }
        match &self.backend {
            ProfileBackend::BuiltIn(backend) => {
                text.push_str(&format!("core={}\n", backend.core));
                for (key, path) in &backend.bios {
                    if !path.as_os_str().is_empty() {
                        text.push_str(&format!(
                            "bios_{key}={}\n",
                            paths::store_relative(path, data_root)
                        ));
                    }
                }
                for (key, value) in &backend.options {
                    text.push_str(&format!("{key}={value}\n"));
                }
            }
            ProfileBackend::External(backend) => {
                text.push_str(&format!(
                    "executable={}\n",
                    paths::store_relative(&backend.executable, data_root)
                ));
                if let Some(working_dir) = &backend.working_dir {
                    text.push_str(&format!(
                        "working_dir={}\n",
                        paths::store_relative(working_dir, data_root)
                    ));
                }
                if let Some(core) = &backend.core {
                    text.push_str(&format!(
                        "core={}\n",
                        paths::store_relative(core, data_root)
                    ));
                }
                text.push_str(&format!("arguments={}\n", backend.arguments));
                text.push_str(&format!("wait={}\n", backend.wait));
                text.push_str(&format!(
                    "extract_archives={}\n",
                    backend.extract_archives.name()
                ));
                for (name, value) in &backend.env {
                    text.push_str(&format!("env.{name}={value}\n"));
                }
            }
        }
        text
    }

    /// Writes the profile to `path`, creating parent directories if needed.
    pub fn save(&self, path: &Path, data_root: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                fs::create_dir_all(dir)?;
            }
        }
        fs::write(path, self.to_text(data_root))
    }

    /// Validates the profile, optionally checking a list of available core ids.
    ///
    /// The filesystem executable check is separate in [`check_executable`].
    #[must_use]
    pub fn validate(&self, available_cores: Option<&[&str]>) -> Vec<ProfileIssue> {
        let mut issues = Vec::new();
        let preset = if self.id.trim().is_empty() {
            issues.push(ProfileIssue::error("id", "platform id is required"));
            None
        } else {
            match preset(&self.id) {
                Some(preset) => Some(preset),
                None => {
                    issues.push(ProfileIssue::error(
                        "id",
                        format!("unknown platform preset '{}'", self.id),
                    ));
                    None
                }
            }
        };
        if let Some(extensions) = &self.extensions {
            if extensions.is_empty() {
                issues.push(ProfileIssue::error(
                    "extensions",
                    "extensions must contain at least one token",
                ));
            }
            for token in extensions {
                if !is_valid_extension(token) {
                    issues.push(ProfileIssue::error(
                        "extensions",
                        format!("invalid extension token '{}'", token),
                    ));
                }
            }
        }
        match &self.backend {
            ProfileBackend::BuiltIn(backend) => {
                if backend.core.trim().is_empty() {
                    issues.push(ProfileIssue::error("core", "built-in core is required"));
                } else if let Some(available) = available_cores {
                    if !available.contains(&backend.core.as_str()) {
                        issues.push(ProfileIssue::error(
                            "core",
                            format!("core '{}' is not available in this build", backend.core),
                        ));
                    }
                }
                for (key, path) in &backend.bios {
                    if let Some(preset) = preset {
                        if !preset.bios_keys.contains(&key.as_str()) {
                            issues.push(ProfileIssue::error(
                                format!("bios_{key}"),
                                format!(
                                    "BIOS key 'bios_{key}' is not valid for platform '{}'",
                                    preset.id
                                ),
                            ));
                        }
                    }
                    if path.as_os_str().is_empty() {
                        issues.push(ProfileIssue::error(
                            format!("bios_{key}"),
                            format!("BIOS path 'bios_{key}' is empty"),
                        ));
                    }
                }
            }
            ProfileBackend::External(backend) => {
                if backend.executable.as_os_str().is_empty() {
                    issues.push(ProfileIssue::error("executable", "executable is required"));
                }
                for name in backend.env.keys() {
                    if !is_valid_env_name(name) {
                        issues.push(ProfileIssue::error(
                            format!("env.{name}"),
                            format!("invalid environment variable name '{name}'"),
                        ));
                    }
                }
                match tokenize_arguments(&backend.arguments) {
                    Err(err) => {
                        issues.push(ProfileIssue::error("arguments", err.message));
                    }
                    Ok(tokens) => {
                        for token in &tokens {
                            match parse_segments(token) {
                                Err(err) => {
                                    issues.push(ProfileIssue::error("arguments", err.message));
                                }
                                Ok(segments) => {
                                    let uses_core = segments.iter().any(|segment| {
                                        matches!(segment, Segment::Placeholder("core"))
                                    });
                                    if uses_core && backend.core.is_none() {
                                        issues.push(ProfileIssue::error(
                                            "arguments",
                                            format!(
                                                "arguments use {{core}} but no core path is configured in '{token}'"
                                            ),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        issues
    }
}

/// A profile error scoped to a profile id/source and optional line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileError {
    /// Profile id or path that failed.
    pub profile: String,
    /// 1-based line number, when the error came from a specific line.
    pub line: Option<usize>,
    /// Human-readable description.
    pub message: String,
}

impl ProfileError {
    /// Creates a scoped profile error.
    #[must_use]
    pub fn new(profile: &str, line: Option<usize>, message: impl Into<String>) -> Self {
        Self {
            profile: profile.to_string(),
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for ProfileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(formatter, "{}:{line}: {}", self.profile, self.message),
            None => write!(formatter, "{}: {}", self.profile, self.message),
        }
    }
}

impl std::error::Error for ProfileError {}

/// Severity of a profile validation finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueSeverity {
    /// The profile cannot be launched or saved as-is.
    Error,
    /// Non-blocking finding worth showing in the UI.
    Warning,
}

/// One scoped validation finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileIssue {
    /// Severity of the finding.
    pub severity: IssueSeverity,
    /// Field name (for example `core`, `executable`, `env.NAME`).
    pub field: String,
    /// Human-readable message.
    pub message: String,
}

impl ProfileIssue {
    /// Creates an error-severity finding.
    #[must_use]
    pub fn error(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Error,
            field: field.into(),
            message: message.into(),
        }
    }

    /// Creates a warning-severity finding.
    #[must_use]
    pub fn warning(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Warning,
            field: field.into(),
            message: message.into(),
        }
    }

    /// Whether this finding blocks launch.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        matches!(self.severity, IssueSeverity::Error)
    }
}

/// Parses profile text, resolving relative paths against `data_root`.
pub fn parse_profile(
    text: &str,
    source: &str,
    data_root: &Path,
) -> Result<PlatformProfile, ProfileError> {
    let mut entries: Vec<(usize, String, String)> = Vec::new();
    for (index, raw_line) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(ProfileError::new(
                source,
                Some(line_number),
                "expected key=value",
            ));
        };
        let key = key.trim();
        if key.is_empty() {
            return Err(ProfileError::new(source, Some(line_number), "empty key"));
        }
        entries.push((line_number, key.to_string(), value.trim().to_string()));
    }

    let mut id = String::new();
    let mut name: Option<String> = None;
    let mut backend_value: Option<(usize, String)> = None;
    for (line_number, key, value) in &entries {
        match key.as_str() {
            "id" => id = value.clone(),
            "name" => name = Some(value.clone()),
            "backend" => backend_value = Some((*line_number, value.clone())),
            _ => {}
        }
    }
    let backend_kind = match backend_value {
        None => BackendKind::BuiltIn,
        Some((line_number, value)) => BackendKind::from_name(&value).ok_or_else(|| {
            ProfileError::new(
                source,
                Some(line_number),
                format!("unknown backend '{}'", value),
            )
        })?,
    };
    let preset = preset(&id);
    let name =
        name.unwrap_or_else(|| preset.map_or_else(String::new, |preset| preset.name.to_string()));

    let mut rom_roots = Vec::new();
    let mut extensions = None;
    let mut save_dir = None;
    let mut built_in_core = String::new();
    let mut bios = BTreeMap::new();
    let mut options = BTreeMap::new();
    let mut executable = PathBuf::new();
    let mut working_dir = None;
    let mut external_core = None;
    let mut arguments = String::new();
    let mut wait = DEFAULT_WAIT;
    let mut extract_archives = ArchivePolicy::Temp;
    let mut env = BTreeMap::new();

    for (line_number, key, value) in &entries {
        match key.as_str() {
            "id" | "name" | "backend" => continue,
            "rom_root" => {
                if !value.is_empty() {
                    rom_roots.push(resolve_profile_path(data_root, value));
                }
            }
            "extensions" => {
                extensions = Some(
                    value
                        .split(',')
                        .map(|part| part.trim().to_string())
                        .collect::<Vec<_>>(),
                );
            }
            "save_dir" => {
                save_dir = if value.is_empty() {
                    None
                } else {
                    Some(resolve_profile_path(data_root, value))
                };
            }
            _ => match backend_kind {
                BackendKind::BuiltIn => match key.as_str() {
                    "core" => built_in_core = value.clone(),
                    _ if key.starts_with("bios_") => {
                        let suffix = key.strip_prefix("bios_").unwrap_or("");
                        if !suffix.is_empty() && !value.is_empty() {
                            bios.insert(suffix.to_string(), resolve_profile_path(data_root, value));
                        }
                    }
                    _ if preset
                        .is_some_and(|preset| preset.core_option_keys.contains(&key.as_str())) =>
                    {
                        options.insert(key.clone(), value.clone());
                    }
                    _ => {}
                },
                BackendKind::External => match key.as_str() {
                    "executable" => {
                        executable = if value.is_empty() {
                            PathBuf::new()
                        } else {
                            resolve_profile_path(data_root, value)
                        };
                    }
                    "working_dir" => {
                        working_dir = if value.is_empty() {
                            None
                        } else {
                            Some(resolve_profile_path(data_root, value))
                        };
                    }
                    "core" => {
                        external_core = if value.is_empty() {
                            None
                        } else {
                            Some(resolve_profile_path(data_root, value))
                        };
                    }
                    "arguments" => arguments = value.clone(),
                    "wait" => {
                        wait = parse_bool(value).ok_or_else(|| {
                            ProfileError::new(
                                source,
                                Some(*line_number),
                                format!("invalid boolean '{}'", value),
                            )
                        })?;
                    }
                    "extract_archives" => {
                        extract_archives = ArchivePolicy::from_name(value).ok_or_else(|| {
                            ProfileError::new(
                                source,
                                Some(*line_number),
                                format!("unknown archive policy '{}'", value),
                            )
                        })?;
                    }
                    _ if key.starts_with("env.") => {
                        let name = key.strip_prefix("env.").unwrap_or("");
                        env.insert(name.to_string(), value.clone());
                    }
                    _ => {}
                },
            },
        }
    }

    let backend = match backend_kind {
        BackendKind::BuiltIn => ProfileBackend::BuiltIn(BuiltInBackend {
            core: built_in_core,
            bios,
            options,
        }),
        BackendKind::External => ProfileBackend::External(ExternalBackend {
            executable,
            working_dir,
            core: external_core,
            arguments,
            wait,
            extract_archives,
            env,
        }),
    };
    Ok(PlatformProfile {
        id,
        name,
        backend,
        rom_roots,
        extensions,
        save_dir,
    })
}

/// Reads and parses a profile file.
pub fn load_profile(path: &Path, data_root: &Path) -> Result<PlatformProfile, ProfileError> {
    let source = path.display().to_string();
    let text = fs::read_to_string(path).map_err(|error| {
        ProfileError::new(&source, None, format!("cannot read profile: {error}"))
    })?;
    parse_profile(&text, &source, data_root)
}

/// Resolution base for profile paths.
///
/// Profiles live under `<data_root>/profiles/` while stored paths follow the
/// schema's data-root-relative form (`rom_root=roms/nes`), so relative values
/// resolve against the same portable base as `unko.conf`'s `paths::resolve_from`.
fn resolve_profile_path(data_root: &Path, value: &str) -> PathBuf {
    paths::resolve_from(data_root, Path::new(value))
}

/// Result entry from loading the profiles directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileLoad {
    /// Profile file path.
    pub path: PathBuf,
    /// Preset id inferred from the profile file stem.
    pub profile_id: String,
    /// Parsed profile or its scoped error.
    pub result: Result<PlatformProfile, ProfileError>,
}

/// Returns `<data_root>/profiles`.
#[must_use]
pub fn profiles_dir(data_root: &Path) -> PathBuf {
    data_root.join(PROFILES_DIR)
}

/// Returns `<data_root>/profiles/<preset-id>.conf`.
#[must_use]
pub fn profile_path(data_root: &Path, preset_id: &str) -> PathBuf {
    profiles_dir(data_root).join(format!("{preset_id}.conf"))
}

/// Loads every existing `.conf` profile under `<data_root>/profiles`.
///
/// A missing directory returns an empty list. A malformed profile is returned
/// as a scoped error entry and never hides the valid profiles. Parsed profiles
/// still need [`PlatformProfile::validate`] for semantic checks.
pub fn load_profiles_dir(data_root: &Path) -> std::io::Result<Vec<ProfileLoad>> {
    let dir = profiles_dir(data_root);
    let read = match fs::read_dir(&dir) {
        Ok(read) => read,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut paths = Vec::new();
    for entry in read {
        let entry = entry?;
        let path = entry.path();
        let is_conf = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("conf"));
        if is_conf && path.is_file() {
            paths.push(path);
        }
    }
    paths.sort();
    let mut loads = Vec::with_capacity(paths.len());
    for path in paths {
        let profile_id = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let source = path.display().to_string();
        let result = match fs::read_to_string(&path) {
            Ok(text) => parse_profile(&text, &source, data_root),
            Err(error) => Err(ProfileError::new(
                &source,
                None,
                format!("cannot read profile: {error}"),
            )),
        };
        loads.push(ProfileLoad {
            path,
            profile_id,
            result,
        });
    }
    Ok(loads)
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn is_valid_extension(token: &str) -> bool {
    !token.is_empty()
        && token
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
}

fn is_valid_env_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Checks that an external executable path exists and is a regular file.
pub fn check_executable(path: &Path) -> Result<(), ProfileIssue> {
    if path.as_os_str().is_empty() {
        return Err(ProfileIssue::error("executable", "executable is required"));
    }
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(ProfileIssue::error(
            "executable",
            format!("executable '{}' is not a regular file", path.display()),
        )),
        Err(error) => Err(ProfileIssue::error(
            "executable",
            format!(
                "executable '{}' does not exist or cannot be read: {error}",
                path.display()
            ),
        )),
    }
}

/// Tokenizes an external argument template with quote and escape awareness.
///
/// Supports single and double quotes and backslash escaping of whitespace,
/// quotes and backslashes. Backslashes before other characters stay literal
/// (Windows paths need no doubling), and single quotes perform no escaping.
/// No shell is ever invoked.
pub fn tokenize_arguments(input: &str) -> Result<Vec<String>, ArgumentError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut characters = input.chars().peekable();
    while let Some(character) = characters.next() {
        match quote {
            None => match character {
                whitespace if whitespace.is_whitespace() => {
                    if in_token {
                        tokens.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                }
                '"' | '\'' => {
                    quote = Some(character);
                    in_token = true;
                }
                '\\' => {
                    in_token = true;
                    match characters.peek().copied() {
                        Some(next) if next.is_whitespace() || matches!(next, '\\' | '"' | '\'') => {
                            characters.next();
                            current.push(next);
                        }
                        _ => current.push('\\'),
                    }
                }
                other => {
                    in_token = true;
                    current.push(other);
                }
            },
            Some('"') => match character {
                '"' => quote = None,
                '\\' => match characters.peek().copied() {
                    Some(next @ ('"' | '\\')) => {
                        characters.next();
                        current.push(next);
                    }
                    _ => current.push('\\'),
                },
                other => current.push(other),
            },
            Some(_) => {
                if character == '\'' {
                    quote = None;
                } else {
                    current.push(character);
                }
            }
        }
    }
    if let Some(open_quote) = quote {
        let kind = if open_quote == '"' {
            "double"
        } else {
            "single"
        };
        let context = if current.is_empty() {
            String::new()
        } else {
            format!(" in argument '{current}'")
        };
        return Err(ArgumentError {
            token: if current.is_empty() {
                None
            } else {
                Some(current)
            },
            message: format!("unterminated {kind} quote{context}"),
        });
    }
    if in_token {
        tokens.push(current);
    }
    Ok(tokens)
}

/// An argument-template or tokenization error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentError {
    /// Offending token when the error is tied to one argument.
    pub token: Option<String>,
    /// Human-readable description including the offending token.
    pub message: String,
}

impl fmt::Display for ArgumentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ArgumentError {}

/// Values substituted into external argument templates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceholderValues {
    /// Absolute path to the playable file (or extracted archive member).
    pub rom: PathBuf,
    /// Game title.
    pub title: String,
    /// Platform preset id.
    pub platform: String,
    /// Optional configured external core path.
    pub core: Option<PathBuf>,
    /// Effective save directory.
    pub save_dir: PathBuf,
    /// Directory containing the profile file.
    pub profile_dir: PathBuf,
    /// Original library file or archive path.
    pub game_path: PathBuf,
}

enum Segment<'a> {
    Literal(&'a str),
    Placeholder(&'a str),
}

fn parse_segments(token: &str) -> Result<Vec<Segment<'_>>, ArgumentError> {
    let mut segments = Vec::new();
    let mut rest = token;
    while let Some(open) = rest.find('{') {
        if open > 0 {
            segments.push(Segment::Literal(&rest[..open]));
        }
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            return Err(ArgumentError {
                token: Some(token.to_string()),
                message: format!("unterminated placeholder in argument '{token}'"),
            });
        };
        let name = &after_open[..close];
        if name.is_empty() {
            return Err(ArgumentError {
                token: Some(token.to_string()),
                message: format!("empty placeholder in argument '{token}'"),
            });
        }
        if !SUPPORTED_PLACEHOLDERS.contains(&name) {
            return Err(ArgumentError {
                token: Some(token.to_string()),
                message: format!("unknown placeholder {{{name}}} in argument '{token}'"),
            });
        }
        segments.push(Segment::Placeholder(name));
        rest = &after_open[close + 1..];
    }
    if !rest.is_empty() {
        segments.push(Segment::Literal(rest));
    }
    Ok(segments)
}

fn expand_token(token: &str, values: &PlaceholderValues) -> Result<String, ArgumentError> {
    let mut expanded = String::new();
    for segment in parse_segments(token)? {
        match segment {
            Segment::Literal(text) => expanded.push_str(text),
            Segment::Placeholder(name) => match name {
                "rom" => expanded.push_str(&values.rom.to_string_lossy()),
                "title" => expanded.push_str(&values.title),
                "platform" => expanded.push_str(&values.platform),
                "core" => match &values.core {
                    Some(core) => expanded.push_str(&core.to_string_lossy()),
                    None => {
                        return Err(ArgumentError {
                            token: Some(token.to_string()),
                            message: format!(
                                "placeholder {{core}} has no configured value in argument '{token}'"
                            ),
                        });
                    }
                },
                "save_dir" => expanded.push_str(&values.save_dir.to_string_lossy()),
                "profile_dir" => expanded.push_str(&values.profile_dir.to_string_lossy()),
                "game_path" => expanded.push_str(&values.game_path.to_string_lossy()),
                other => {
                    return Err(ArgumentError {
                        token: Some(token.to_string()),
                        message: format!("unknown placeholder {{{other}}} in argument '{token}'"),
                    });
                }
            },
        }
    }
    Ok(expanded)
}

/// Expands an argument template into literal argument strings.
///
/// Tokenization happens before expansion, so placeholder values with spaces or
/// quotes stay inside a single argument and are never re-parsed.
pub fn expand_arguments(
    template: &str,
    values: &PlaceholderValues,
) -> Result<Vec<String>, ArgumentError> {
    tokenize_arguments(template)?
        .into_iter()
        .map(|token| expand_token(&token, values))
        .collect()
}

/// A legacy `library_root=<system>|<path>` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyRoot {
    /// System identifier, normalized to lowercase.
    pub system: String,
    /// Folder path (resolved against the data root when built from pairs).
    pub path: PathBuf,
}

/// Pure snapshot of legacy `unko.conf` values used for profile migration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacyConfig {
    /// Legacy global `rom_dir`.
    pub rom_dir: Option<PathBuf>,
    /// Legacy `fds_bios`.
    pub fds_bios: Option<PathBuf>,
    /// Legacy `snes_ipl`.
    pub snes_ipl: Option<PathBuf>,
    /// Legacy `snes_cx4`.
    pub snes_cx4: Option<PathBuf>,
    /// Legacy `snes_dsp1`.
    pub snes_dsp1: Option<PathBuf>,
    /// Legacy `library_root` entries in file order.
    pub library_roots: Vec<LegacyRoot>,
    /// Legacy NES core-option values (only keys in [`NES_CORE_OPTION_KEYS`]).
    pub core_options: BTreeMap<String, String>,
}

impl LegacyConfig {
    /// Builds a snapshot from raw `unko.conf` key/value pairs.
    ///
    /// Relative paths resolve against `data_root`, matching `unko.conf`.
    #[must_use]
    pub fn from_pairs<I, K, V>(pairs: I, data_root: &Path) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        let mut config = Self::default();
        for (key, value) in pairs {
            let key = key.as_ref().trim();
            let value = value.as_ref().trim();
            match key {
                "rom_dir" => config.rom_dir = legacy_path(data_root, value),
                "fds_bios" => config.fds_bios = legacy_path(data_root, value),
                "snes_ipl" => config.snes_ipl = legacy_path(data_root, value),
                "snes_cx4" => config.snes_cx4 = legacy_path(data_root, value),
                "snes_dsp1" => config.snes_dsp1 = legacy_path(data_root, value),
                "library_root" => {
                    if let Some((system, path)) = value.split_once('|') {
                        let system = system.trim().to_ascii_lowercase();
                        if let Some(path) = legacy_path(data_root, path.trim()) {
                            config.library_roots.push(LegacyRoot { system, path });
                        }
                    }
                }
                other if NES_CORE_OPTION_KEYS.contains(&other) => {
                    config
                        .core_options
                        .insert(other.to_string(), value.to_string());
                }
                _ => {}
            }
        }
        config
    }
}

fn legacy_path(data_root: &Path, value: &str) -> Option<PathBuf> {
    if value.is_empty() {
        None
    } else {
        Some(paths::resolve_from(data_root, Path::new(value)))
    }
}

fn normalized_legacy_path(data_root: &Path, path: Option<&Path>) -> Option<PathBuf> {
    let path = path?;
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(paths::resolve_from(data_root, path))
    }
}

fn push_unique(paths_to_check: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths_to_check.contains(&path) {
        paths_to_check.push(path);
    }
}

/// Seeds a built-in profile for `preset_id` from legacy global values.
///
/// Used both by migration and when a platform is added later from a config
/// that still carries legacy values (for example `fds_bios` or SNES
/// firmware paths). Returns `None` for an unknown preset id.
#[must_use]
pub fn seed_profile(
    preset_id: &str,
    legacy: &LegacyConfig,
    data_root: &Path,
) -> Option<PlatformProfile> {
    let definition = preset(preset_id)?;
    let mut rom_roots = Vec::new();
    if preset_id == "nes" {
        if let Some(root) = normalized_legacy_path(data_root, legacy.rom_dir.as_deref()) {
            push_unique(&mut rom_roots, root);
        }
    }
    for root in &legacy.library_roots {
        if root.system.eq_ignore_ascii_case(preset_id) {
            if let Some(path) = normalized_legacy_path(data_root, Some(&root.path)) {
                push_unique(&mut rom_roots, path);
            }
        }
    }
    let mut bios = BTreeMap::new();
    match preset_id {
        "nes" => {
            if let Some(path) = normalized_legacy_path(data_root, legacy.fds_bios.as_deref()) {
                bios.insert("fds".to_string(), path);
            }
        }
        "snes" => {
            for (key, value) in [
                ("ipl", &legacy.snes_ipl),
                ("cx4", &legacy.snes_cx4),
                ("dsp1", &legacy.snes_dsp1),
            ] {
                if let Some(path) = normalized_legacy_path(data_root, value.as_deref()) {
                    bios.insert(key.to_string(), path);
                }
            }
        }
        _ => {}
    }
    let mut options = BTreeMap::new();
    for (key, value) in &legacy.core_options {
        if definition.core_option_keys.contains(&key.as_str()) {
            options.insert(key.clone(), value.clone());
        }
    }
    Some(PlatformProfile {
        id: definition.id.to_string(),
        name: definition.name.to_string(),
        backend: ProfileBackend::BuiltIn(BuiltInBackend {
            core: definition.default_core.to_string(),
            bios,
            options,
        }),
        rom_roots,
        extensions: None,
        save_dir: None,
    })
}

/// A deterministic profile file to write during migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileFile {
    /// Preset identifier.
    pub preset_id: String,
    /// Destination path `<data_root>/profiles/<preset-id>.conf`.
    pub path: PathBuf,
    /// Profile contents.
    pub profile: PlatformProfile,
}

impl ProfileFile {
    /// Serializes the profile using `data_root`.
    #[must_use]
    pub fn render(&self, data_root: &Path) -> String {
        self.profile.to_text(data_root)
    }
}

/// Seeds a profile file handle for a platform created later.
#[must_use]
pub fn seed_profile_file(
    preset_id: &str,
    legacy: &LegacyConfig,
    data_root: &Path,
) -> Option<ProfileFile> {
    let profile = seed_profile(preset_id, legacy, data_root)?;
    Some(ProfileFile {
        preset_id: preset_id.to_string(),
        path: profile_path(data_root, preset_id),
        profile,
    })
}

/// Plans migration from legacy `unko.conf` settings.
///
/// `None` represents a fresh install and returns no profiles. An existing
/// config always creates the NES profile; SNES and N64 profiles are created
/// only when legacy `library_root` entries reference those systems. Matching
/// roots and legacy firmware/core-option values are folded into the profiles.
#[must_use]
pub fn migrate_legacy_profiles(
    legacy: Option<&LegacyConfig>,
    data_root: &Path,
) -> Vec<ProfileFile> {
    let Some(legacy) = legacy else {
        return Vec::new();
    };
    let referenced = |id: &str| {
        legacy
            .library_roots
            .iter()
            .any(|root| root.system.eq_ignore_ascii_case(id))
    };
    let mut files = Vec::new();
    for definition in PRESETS {
        if definition.id != "nes" && !referenced(definition.id) {
            continue;
        }
        if let Some(profile) = seed_profile(definition.id, legacy, data_root) {
            files.push(ProfileFile {
                preset_id: definition.id.to_string(),
                path: profile_path(data_root, definition.id),
                profile,
            });
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unko-profiles-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn valid_external() -> PlatformProfile {
        PlatformProfile {
            id: "n64".to_string(),
            name: "Nintendo 64".to_string(),
            backend: ProfileBackend::External(ExternalBackend {
                executable: PathBuf::from("/opt/emulators/n64"),
                working_dir: Some(PathBuf::from("/opt/emulators")),
                core: Some(PathBuf::from("/opt/emulators/n64-core.so")),
                arguments: "-L {core} --fullscreen {rom}".to_string(),
                wait: false,
                extract_archives: ArchivePolicy::Reject,
                env: BTreeMap::from([("ALPHA".to_string(), "1".to_string())]),
            }),
            rom_roots: vec![PathBuf::from("/games/n64")],
            extensions: Some(vec!["z64".to_string(), "n64".to_string()]),
            save_dir: Some(PathBuf::from("/saves/n64")),
        }
    }

    #[test]
    fn presets_match_the_plan_table() {
        assert_eq!(PRESETS.len(), 3);
        assert_eq!(
            PRESETS.iter().map(|preset| preset.id).collect::<Vec<_>>(),
            vec!["nes", "snes", "n64"]
        );

        let nes = preset("nes").expect("nes preset");
        assert_eq!(nes.name, "NES / Famicom");
        assert_eq!(nes.default_core, "nes_accuracy_core");
        assert_eq!(nes.default_core, unko_nes_host::CORE_ID);
        assert_eq!(nes.extensions, ["nes", "fds", "unf"]);
        assert_eq!(nes.probe, PROBE_NES);
        assert_eq!(nes.bios_keys, ["fds"]);

        let snes = preset("snes").expect("snes preset");
        assert_eq!(snes.name, "Super Nintendo");
        assert_eq!(snes.default_core, "snes_accuracy_core");
        assert_eq!(snes.default_core, unko_snes_host::CORE_ID);
        assert_eq!(snes.extensions, ["sfc", "smc", "fig", "swc"]);
        assert_eq!(snes.probe, PROBE_SNES);
        assert_eq!(snes.bios_keys, ["ipl", "cx4", "dsp1"]);

        let n64 = preset("n64").expect("n64 preset");
        assert_eq!(n64.name, "Nintendo 64");
        assert_eq!(n64.default_core, "n64_accuracy_core");
        assert_eq!(n64.default_core, unko_n64_host::CORE_ID);
        assert_eq!(n64.extensions, ["z64", "n64", "v64"]);
        assert_eq!(n64.probe, PROBE_N64);
        assert!(n64.bios_keys.is_empty());

        assert!(preset("NES").is_none());
        assert!(preset("unknown").is_none());
    }

    #[test]
    fn built_in_profile_round_trips_with_comments_and_unknown_keys() {
        let root = Path::new("/portable/unko");
        let text = "\
# profile comment
id=nes
name=NES / Famicom
backend=built-in
rom_root=roms/nes
rom_root=/external/library
extensions=nes,fds
save_dir=saves/nes
core=nes_accuracy_core
bios_fds=disksys.rom
fds_speed=2
fds_auto_side=true
future_setting=ignored
";
        let profile = parse_profile(text, "profiles/nes.conf", root).expect("profile parses");
        assert_eq!(profile.id, "nes");
        assert_eq!(profile.name, "NES / Famicom");
        assert_eq!(profile.backend_kind(), BackendKind::BuiltIn);
        assert_eq!(
            profile.rom_roots,
            vec![root.join("roms/nes"), PathBuf::from("/external/library")]
        );
        assert_eq!(
            profile.extensions,
            Some(vec!["nes".to_string(), "fds".to_string()])
        );
        assert_eq!(profile.save_dir, Some(root.join("saves/nes")));
        let ProfileBackend::BuiltIn(backend) = &profile.backend else {
            panic!("expected built-in backend");
        };
        assert_eq!(backend.core, "nes_accuracy_core");
        assert_eq!(backend.bios.get("fds"), Some(&root.join("disksys.rom")));
        assert_eq!(
            backend.options.get("fds_speed").map(String::as_str),
            Some("2")
        );
        assert_eq!(
            backend.options.get("fds_auto_side").map(String::as_str),
            Some("true")
        );
        assert!(!backend.options.contains_key("future_setting"));
        assert!(profile.validate(None).is_empty());

        let rendered = profile.to_text(root);
        assert!(rendered.contains("rom_root=roms/nes\n"));
        assert!(rendered.contains("save_dir=saves/nes\n"));
        assert!(rendered.contains("bios_fds=disksys.rom\n"));
        assert!(!rendered.contains("future_setting"));
        let reparsed = parse_profile(&rendered, "profiles/nes.conf", root).expect("reparse");
        assert_eq!(reparsed, profile);
    }

    #[test]
    fn defaults_apply_when_optional_fields_are_omitted() {
        let root = Path::new("/portable/unko");
        let profile =
            parse_profile("id=nes\ncore=nes_accuracy_core\n", "nes.conf", root).expect("profile");
        assert_eq!(profile.name, "NES / Famicom");
        assert_eq!(profile.backend_kind(), BackendKind::BuiltIn);
        assert!(profile.rom_roots.is_empty());
        assert_eq!(profile.extensions, None);
        assert_eq!(profile.effective_extensions(), ["nes", "fds", "unf"]);
        assert_eq!(profile.save_dir, None);

        let external = parse_profile(
            "id=n64\nbackend=external\nexecutable=emu\n",
            "n64.conf",
            root,
        )
        .expect("external profile");
        let ProfileBackend::External(backend) = &external.backend else {
            panic!("expected external backend");
        };
        assert_eq!(backend.executable, root.join("emu"));
        assert!(backend.working_dir.is_none());
        assert!(backend.core.is_none());
        assert!(backend.arguments.is_empty());
        assert_eq!(backend.wait, DEFAULT_WAIT);
        assert_eq!(backend.extract_archives, ArchivePolicy::Temp);
        assert!(backend.env.is_empty());
        assert_eq!(external.effective_extensions(), ["z64", "n64", "v64"]);
    }

    #[test]
    fn external_profile_round_trips_deterministically() {
        let root = Path::new("/portable/unko");
        let text = "\
id=n64
name=Nintendo 64
backend=external
rom_root=roms/n64
extensions=z64,n64
save_dir=saves/n64
executable=tools/emulator
working_dir=tools
core=cores/n64-core.so
arguments=-L {core} --fullscreen \"{rom}\" --title \"{title}\"
wait=false
extract_archives=reject
env.BETA=two
env.ALPHA=one
unknown_key=ignored
";
        let profile = parse_profile(text, "profiles/n64.conf", root).expect("profile parses");
        let ProfileBackend::External(backend) = &profile.backend else {
            panic!("expected external backend");
        };
        assert_eq!(backend.executable, root.join("tools/emulator"));
        assert_eq!(backend.working_dir, Some(root.join("tools")));
        assert_eq!(backend.core, Some(root.join("cores/n64-core.so")));
        assert_eq!(
            backend.arguments,
            "-L {core} --fullscreen \"{rom}\" --title \"{title}\""
        );
        assert!(!backend.wait);
        assert_eq!(backend.extract_archives, ArchivePolicy::Reject);
        assert_eq!(
            backend.env,
            BTreeMap::from([
                ("ALPHA".to_string(), "one".to_string()),
                ("BETA".to_string(), "two".to_string()),
            ])
        );
        assert!(profile.validate(None).is_empty());

        let rendered = profile.to_text(root);
        assert!(rendered.contains("executable=tools/emulator\n"));
        assert!(rendered.contains("working_dir=tools\n"));
        assert!(rendered.contains("core=cores/n64-core.so\n"));
        assert!(rendered.contains("wait=false\n"));
        assert!(rendered.contains("extract_archives=reject\n"));
        let alpha = rendered.find("env.ALPHA=one").expect("alpha");
        let beta = rendered.find("env.BETA=two").expect("beta");
        assert!(alpha < beta);
        assert!(!rendered.contains("unknown_key"));
        let reparsed = parse_profile(&rendered, "profiles/n64.conf", root).expect("reparse");
        assert_eq!(reparsed, profile);
    }

    #[test]
    fn malformed_profiles_report_scoped_errors() {
        let root = Path::new("/portable/unko");
        let error = parse_profile("id=nes\nthis is not key value\n", "profiles/nes.conf", root)
            .expect_err("missing equals");
        assert_eq!(error.profile, "profiles/nes.conf");
        assert_eq!(error.line, Some(2));
        assert!(error.message.contains("key=value"));
        assert_eq!(error.to_string(), "profiles/nes.conf:2: expected key=value");

        let error = parse_profile("id=nes\nbackend=shell\n", "profiles/nes.conf", root)
            .expect_err("bad backend");
        assert_eq!(error.line, Some(2));
        assert!(error.message.contains("unknown backend 'shell'"));

        let error = parse_profile(
            "id=n64\nbackend=external\nexecutable=emu\nwait=maybe\n",
            "profiles/n64.conf",
            root,
        )
        .expect_err("bad bool");
        assert_eq!(error.line, Some(4));
        assert!(error.message.contains("invalid boolean 'maybe'"));

        let error = parse_profile(
            "id=n64\nbackend=external\nexecutable=emu\nextract_archives=zip\n",
            "profiles/n64.conf",
            root,
        )
        .expect_err("bad archive policy");
        assert_eq!(error.line, Some(4));
        assert!(error.message.contains("unknown archive policy 'zip'"));

        let error =
            parse_profile("id=nes\n=value\n", "profiles/nes.conf", root).expect_err("empty key");
        assert_eq!(error.line, Some(2));
        assert!(error.message.contains("empty key"));
    }

    #[test]
    fn validation_reports_scoped_errors_for_all_required_cases() {
        let root = Path::new("/portable/unko");

        let unknown = PlatformProfile::new(preset("nes").expect("nes"));
        let mut unknown = unknown;
        unknown.id = "genesis".to_string();
        let issues = unknown.validate(None);
        assert!(issues
            .iter()
            .any(|issue| issue.field == "id" && issue.message.contains("genesis")));

        let mut missing_core = PlatformProfile::new(preset("nes").expect("nes"));
        if let ProfileBackend::BuiltIn(backend) = &mut missing_core.backend {
            backend.core.clear();
        }
        let issues = missing_core.validate(None);
        assert!(issues
            .iter()
            .any(|issue| issue.field == "core" && issue.is_error()));

        let mut available = PlatformProfile::new(preset("nes").expect("nes"));
        if let ProfileBackend::BuiltIn(backend) = &mut available.backend {
            backend.core = "nes_fast_core".to_string();
        }
        let issues = available.validate(Some(&["nes_accuracy_core"]));
        assert!(issues
            .iter()
            .any(|issue| issue.field == "core" && issue.message.contains("nes_fast_core")));
        assert!(available
            .validate(Some(&["nes_accuracy_core", "nes_fast_core"]))
            .is_empty());
        assert!(available.validate(None).is_empty());

        let mut bad_bios = PlatformProfile::new(preset("nes").expect("nes"));
        if let ProfileBackend::BuiltIn(backend) = &mut bad_bios.backend {
            backend.bios.insert("ipl".to_string(), root.join("ipl.rom"));
        }
        let issues = bad_bios.validate(None);
        assert!(issues
            .iter()
            .any(|issue| issue.field == "bios_ipl" && issue.message.contains("not valid")));

        let mut bad_extensions = PlatformProfile::new(preset("nes").expect("nes"));
        bad_extensions.extensions = Some(vec!["nes".to_string(), "bad ext".to_string()]);
        assert!(bad_extensions
            .validate(None)
            .iter()
            .any(|issue| issue.field == "extensions"));
        bad_extensions.extensions = Some(vec![String::new()]);
        assert!(bad_extensions
            .validate(None)
            .iter()
            .any(|issue| issue.field == "extensions"));
        bad_extensions.extensions = Some(Vec::new());
        assert!(bad_extensions
            .validate(None)
            .iter()
            .any(|issue| issue.field == "extensions"));

        let mut external = valid_external();
        if let ProfileBackend::External(backend) = &mut external.backend {
            backend.executable = PathBuf::new();
        }
        assert!(external
            .validate(None)
            .iter()
            .any(|issue| issue.field == "executable"));

        let mut external = valid_external();
        if let ProfileBackend::External(backend) = &mut external.backend {
            backend.env.insert("1BAD".to_string(), "x".to_string());
            backend.env.insert("A-B".to_string(), "x".to_string());
        }
        let issues = external.validate(None);
        assert!(issues.iter().any(|issue| issue.field == "env.1BAD"));
        assert!(issues.iter().any(|issue| issue.field == "env.A-B"));

        let mut external = valid_external();
        if let ProfileBackend::External(backend) = &mut external.backend {
            backend.arguments = "--rom={rom} --bad={bogus}".to_string();
        }
        let issues = external.validate(None);
        assert!(issues.iter().any(|issue| {
            issue.field == "arguments"
                && issue.message.contains("unknown placeholder {bogus}")
                && issue.message.contains("--bad={bogus}")
        }));
        // The offending token is named in the error message.
        assert!(issues.iter().any(|issue| issue.message.contains("{bogus}")));

        let mut external = valid_external();
        if let ProfileBackend::External(backend) = &mut external.backend {
            backend.core = None;
            backend.arguments = "-L {core} {rom}".to_string();
        }
        let issues = external.validate(None);
        assert!(issues
            .iter()
            .any(|issue| { issue.field == "arguments" && issue.message.contains("{core}") }));

        let mut external = valid_external();
        if let ProfileBackend::External(backend) = &mut external.backend {
            backend.arguments = "--title \"unterminated".to_string();
        }
        let issues = external.validate(None);
        assert!(issues.iter().any(|issue| {
            issue.field == "arguments" && issue.message.contains("unterminated double quote")
        }));

        let valid = valid_external();
        assert!(valid.validate(None).is_empty());
    }

    #[test]
    fn executable_check_handles_missing_file_and_directory() {
        let dir = temp_dir("exe");
        let file = dir.join("emu");
        fs::write(&file, b"#!/bin/sh\n").expect("write executable");
        assert!(check_executable(&file).is_ok());
        assert!(check_executable(&dir).is_err());
        let missing = check_executable(&dir.join("missing")).expect_err("missing");
        assert_eq!(missing.field, "executable");
        assert!(missing.message.contains("does not exist"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tokenizer_handles_quotes_spaces_and_escapes() {
        let tokens =
            tokenize_arguments("-L \"{core}\" --fullscreen {rom} --title 'My Game' a\\ b unquoted")
                .expect("tokenize");
        assert_eq!(
            tokens,
            vec![
                "-L",
                "{core}",
                "--fullscreen",
                "{rom}",
                "--title",
                "My Game",
                "a b",
                "unquoted"
            ]
        );

        // Backslashes before ordinary characters are literal (Windows paths).
        let tokens = tokenize_arguments("--path C:\\Emulators\\emu.exe").expect("tokenize");
        assert_eq!(tokens, vec!["--path", "C:\\Emulators\\emu.exe"]);

        let tokens = tokenize_arguments(r#"--say \"hi\" --quote 'C:\emu\file'"#).expect("tokenize");
        assert_eq!(tokens, vec!["--say", "\"hi\"", "--quote", "C:\\emu\\file"]);

        let tokens = tokenize_arguments("--msg \"a \\\"b\\\" c\"").expect("tokenize");
        assert_eq!(tokens, vec!["--msg", "a \"b\" c"]);

        let tokens = tokenize_arguments("--flag \"\"").expect("tokenize");
        assert_eq!(tokens, vec!["--flag", ""]);

        let error = tokenize_arguments("--title \"unterminated").expect_err("quote error");
        assert!(error.message.contains("unterminated double quote"));
        assert!(error.token.is_some());
    }

    #[test]
    fn placeholders_expand_all_values_with_spaces_and_quotes_safely() {
        let values = PlaceholderValues {
            rom: PathBuf::from("/games/My \"Game\" (USA).nes"),
            title: "My \"Game\"".to_string(),
            platform: "nes".to_string(),
            core: Some(PathBuf::from("/opt/My Core/core.so")),
            save_dir: PathBuf::from("/data/My Saves"),
            profile_dir: PathBuf::from("/data/profiles"),
            game_path: PathBuf::from("/games/My Game.zip"),
        };
        let template = r#"--rom "{rom}" --title='{title}' --platform {platform} --core "{core}" --save {save_dir} --profile '{profile_dir}' --game {game_path} -rom={rom}"#;
        let arguments = expand_arguments(template, &values).expect("expand");
        assert_eq!(
            arguments,
            vec![
                "--rom",
                "/games/My \"Game\" (USA).nes",
                "--title=My \"Game\"",
                "--platform",
                "nes",
                "--core",
                "/opt/My Core/core.so",
                "--save",
                "/data/My Saves",
                "--profile",
                "/data/profiles",
                "--game",
                "/games/My Game.zip",
                "-rom=/games/My \"Game\" (USA).nes",
            ]
        );

        let unknown = expand_arguments("--x {bogus}", &values).expect_err("unknown");
        assert_eq!(unknown.token.as_deref(), Some("{bogus}"));
        assert!(unknown.message.contains("unknown placeholder {bogus}"));
        assert!(unknown.message.contains("{bogus}"));

        let unknown_in_token = expand_arguments("--x={bogus}", &values).expect_err("unknown");
        assert_eq!(unknown_in_token.token.as_deref(), Some("--x={bogus}"));
        assert!(unknown_in_token.message.contains("--x={bogus}"));

        let mut no_core = values.clone();
        no_core.core = None;
        let missing = expand_arguments("-L {core}", &no_core).expect_err("core missing");
        assert_eq!(missing.token.as_deref(), Some("{core}"));
        assert!(missing.message.contains("{core}"));

        assert!(expand_arguments("--x {rom", &values).is_err());
        assert!(expand_arguments("--x {}", &values).is_err());
    }

    #[test]
    fn relative_paths_round_trip_and_survive_moving_the_data_root() {
        let first = temp_dir("move-first");
        let second = temp_dir("move-second");
        let outside = temp_dir("move-outside");

        let mut nes = PlatformProfile::new(preset("nes").expect("nes"));
        nes.rom_roots = vec![first.join("roms/nes"), outside.join("external-roms")];
        nes.save_dir = Some(first.join("saves/nes"));
        if let ProfileBackend::BuiltIn(backend) = &mut nes.backend {
            backend
                .bios
                .insert("fds".to_string(), first.join("disksys.rom"));
        }

        let mut external = valid_external();
        external.rom_roots = vec![first.join("roms/n64")];
        external.save_dir = Some(first.join("saves/n64"));
        if let ProfileBackend::External(backend) = &mut external.backend {
            backend.executable = first.join("tools/emu");
            backend.working_dir = Some(first.join("work"));
            backend.core = Some(first.join("cores/n64-core.so"));
        }

        let nes_path = profile_path(&first, "nes");
        let n64_path = profile_path(&first, "n64");
        assert_eq!(nes_path, first.join("profiles/nes.conf"));
        assert_eq!(n64_path, first.join("profiles/n64.conf"));
        nes.save(&nes_path, &first).expect("save nes");
        external.save(&n64_path, &first).expect("save n64");

        let nes_text = fs::read_to_string(&nes_path).expect("read nes");
        for expected in [
            "rom_root=roms/nes\n",
            "save_dir=saves/nes\n",
            "bios_fds=disksys.rom\n",
        ] {
            assert!(
                nes_text.contains(expected),
                "missing {expected:?} in {nes_text}"
            );
        }
        let n64_text = fs::read_to_string(&n64_path).expect("read n64");
        for expected in [
            "rom_root=roms/n64\n",
            "save_dir=saves/n64\n",
            "executable=tools/emu\n",
            "working_dir=work\n",
            "core=cores/n64-core.so\n",
        ] {
            assert!(
                n64_text.contains(expected),
                "missing {expected:?} in {n64_text}"
            );
        }

        assert_eq!(
            PlatformProfile::load(&nes_path, &first).expect("load nes"),
            nes
        );
        assert_eq!(
            PlatformProfile::load(&n64_path, &first).expect("load n64"),
            external
        );

        // Copy the portable folder's profile files to a new data root.
        fs::create_dir_all(profiles_dir(&second)).expect("profiles dir");
        fs::copy(&nes_path, profile_path(&second, "nes")).expect("copy nes");
        fs::copy(&n64_path, profile_path(&second, "n64")).expect("copy n64");

        let moved_nes =
            PlatformProfile::load(&profile_path(&second, "nes"), &second).expect("load moved nes");
        assert_eq!(
            moved_nes.rom_roots,
            vec![second.join("roms/nes"), outside.join("external-roms")]
        );
        assert_eq!(moved_nes.save_dir, Some(second.join("saves/nes")));
        if let ProfileBackend::BuiltIn(backend) = &moved_nes.backend {
            assert_eq!(backend.bios.get("fds"), Some(&second.join("disksys.rom")));
        }
        let moved_n64 =
            PlatformProfile::load(&profile_path(&second, "n64"), &second).expect("load moved n64");
        assert_eq!(moved_n64.rom_roots, vec![second.join("roms/n64")]);
        assert_eq!(moved_n64.save_dir, Some(second.join("saves/n64")));
        if let ProfileBackend::External(backend) = &moved_n64.backend {
            assert_eq!(backend.executable, second.join("tools/emu"));
            assert_eq!(backend.working_dir, Some(second.join("work")));
            assert_eq!(backend.core, Some(second.join("cores/n64-core.so")));
        }

        let _ = fs::remove_dir_all(&first);
        let _ = fs::remove_dir_all(&second);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn directory_load_isolates_malformed_profiles() {
        let root = temp_dir("dirload");
        let dir = profiles_dir(&root);
        fs::create_dir_all(&dir).expect("profiles dir");
        fs::write(
            dir.join("nes.conf"),
            "id=nes\ncore=nes_accuracy_core\nrom_root=roms/nes\n",
        )
        .expect("write nes");
        fs::write(dir.join("n64.conf"), "id=n64\nthis line is malformed\n").expect("write n64");
        fs::write(dir.join("notes.txt"), "ignored").expect("write notes");
        fs::create_dir(dir.join("folder.conf")).expect("fake conf dir");

        let loads = load_profiles_dir(&root).expect("load dir");
        assert_eq!(loads.len(), 2);
        // Sorted by path: n64.conf sorts before nes.conf.
        assert_eq!(loads[0].profile_id, "n64");
        let error = loads[0].result.as_ref().expect_err("n64 malformed");
        assert_eq!(error.profile, dir.join("n64.conf").display().to_string());
        assert_eq!(error.line, Some(2));
        assert!(error.message.contains("key=value"));

        assert_eq!(loads[1].profile_id, "nes");
        assert_eq!(loads[1].path, dir.join("nes.conf"));
        let nes = loads[1].result.as_ref().expect("nes loads");
        assert_eq!(nes.id, "nes");
        assert_eq!(nes.rom_roots, vec![root.join("roms/nes")]);

        let missing = temp_dir("dir-missing");
        let loads = load_profiles_dir(&missing).expect("missing dir");
        assert!(loads.is_empty());

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&missing);
    }

    #[test]
    fn fresh_install_creates_no_profiles() {
        let root = Path::new("/portable/unko");
        assert!(migrate_legacy_profiles(None, root).is_empty());
    }

    #[test]
    fn migration_creates_nes_only_from_legacy_globals() {
        let root = Path::new("/portable/unko");
        let legacy = LegacyConfig {
            rom_dir: Some(root.join("roms/nes")),
            fds_bios: Some(root.join("disksys.rom")),
            library_roots: vec![LegacyRoot {
                system: "nes".to_string(),
                path: root.join("library/nes"),
            }],
            core_options: BTreeMap::from([
                ("fds_speed".to_string(), "2".to_string()),
                ("fds_auto_side".to_string(), "true".to_string()),
                ("ignored_option".to_string(), "x".to_string()),
            ]),
            ..LegacyConfig::default()
        };
        let files = migrate_legacy_profiles(Some(&legacy), root);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.preset_id, "nes");
        assert_eq!(file.path, root.join("profiles/nes.conf"));
        assert_eq!(file.profile.backend_kind(), BackendKind::BuiltIn);
        assert_eq!(
            file.profile.rom_roots,
            vec![root.join("roms/nes"), root.join("library/nes")]
        );
        let ProfileBackend::BuiltIn(backend) = &file.profile.backend else {
            panic!("expected built-in");
        };
        assert_eq!(backend.core, "nes_accuracy_core");
        assert_eq!(backend.bios.get("fds"), Some(&root.join("disksys.rom")));
        assert_eq!(
            backend.options.get("fds_speed").map(String::as_str),
            Some("2")
        );
        assert_eq!(
            backend.options.get("fds_auto_side").map(String::as_str),
            Some("true")
        );
        assert!(!backend.options.contains_key("ignored_option"));
        assert!(file.profile.validate(None).is_empty());

        let rendered = file.render(root);
        assert!(rendered.contains("backend=built-in\n"));
        assert!(rendered.contains("core=nes_accuracy_core\n"));
        assert!(rendered.contains("rom_root=roms/nes\n"));
        assert!(rendered.contains("rom_root=library/nes\n"));
        assert!(rendered.contains("bios_fds=disksys.rom\n"));
        assert!(rendered.contains("fds_speed=2\n"));
        assert_eq!(
            parse_profile(&rendered, "nes.conf", root).expect("reparse"),
            file.profile
        );
    }

    #[test]
    fn migration_creates_n64_only_when_referenced() {
        let root = Path::new("/portable/unko");
        let legacy = LegacyConfig {
            rom_dir: Some(root.join("roms/nes")),
            fds_bios: Some(root.join("disksys.rom")),
            library_roots: vec![LegacyRoot {
                system: "n64".to_string(),
                path: root.join("roms/n64"),
            }],
            ..LegacyConfig::default()
        };
        let files = migrate_legacy_profiles(Some(&legacy), root);
        assert_eq!(
            files
                .iter()
                .map(|file| file.preset_id.as_str())
                .collect::<Vec<_>>(),
            vec!["nes", "n64"]
        );
        let n64 = &files[1];
        assert_eq!(n64.path, root.join("profiles/n64.conf"));
        assert_eq!(n64.profile.id, "n64");
        assert_eq!(n64.profile.rom_roots, vec![root.join("roms/n64")]);
        let ProfileBackend::BuiltIn(backend) = &n64.profile.backend else {
            panic!("expected built-in");
        };
        assert_eq!(backend.core, "n64_accuracy_core");
        assert!(backend.bios.is_empty());
        assert!(n64.profile.validate(None).is_empty());
        assert!(files.iter().all(|file| file.preset_id != "snes"));
    }

    #[test]
    fn migration_creates_snes_for_snes_reference_and_folds_firmware() {
        let root = Path::new("/portable/unko");
        let legacy = LegacyConfig {
            rom_dir: Some(root.join("roms/nes")),
            fds_bios: Some(root.join("disksys.rom")),
            snes_ipl: Some(root.join("ipl.rom")),
            snes_cx4: Some(root.join("cx4.rom")),
            snes_dsp1: Some(root.join("dsp1.rom")),
            library_roots: vec![LegacyRoot {
                system: "snes".to_string(),
                path: root.join("library/snes"),
            }],
            ..LegacyConfig::default()
        };
        let files = migrate_legacy_profiles(Some(&legacy), root);
        assert_eq!(
            files
                .iter()
                .map(|file| file.preset_id.as_str())
                .collect::<Vec<_>>(),
            vec!["nes", "snes"]
        );
        let snes = &files[1];
        assert_eq!(snes.path, root.join("profiles/snes.conf"));
        assert_eq!(snes.profile.rom_roots, vec![root.join("library/snes")]);
        let ProfileBackend::BuiltIn(backend) = &snes.profile.backend else {
            panic!("expected built-in");
        };
        assert_eq!(backend.core, "snes_accuracy_core");
        assert_eq!(backend.bios.get("ipl"), Some(&root.join("ipl.rom")));
        assert_eq!(backend.bios.get("cx4"), Some(&root.join("cx4.rom")));
        assert_eq!(backend.bios.get("dsp1"), Some(&root.join("dsp1.rom")));
        let rendered = snes.render(root);
        assert!(rendered.contains("bios_ipl=ipl.rom\n"));
        assert!(rendered.contains("bios_cx4=cx4.rom\n"));
        assert!(rendered.contains("bios_dsp1=dsp1.rom\n"));
        assert!(snes.profile.validate(None).is_empty());
        assert!(files.iter().all(|file| file.preset_id != "n64"));
    }

    #[test]
    fn seeding_a_platform_later_uses_remaining_legacy_values() {
        let root = Path::new("/portable/unko");
        let legacy = LegacyConfig {
            rom_dir: Some(root.join("roms/nes")),
            fds_bios: Some(root.join("disksys.rom")),
            snes_ipl: Some(root.join("ipl.rom")),
            snes_cx4: Some(root.join("cx4.rom")),
            library_roots: vec![
                LegacyRoot {
                    system: "snes".to_string(),
                    path: root.join("roms/snes"),
                },
                LegacyRoot {
                    system: "n64".to_string(),
                    path: root.join("roms/n64"),
                },
            ],
            core_options: BTreeMap::from([("fds_speed".to_string(), "4".to_string())]),
            ..LegacyConfig::default()
        };

        let nes = seed_profile("nes", &legacy, root).expect("seed nes");
        let ProfileBackend::BuiltIn(backend) = &nes.backend else {
            panic!("built-in");
        };
        assert_eq!(backend.bios.get("fds"), Some(&root.join("disksys.rom")));
        assert_eq!(
            backend.options.get("fds_speed").map(String::as_str),
            Some("4")
        );
        assert_eq!(nes.rom_roots, vec![root.join("roms/nes")]);

        let snes = seed_profile_file("snes", &legacy, root).expect("seed snes");
        assert_eq!(snes.path, root.join("profiles/snes.conf"));
        let ProfileBackend::BuiltIn(backend) = &snes.profile.backend else {
            panic!("built-in");
        };
        assert_eq!(backend.bios.get("ipl"), Some(&root.join("ipl.rom")));
        assert_eq!(backend.bios.get("cx4"), Some(&root.join("cx4.rom")));
        assert!(!backend.bios.contains_key("dsp1"));
        assert_eq!(snes.profile.rom_roots, vec![root.join("roms/snes")]);

        let n64 = seed_profile("n64", &legacy, root).expect("seed n64");
        assert_eq!(n64.rom_roots, vec![root.join("roms/n64")]);
        assert!(seed_profile("unknown", &legacy, root).is_none());
    }

    #[test]
    fn legacy_pairs_parse_into_the_migration_snapshot() {
        let root = Path::new("/portable/unko");
        let legacy = LegacyConfig::from_pairs(
            [
                ("rom_dir", "roms/nes"),
                ("fds_bios", "disksys.rom"),
                ("fds_speed", "2"),
                ("region", "pal"),
                ("snes_ipl", "ipl.rom"),
                ("library_root", "snes|library/snes"),
                ("library_root", "nes|library/nes"),
                ("unknown", "ignored"),
            ],
            root,
        );
        assert_eq!(legacy.rom_dir, Some(root.join("roms/nes")));
        assert_eq!(legacy.fds_bios, Some(root.join("disksys.rom")));
        assert_eq!(legacy.snes_ipl, Some(root.join("ipl.rom")));
        assert_eq!(
            legacy.library_roots,
            vec![
                LegacyRoot {
                    system: "snes".to_string(),
                    path: root.join("library/snes"),
                },
                LegacyRoot {
                    system: "nes".to_string(),
                    path: root.join("library/nes"),
                },
            ]
        );
        assert_eq!(
            legacy.core_options,
            BTreeMap::from([
                ("fds_speed".to_string(), "2".to_string()),
                ("region".to_string(), "pal".to_string()),
            ])
        );

        let files = migrate_legacy_profiles(Some(&legacy), root);
        assert_eq!(
            files
                .iter()
                .map(|file| file.preset_id.as_str())
                .collect::<Vec<_>>(),
            vec!["nes", "snes"]
        );
        assert_eq!(
            files[0].profile.rom_roots,
            vec![root.join("roms/nes"), root.join("library/nes")]
        );
        let ProfileBackend::BuiltIn(snes) = &files[1].profile.backend else {
            panic!("built-in");
        };
        assert_eq!(snes.bios.get("ipl"), Some(&root.join("ipl.rom")));
        assert_eq!(
            files[0].render(root),
            files[0].profile.to_text(root),
            "rendering is deterministic"
        );
    }
}
