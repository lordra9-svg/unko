# Per-platform emulator profiles plan

Dated 2026-12-17.

This plan adds optional, independent per-platform emulator profiles to the
Unko frontend (`unko-app`). A user who owns NES and N64 games should be able
to configure only NES and N64, keep their settings separate, and have every
unconfigured platform absent from the app rather than appearing as an empty or
disabled entry.

The profile layer sits in the frontend. It does not change the standalone
`unko-nes`, `unko-snes` or `unko-n64` core contracts, and it does not replace
the built-in cores by default.

## Decisions confirmed by the owner (2026-12-17)

| Topic | Decision |
| --- | --- |
| Backend choice | Every enabled platform selects either its **built-in Unko core** or a **user-configured external emulator**. |
| Platform definitions | Platforms are added/removed from known **presets** (initially NES, SNES, N64; future presets are added to the same table). |
| Settings separation | Per-platform settings cover the **emulator backend and platform paths** (executable/core, arguments, working directory, environment, ROM roots, save/BIOS paths, extension mappings). Global video, audio, input and hotkeys remain shared. |
| External launch depth | **Launch + optional wait/track**: executable, working directory, environment, argument template with placeholders, and a wait-for-exit mode that reports status/errors. No controller/window automation yet. |
| Unconfigured platforms | **Hidden completely**: only enabled/configured platforms appear in Settings, Library filters and ROM Manager; nothing is scanned or validated for them. |

## Current state

- `Settings` is one flat key/value `unko.conf` (`crates/unko-app/src/settings.rs`).
  It already has a `library_roots` list of `system|path` entries, but no
  per-platform profile file or backend selection.
- `unko-app` links the three built-in host adapters and uses
  `unko_core::Registry`/`Player::start_with` to pick a core. There is no
  external-emulator process runner, argument template or per-platform backend.
- `library.rs` probes NES/FDS/UNIF through `unko-rom`, SNES images through
  `unko-snes-host`, and N64 files through an N64 signature check. The scan is
  global over the configured library roots, not restricted per enabled platform.
- `unko-cli` remains the headless NES-focused frontend; this plan is scoped to
  `unko-app`.

## Model

### Platform presets

A preset is a compiled-in definition identified by a stable lowercase id:

| Preset id | Display name | Default built-in backend | Default extensions | Built-in probe |
| --- | --- | --- | --- | --- |
| `nes` | NES / Famicom | `nes_accuracy_core` | `nes`, `fds`, `unf` | existing `unko-rom` NES/FDS/UNIF probe |
| `snes` | Super Nintendo | `snes_accuracy_core` | `sfc`, `smc`, `fig`, `swc` | existing SNES header probe |
| `n64` | Nintendo 64 | N64 built-in core (when registered) | `z64`, `n64`, `v64` | existing N64 signature probe |

The preset owns the platform id, display name, default extensions, default
ROM/BIOS/save conventions, and which firmware paths make sense. The profile
owns user choices and overrides. Adding a new preset later is a code-table
entry plus tests, not a free-form user-created platform.

### Profile files

One independent profile file per enabled platform lives under the portable data
root:

```text
<data_root>/profiles/<preset-id>.conf
```

- Only existing/enabled profile files are loaded; a platform without a profile
  file is absent everywhere.
- Files use the same small explicit `key=value` style as `unko.conf`, with
  comments and unknown-key tolerance for forward compatibility.
- Relative paths resolve against the portable data root (the same base as
  `unko.conf`; profile files live under `<data_root>/profiles/`, while their
  stored paths use the schema's data-root-relative form), keeping the data
  folder portable. Writes store paths relative to the data root when possible.
- A malformed or invalid profile disables that platform's launch/settings UI
  with a scoped error; it must not prevent other platforms or global settings
  from loading.
- Removing a platform removes its profile file (with confirmation) and hides
  the platform. It does not delete ROMs, saves, states, screenshots or
  per-game files; the user can add the preset again later.

### Profile schema (v1)

Common fields:

```text
id=nes
name=NES
backend=built-in                    # built-in | external
rom_root=roms/nes                   # repeatable; optional; empty = default ROM root
extensions=nes,fds,unf              # optional override of preset defaults
save_dir=saves/nes                  # optional; empty inherits global save_dir
```

Built-in backend fields:

```text
core=nes_accuracy_core              # must exist in the built-in Registry
# Platform-specific BIOS/firmware paths (preset-filtered), e.g. for NES:
bios_fds=disksys.rom
# Core options currently exposed on the NES/SNES settings pages move here as
# <core-option>=<value> entries, preserving old unko.conf values on migration.
```

External backend fields:

```text
id=n64
name=Nintendo 64
backend=external
executable=/path/to/emulator      # absolute or relative to data root
working_dir=                      # optional; defaults to executable directory
core=/path/to/emulator-core       # optional; available as {core} placeholder
arguments=-L {core} --fullscreen {rom}
wait=true                         # true = run/track until exit; false = detached
extract_archives=temp             # single-file archive members extract to cache
env.RETROARCH_VIDEO_DRIVER=...    # repeatable explicit environment additions
rom_root=roms/n64
extensions=z64,n64,v64
save_dir=                      # optional; exposed to the template as {save_dir}
```

Rules for external profiles:

- `executable` must exist and be a regular file. If it is missing, launching
  that platform reports a clear platform-scoped error; other platforms keep
  working.
- Arguments are parsed by a small quote-aware tokenizer and launched with
  `std::process::Command` directly: **no shell**, no command-string
  concatenation, and each placeholder expands to one literal argument (safe for
  spaces/quoting on Windows and Unix).
- Supported template placeholders: `{rom}` (absolute path to the playable
  file, or the temp-extracted member when an archive was expanded), `{title}`,
  `{platform}`, `{core}`, `{save_dir}`, `{profile_dir}`, `{game_path}` (the
  original library file/archive path). Unknown placeholders fail profile
  validation with the offending token listed.
- `wait=true` spawns the child and tracks it in the frontend, reporting
  "running external emulator", exit status/code, and spawn errors. `wait=false`
  launches detached and reports only spawn errors. While an external emulator
  is running, built-in-only controls (save-state slots, rewind/run-ahead,
  netplay, cheats, input movies) are disabled and labelled unavailable. A
  minimal Stop action is available in wait mode: best-effort terminate the
  tracked child; detached processes are managed by the external emulator/window
  itself.
- For v1, external profiles accept ordinary ROM files. Single-file archives are
  extracted to `<data_root>/cache/external/<platform>/<launch-id>/` using the
  existing safe archive layer and cleaned after a wait-mode run or on next
  launch; multi-ROM archives are rejected with an explanatory error until a
  member-picker design exists. Built-in profiles keep the full in-place archive
  membership support.
- External emulators are the user's installed programs; Unko never downloads
  them, never supplies BIOS/firmware content, and does not pass credentials or
  network settings automatically.

### Scope boundaries

- Per-platform: backend selection, executable/core, working directory,
  arguments, environment, archive policy, wait mode, ROM roots, save-dir
  override, BIOS/firmware paths, extension list, and core-specific option rows
  moved from global NES/SNES sections.
- Global and shared (unchanged): window/UI layout, theme, video filters/palette/
  shader/aspect/scaling, audio rate/latency/quality/mixer, controller/gamepad
  bindings and ports, hotkeys, recording preferences, ROM Manager settings,
  network settings.
- Game properties remain per-game and override the profile where applicable
  (region, per-title input mapping, header overrides).
- v1 has one active backend per platform. Supporting several named external
  emulator profiles per platform (with per-game selection) is a later schema
  extension, not part of the first implementation.

## Migration and defaults

- **Existing configs (`unko.conf` present):**
  - Create `profiles/nes.conf` from the existing global settings, with
    `backend=built-in`, `core=nes_accuracy_core`, existing `fds_bios`, and
    existing NES core-option keys copied/migrated. This preserves the current
    default NES behavior.
  - Create `profiles/snes.conf` and/or `profiles/n64.conf` only when the old
    config already references those systems in `library_root=snes|...` /
    `library_root=n64|...` (or the existing library contains entries for those
    systems at migration time). Do not create profiles for systems the user
    does not have.
  - Existing global `library_root` entries are folded into the matching
    profile's `rom_root` list; new writes stop emitting legacy global
    per-system keys, while the loader keeps reading old `unko.conf` keys as a
    one-time fallback during the transition.
  - Creating a platform later seeds its profile from any legacy global values
    still present (NES/SNES firmware paths etc.) so nothing silently disappears.
- **Fresh install:** no platform profiles by default; Library and Settings show
  an "Add a platform" empty state populated from the preset list. The user
  enables exactly the platforms they own. (If the owner prefers NES pre-enabled
  on first run, that is a one-line default choice, not a schema change.)
- **Portable data:** profile paths stay relative under the data root; moving the
  folder including `profiles/` moves the configuration unchanged.

## UI changes

1. **Settings → Platforms** (new category rail page):
   - Lists only enabled platform profiles (for example NES and N64) plus an
     **Add platform** button/selector listing presets not yet enabled.
   - Selecting a platform opens its own subpage; there is no shared form whose
     fields bleed between platforms.
   - **Remove platform** with confirmation; explains ROM/save files are kept.
2. **Per-platform subpage** sections:
   - **Backend**: Built-in (core combo from the live `Registry`, showing
     missing cores clearly) or External emulator (executable path picker/text,
     working directory, optional core file, arguments template, wait checkbox,
     environment key/value rows, archive policy).
   - **Folders & files**: ROM roots list, optional save-dir override, preset's
     BIOS/firmware paths (e.g. NES FDS BIOS; SNES IPL/CX4/DSP1).
   - **Detection**: editable extension list (preset defaults shown), plus a
     note that built-in preset content probes still decide recognition.
   - **Core options** (built-in only): the existing NES/SNES-specific controls
     that apply to that system, stored in this profile.
   - **Validation summary**: resolved executable/ROM/save/BIOS paths and
     profile-scoped warnings/errors (missing executable, bad placeholder,
     missing core, invalid extension token).
3. **Library and ROM Manager**:
   - Platform filters, scanning, entry system labelling and ROM Manager
     platform views use only enabled profiles; a disabled/absent platform's
     roots are not scanned and are not shown as empty placeholders.
   - Reveal/unconfigured-platform empty states point to Settings → Platforms.
4. **Launch/status UI**:
   - Built-in launches proceed through the existing `Player` path with the
     profile's selected core.
   - External launches resolve the profile, validate paths/arguments, spawn via
     `std::process::Command`, and show running/exit/error status. Built-in-only
     controls are visibly disabled while an external process owns the platform.
   - External processes are not fed by Unko's controller mapping unless the user
     configures their emulator separately; no implicit controller automation in
     this phase.

## Implementation sketch and phases

Proposed modules in `unko-app`:

- `profiles.rs`: preset table, `PlatformProfile` parse/serialize/validate,
  placeholder tokenizer/template expansion, per-profile path resolution,
  migration from legacy `unko.conf`, and pure unit tests.
- `external.rs`: external-emulator command construction and process runner
  (spawn, wait/track, exit/error status, archive staging policy), with no UI
  dependency.
- `settings.rs`, `library.rs`, `paths.rs`, `player.rs`, `app.rs`: wire enabled
  profiles into core selection, scanning/filtering, per-sample settings pages,
  migration, and launch/status behavior.
- `docs/frontend.md` / `docs/platforms.md`: document profile files, external
  placeholders, data-root portability, and limitations.

### Phase 0 — Schema and preset core (pure logic)

- Add presets table and profile data model/parser/serializer/validator; path
  resolution and placeholder expansion; migration plan tests.
- Exit gate: unit tests cover NES/N64-only configs, malformed profile isolation,
  all placeholder expansion/quotes, unknown placeholder errors, relative path
  round-trips, and legacy migration cases.

### Phase 1 — Built-in profiles and visibility

- Load enabled profiles; keep unconfigured platforms out of Settings/Library/
  ROM Manager; route built-in launches via profile-selected core from
  `Registry`; implement migration/default handling; fold existing NES/SNES
  settings into profiles while keeping global video/audio/input/hotkeys intact.
- Exit gate: only profiles present are scanned/shown; NES and N64 profile
  directories/extensions/BIOS values are independent; removing one leaves the
  other functional; existing NES behavior/migration preserved; all current app
  tests pass.

### Phase 2 — Platforms settings UI

- Add Settings → Platforms list/add/remove and per-platform subpages with
  backend, folders/files, detection, core options, validation summary.
- Exit gate: UI helper tests/state transitions cover add NES, add N64, edit one
  without changing the other, remove platform keeps files, scoped validation
  errors; markdown/docs and manual smoke pass.

### Phase 3 — External emulator backend

- Add external fields/UI, tokenizer/template expansion, `Command` launch with
  optional wait/track and stop-for-wait, archive single-member staging/cleanup,
  status/error reporting, disabling built-in-only controls for external runs.
- Exit gate: unit/integration tests use a harmless test helper executable (or
  platform-appropriate script) to verify argument substitution including spaces
  and quotes, environment, working dir, wait exit-code/error reporting, missing
  executable errors scoped per platform, no shell invocation, and archive
  rejection/cleanup paths. NES built-in launch remains unaffected while an
  external N64 profile is configured.

### Phase 4 — Polish and documentation

- Finish empty/first-run onboarding, migration edge cases, profile file comments,
  portable-round-trip checks, error copy, and documentation examples for NES/
  N64-only and built-in+external setups.
- Exit gate: docs/markdown/typos/CI green; acceptance checklist below verified.

## Acceptance checklist

- [ ] Fresh install with no profiles shows an Add-a-platform state; Settings,
  Library filters and ROM Manager contain no unconfigured platform.
- [ ] A user can add NES and N64 only; Settings shows just those two platform
  pages; SNES is absent and its roots are not scanned.
- [ ] Changing the N64 profile's executable, arguments, ROM root, save dir or
  BIOS paths has no effect on NES (and vice versa); a malformed N64 profile does
  not break NES or global settings.
- [ ] Built-in NES profile launches the selected registry core and preserves
  current behavior, including existing save/state/ROM data after migration.
- [ ] External N64 profile launches the configured executable with expanded
  literal arguments (no shell), applies working directory/environment, and
  reports spawn/exit/error status; missing executable errors are scoped to N64.
- [ ] Wait-mode external run reports running state and exit; Stop attempts to
  terminate the tracked child; detached mode does not pretend to control it.
- [ ] Built-in-only controls (save states, rewind/run-ahead, netplay, cheats,
  input movies) are disabled while an external profile is active and remain
  available for built-in profiles.
- [ ] Removing N64 hides it without deleting ROM/save/state files and leaves NES
  working; portable data root round-trips relative profile paths.
- [ ] Existing `unko.conf` migration creates NES plus SNES/N64 only when those
  systems were already referenced, and no global video/audio/input/hotkey
  behavior changes unexpectedly.

## Risks and open extensions

- **Multiple emulators per platform / per-game backend choice:** v1 has one
  backend per platform. The schema should make adding a named profile list and
  per-game override a later extension rather than a rewrite.
- **External process lifecycle on every OS:** wait/track uses portable
  `std::process` behavior and best-effort termination; window focus/controller
  automation, pause screens, recording integration and RetroArch-specific
  features are explicit non-goals for v1.
- **Archive staging:** single-member temp extraction is bounded; multi-file
  archive/member selection and cleanup on hard kills need a follow-up design.
- **Global vs platform overrides:** if users later want per-platform video/
  shader or controller mappings, extend the profile schema with optional
  overrides while keeping current globals as defaults; v1 deliberately keeps
  those shared per the owner's decision.
- **CLI parity:** `unko-cli` stays headless NES-focused in this plan; sharing
  `profiles.rs` with it is a follow-up if needed.
- **External integrations:** no downloader, credentials, BIOS bundling,
  store imports or LaunchBox import in v1; all paths/files remain user supplied.

## LaunchBox 14.1 reference (2026-12-17)

The owner supplied `LaunchBox-14.1-Setup.exe` (502 MiB, Windows PE32 Inno Setup
installer, product version 14.1, built 2026-05-22). The installer was not run
in this Linux environment; its metadata was inspected and compared with the
LaunchBox 14.1 changelog (released 2026-10-29/30). Relevant points for this plan:

- LaunchBox 14.1 remains an external-emulator launcher/metadata frontend. Its
  Emulator plugins can add settings to Edit Emulator with **global and
  per-platform options** (starting with MAME and RetroArch); automatic settings
  management is off for existing/manually configured emulators and on for
  emulators newly installed by LaunchBox. This validates the per-platform
  profile split here, but Unko v1 stays manual: one built-in or external backend
  per enabled platform, explicit executable/core/arguments, no emulator plugin
  SDK or automatic emulator configuration/installation.
- LaunchBox 14.1 expands managed plugins: storefront plugins (Amazon, EA, Epic,
  GOG, Steam, Ubisoft, Xbox), plugin-supplied metadata/media/achievements/
  play-time providers with priority controls, a Plugin Manager, and an extended
  plugin SDK with emulator/storefront/game-discovery/shared-service capabilities.
  Unko has no plugin system in this plan; the profile schema should stay open to
  future core/emulator option keys and a later plugin extension rather than
  baking in LaunchBox-specific plugin behavior now.
- Other 14.1 features show the wider gap outside the profile scope: Big Box
  arcade trackball/spinner navigation and RetroAchievements progress/time-to-beat
  in themes, MAME high-score expansion, include/exclude quick filters with
  playlist persistence, automatic EmuMovies media downloads, Unbroken Account
  cloud/ratings sign-in, notifications/offers, and library performance work.
  Library include/exclude filters are a small future candidate for Unko; TV
  themes/Big Box, achievements, storefronts, media scraping and plugin-provided
  metadata remain out of scope for this plan.
- The comparison reinforces the v1 contract: global video/audio/input/hotkeys
  shared; per-platform backend/paths/options independent; only enabled platforms
  visible; external launch is a manual command template with optional wait/track,
  not automatic emulator settings management.
