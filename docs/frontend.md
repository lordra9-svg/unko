# Frontend and GUI/UX blueprint

The frontend follows **Dolphin's desktop UX**, not its code or assets. Dolphin is
GPL-2.0-or-later; this project is MIT. We take the *information architecture*
and interaction model — main window, game library, toolbar, settings categories,
per-game properties — and implement it originally in Rust with `egui`/`eframe`.

Nothing is copied from `refs/dolphin`: no source, no icons, no theme files, no
translated strings. Menu names below are functional labels, written for this app.

## Dolphin's structure (what we borrow)

```text
MainWindow
├── MenuBar        File · Emulation · View · Movie · Tools · Help
├── ToolBar        Open · Refresh · Play/Pause · Stop · Fullscreen ·
│                  Screenshot · Config · Graphics · Controllers
├── central stack
│   ├── GameList   list view (table) or grid view (covers)
│   │              search bar, platform/region filters, columns, double-click to play
│   └── RenderWidget  emulation surface, fullscreen-capable
├── dock widgets   logs, registers, code, ...

SettingsWindow
├── General · Graphics · Controllers · Interface · On-Screen Display ·
│   Audio · Paths · GameCube · Wii · Advanced
└── per-game properties (separate dialog)

Game list columns
Platform · Banner · Title · Description · Maker · ID · Country · Size ·
FileName · FilePath · FileFormat · BlockSize · Compression · TimePlayed · Tags
```

Key interaction rules worth keeping:

1. **The library is the home screen.** Launching is double-click / Enter, not a
   blocking file dialog.
2. **One toolbar for the verbs that matter**: open, refresh, play/pause, stop,
   fullscreen, screenshot, settings.
3. **Settings are a single window with a category rail**, not a pile of modal
   dialogs. Categories are stable and discoverable.
4. **Per-game properties are separate from global settings** (Dolphin's
   Properties dialog), so a ROM can override region/filter/etc.
5. **Status is always visible**: current game, core, FPS, resolution, slot.
6. **Search is a mode of the library**, not a separate page.
7. **Fullscreen hides chrome and keeps hotkeys.**

## Unko mapping

| Dolphin | Unko (NES first) | Status |
|---|---|---|
| GameList (table/grid) | Library table + grid toggle | now |
| Search bar | Library search field | now |
| Platform column | System (`nes`) | now |
| Title / FileName / FilePath | Title, file name, path | now |
| Archive members | `.zip` / `.7z` / `.rar` entries read in place | now |
| Size / Country / ID | Size, region guess, mapper, CRC32 | now |
| TimePlayed | per-game counter in `<save_dir>/playtime.conf`; accumulated only while the game runs (not paused), flushed every 30 s and on stop/exit; showed in the library **Played** column, in grid view and in Game properties, with per-game and global reset | now |
| Banner / Description / Maker | not applicable yet | — |
| MenuBar: File | Open ROM, ROM folder, Rescan, Exit | now |
| MenuBar: Emulation | Play/Pause, Stop, Reset, States, Save states…, Screenshot, Fullscreen | now |
| Save-state manager | Emulation → Save states…: 10 numbered slots per game with custom names, 64×60 thumbnails, frame/time/size metadata, per-slot save/load/delete, orphan pruning and confirmed clear-all; names live in `.meta` sidecars | now |
| MenuBar: View | List/Grid, status bar, fullscreen | now |
| MenuBar: Tools | Settings, Controllers, Graphics, ROM Manager | now |
| MenuBar: Help | About | now |
| ToolBar | Open (picker, archive-aware), Refresh, Play/Pause, Stop, Reset, Fullscreen, Shot, Config | now |
| Library drop target | drop a ROM/archive to open it and add its folder; drop a folder to add it as a root | now |
| Controller UI | D-pad/A/B/Start/Select library navigation; Start controller menu; Start+Select pause menu while playing | now |
| RenderWidget | `egui` texture viewport, aspect-correct | now |
| Settings: General/Interface | theme, pause on focus loss, confirm stop, detachable windows, play-time summary + clear, reset-all | now |
| Settings: Graphics | filter, palette + `.pal` import, aspect, integer scale, supersampling, GPU output shaders (scanlines/LCD/CRT/NTSC Budget/Premium, brightness/sharpness), Famicom 3D glasses anaglyph, window presets | now |
| Settings: Audio | sample rate, latency target, resampler quality, output filter, volume/mute, per-channel mixer | now |
| Settings: Controllers | NES per-port Connected source (Auto/None/Keyboard/Gamepad 1-4/Mouse Zapper/Paddle/SNES-Subor) and protocol dropdown; SNES port device selectors (Gamepad/Super Multitap/SNES Mouse/Super Scope) with mouse sensitivity; rebinding, Restore default controls | now |
| Settings: Paths | portable data root, ROM dir, save dir, per-system library roots | now |
| ROM Manager | separate remembered OS window; full virtualized DAT list, 1G1R preferences, fixdat/CSV, read-only verify/audit with per-ROM detail and an in-window **Verify** panel (clean status, matched source/hash/headerless, missing/unknown/duplicate sections), safe copy/rebuild (loose, deterministic ZIP, TorrentZip-style or 7z sets) with optional verified move, rebuild and post-rebuild verification on the background worker with write/verify progress, persistent scan cache with entry/size display, a disable toggle and Clear cache | now |
| Settings: NES page | region, mapper/header info, deterministic RAM | now |
| Settings: Advanced | core id, log level, state format | now |
| Per-game properties | Tools → Game properties…: timing region, per-port controller devices, header mapper overrides and play time (with reset) per game, saved as `<stem>.game`/`playtime.conf` and applied on the next load | now |
| NetPlay | Tools → NetPlay…: host/join 2-4 players; direct UDP, hole punching and the `unko-relay` room all run **GGRS** rollback (repeat-last prediction, checksum desync detection; relay frames use player-slot member ids). Player slot, 0-16 frame input delay, UPnP-IGD, STUN, manual public endpoint, engine/frame/confirmed/rollback/predicted/depth counters; rewind/movies/run-ahead disabled; LAN two-host harness validates the transports, Internet run needs two networks | now |
| Achievements | separate milestone (credentials/network) | blocked |

## Platforms

The shell is one egui/eframe codebase with platform backends behind it:

| Target | Input | Audio | Paths |
|---|---|---|---|
| Linux | SDL3 | cpal/ALSA or PulseAudio | portable `unko.conf` or platform dirs |
| Windows | SDL3 | cpal/WASAPI | portable `unko.conf` or platform dirs |
| macOS | SDL3 | cpal/CoreAudio | portable `unko.conf` or platform dirs |
| iOS | SDL3 + touch overlay | cpal/CoreAudio | `ProjectDirs` data root; `UNKO_HOME` override |
| Android | SDL3 + touch overlay | cpal/AAudio | `ProjectDirs` data root; `UNKO_HOME` override |

SDL3 is built from source by Cargo for the desktop targets. The mobile shells
use the touch overlay as their primary controller and a no-op gamepad backend,
because SDL3 needs the platform SDKs; a native `GameController`/`Gamepad`
backend can replace it without touching the UI. CI checks the full workspace
on Linux, Windows and macOS, and both the NES core and the complete app shell
for the Android and iOS Rust targets. The packaging scaffolds live in
`crates/unko-app/android` (Gradle + `cargo-ndk`, `NativeActivity`) and
`crates/unko-app/ios` (XcodeGen + static library); see `docs/platforms.md`.
Signed/notarised release builds and device validation still need those
platform toolchains.

## What is deliberately different

- **No Qt, no C++ UI.** `egui` keeps the shell in the same workspace and builds
  on Linux/Windows/macOS/wasm. If the app later needs native menus and a
  document-based macOS feel, the `Core` boundary does not change.
- **No ROM database dependency.** Titles come from file names; metadata comes
  from the iNES/NES 2.0 header (UNIF files are converted before loading). A game database can be added behind the same
  library model.
- **Native file dialogs are optional.** `rfd` is used for ROM/save folders and
  palette import on desktop; text entries remain for platforms without a
  dialog backend, so the UI works in a headless/CI environment.

## Window geometry

Detached windows and the main window are created with their default sizes. The
UI applies a remembered geometry only on the first frame a window appears; it
never reapplies or auto-resizes it afterwards. Moving or resizing a window
updates its `layout_*` key in `unko.conf`, which is written on close/exit and
restored next time. Embedded mobile windows keep their default sizes.

## Portable data

Settings → Paths shows the resolved data folder, a **Copy path** button and
**Use portable defaults**. All player-owned files (states, thumbnails, SRAM,
cheats, per-game profiles, FDS writes, movies, screenshots and recordings)
are created under the save folder, and `unko.conf` stores paths relative to
the data folder when they are inside it. This makes the folder relocatable
between machines; see `docs/platforms.md` for the resolution order and the
`--data-dir` / `UNKO_HOME` overrides.

## Implementation notes

- `egui`/`eframe` 0.31, pinned.
- Video: the core's RGBA frame is uploaded to a texture each frame. The
  viewport offers Fit, 4:3 and 8:7 aspect modes, an automatic or fixed 1-6x
  integer scale, and 1-3x output supersampling (the frame is upscaled before
  the linear downscale to the window; the PPU stays 256x240). The output
  shader presets (scanlines, LCD grid, CRT vignette, NTSC Budget and NTSC
  Premium) run in a custom glow fragment shader: the frame is copied into a
  private GL texture and drawn as a fullscreen triangle into the viewport
  callback, with brightness/sharpness uniforms. NTSC Budget uses a 3-tap
  chroma filter, Premium a 7-tap filter, both with a light scanline blend.
  iOS keeps the egui texture path and its overlay fallback.
- Accuracy options mirroring MiSTer: PPU reset behaviour (Famicom/NES),
  work-RAM clear (Keep/$00/$FF/Random) on soft reset, audio source
  (Both/Internal/Expansion/None), overscan cropping, software-mask edge
  masking and the NES 2.0 missing-header warning. Defaults keep the previous
  behaviour.
- Windows: Settings, Devices and the Debugger open as native OS windows on
  desktop (each remembers its own size/position); mobile embeds them as
  panels. The General page has a confirmed "Reset all settings" that restores
  the config, layout, hotkeys, bindings, devices and per-game profiles and
  removes state thumbnails, while never touching save states, SRAM or
  recordings.
- Speed: playback presets 25/50/100/150/200/300%, a hold-to-fast-forward key
  (Tab) and frame advance (Period, or Emulation -> Frame advance). Audio is
  paused while the speed is not 100% so it cannot drift or pitch-shift; the
  recorder still captures the run.
- Rewind: hold Backspace (or Emulation -> Rewind) while paused to step back
  one frame. Full keyframes every 30 frames plus the per-frame input log are
  replayed exactly; the ring budget is 64/128/256 MiB (default 64, tens of
  seconds depending on the mapper). Recording and non-100% speeds suspend the
  buffer.
- Run-ahead: 0-4 extra frames (Emulation -> Run-ahead or Interface). The
  first frame is committed and its end state is captured, 1-3 prediction
  frames are drawn, then the committed state is restored so gameplay
  advances exactly one frame per update. It is suspended at non-100% speeds,
  while a movie is active and with live debugger breakpoints.
- Input movies: Emulation -> Movie records the four controller ports from the
  current machine state and writes `<save dir>/recordings/<stem>.movie`
  (`UNKOMOV1`: stem, full start state, one 4x u16 input word per frame).
  Playback reloads the start state first, so a movie can be captured or
  resumed mid-game. NES movies embed the current `UNKOST25` NES state; legacy
  `UNKOST24` NES start states still load because the core reads that format,
  while older NES states (`UNKOST23` and earlier) are refused and require a
  compatible older build (see the state-format notes below). SNES movies embed
  the SNES core's own (bincode) state format, not `UNKOST25`. The status bar
  shows `MOVIE REC n` while recording
  and `MOVIE n/total` during playback; playback stops and pauses at the end.
- Pacing: a `Duration`-based accumulator targets 60.0988 Hz and runs at most
  four catch-up frames per repaint; vsync is left to the windowing backend.
  The UI sleeps until the next frame deadline (`request_repaint_after`), so an
  idle-but-running console wakes once per frame instead of spinning, and a
  suspended process never replays its stall: any backlog past the four-frame
  catch-up is discarded, keeping latency and audio in real time. Integer
  durations prevent fractional-frame drift, so a long session cannot start
  emitting double frames. Pausing drops the UI cadence to 4 Hz, and an
  unpause/load resets the clock so the first frame is presented immediately.
- Input: keyboard map is arrows + Z/X/A/S + Enter/Shift; SDL3 gamepads are
  hot-plugged, remappable, support analog-stick D-pad input, auto-fire and
  per-game profiles. A gamepad-to-player matrix routes each physical pad to
  P1-P4 (two pads on one player merge), and both the two NES ports and each
  physical pad can be disabled. The Devices window lists the port devices,
  every detected pad, its assignment and connection state. The input display
  and an on-screen touch controller are available for mobile and can be
  previewed on desktop. The library grid takes 1-8 columns and the list view
  shows any combination of system, file, size, region, mapper and modified
  columns.
- SNES controller ports: Settings -> Controllers selects Gamepad, Super
  Multitap (slots 0-3 read the four logical players from the keyboard port
  selection and gamepad 1-4 matrix; with a Super Multitap on both ports each
  reads the same four logical players and is gated by its own physical port),
  SNES Mouse (relative pointer motion and
  left/right buttons inside the viewport; motion accumulates until the core
  latch) or Super Scope per physical SNES port. Standard SNES gamepads keep
  the existing keyboard/gamepad mapping on ports 0/1 and the
  `Core::set_input` path. The Super Scope maps the pointer to the emulated
  256x224 display (clamped, using the aspect/integer-scaled viewport rect),
  left click is the trigger, right click the cursor button, Enter or gamepad
  Start is Pause and Shift or gamepad Select toggles Turbo. The app's logical
  keyboard/gamepad mask (A/B/Select/Start/D-pad in the NES layout) is translated
  to the SNES auto-poll bit layout for standard SNES gamepads and Super
  Multitap slots; unmatched logical bits are ignored, so SNES X/Y/L/R have no
  desktop binding. The SNES Mouse
  sensitivity option is Slow (1x, the core power-on default), Normal (1.5x)
  or Fast (2x). Only the active device on a port receives input; changing
  devices resets that device's host input. These SNES peripheral paths are
  covered by synthetic unit tests only; no game ROM or hardware capture has
  validated the app mapping.
- Controller-port devices: each port can be a gamepad, Zapper, Arkanoid
  paddle (mouse steering + fire), SNES/Subor mouse (32-bit report with
  sign-magnitude motion and sensitivity cycling), Power Pad or the Family
  Trainer variant
  (on-screen 12-pad mat), Family
  BASIC keyboard (host keys map to the documented 9x8 matrix), a Four Score
  adapter (four players across both ports), the Famicom microphone (`$4016`
  D2, held from the Devices window) or the Family BASIC data recorder
  (cassette bit loopback on `$4016`), the Miracle Piano transport, and the
  Datach scanner with its internal X24C02 and cartridge X24C01. Settings -> Controllers selects the
  device per port and applies it immediately. Selecting the Miracle Piano
  shows a clickable 49-key keyboard (C2-C6) that sends Note On/Off through the
  clocked transport. A toggle maps the number/QWERTY/ASDFG/ZXCVB rows to the
  same notes and suppresses the Space pause hotkey while active. Mapper 188 (Karaoke Studio)
  presents its own cartridge microphone: the Devices window shows the same
  microphone checkbox, the A/B bits follow controller port 1, and the ADC
  reads through `$6000-$7FFF`. **Use system microphone** opens the selected
  cpal input and gates its peak through a configurable threshold (default
  -34 dBFS, short hold) into the same bit; the Devices window lists input
  devices and persists the choice. Vs. System mapper-99 carts add a
  **Vs. System** section to the Devices window: Coin 1/2 pulse the acceptor
  contact for four frames, and Service, DIP 1-8 and the primary-CPU flag map
  directly onto `$4016`/`$4017`. The DIP switches and primary-CPU flag are
  remembered per game in `<stem>.vs`; coin and service always start released.
- Audio: cpal output with a lock-free ring buffer, device-rate resampling,
  volume/mute and underrun statistics. The stream is opened once at startup
  and fed one mono sample per emulated frame. The Audio page selects the
  target buffer latency (15-250 ms, default 60), the resampler quality
  (Fast/Standard/High: 0.42/0.46/0.49 cutoff with Hann/Blackman/
  Blackman-Harris windows), and the output filter model (NES RF, Crisp,
  Warm, Linear, or a custom high-pass/low-pass pair). The per-channel mixer
  has a gain slider and a mute switch for pulse 1/2, triangle, noise, DMC and
  expansion audio; all values are host preferences, never part of a save
  state. The page also reports the measured queue depth, underruns and
  dropped samples.
- Cheats: the window accepts Game Genie and raw-RAM rows. Decoding happens in
  `unko-nes-host`; the GUI itself only links `unko-core` and the host adapter.
- Debugger: a separate window with CPU registers/flags and a live
  disassembly, PPU timing, palette and OAM views, APU channel meters, a
  hex viewer/editor for CPU/PPU/OAM memory and PC breakpoints. Stepping works
  while paused (F10 = one instruction, F9 = one frame); with breakpoints set,
  the player executes one instruction at a time and pauses before the
  breakpoint instruction. Open it from `Emulation -> Debugger` or with
  `--debug`.
- Video: Raw, Composite/NTSC and CRT (composite + scanlines + bloom)
  filters, plus Canonical 2C02, Consumer TV, RGB monitor, Monochrome, the
  generated Vivid/Soft/PAL-like/Studio models and a Custom `.pal`/`.palette`
  import. The generated models are parameter variations of the ares NTSC
  waveform model (ISC), not hardware captures; Canonical + Raw is the default
  so reference traces stay comparable. See Settings -> Graphics.
- Cheats: Game Genie (6/8-character, with compare) and raw RAM writes, up to
  32 entries per game, enable/disable, stored as `<stem>.cheats` beside the
  states. Open from Tools -> Cheats; Game Genie substitutions apply to PRG
  reads and raw RAM writes apply before each frame. Cheats are host state and
  never enter a save state.
- Recording: WAV audio, numbered PNG frames and animated GIF, written under
  `saves/recordings`; all encoders are pure Rust and work on every target.
- State/SRAM: `saves/<rom>.<core>.slotN.state` and `saves/<rom>.sav`; the core
  never touches the filesystem. States are written with an `UNKOST25` header
  (legacy `UNKOST24` states are still read), a ROM fingerprint and the mapper
  state, so a state cannot be loaded into a different image or core. The
  former TetaNES state files are ignored.
- Audio playback is active through cpal; the Audio page reports the actual
  device rate, channel count, target and measured latency, underruns and
  dropped samples. The queue is primed on the first frame, trimmed after a
  stall, and an underrun repeats the last sample with a short decay instead
  of inserting a hard zero.

The NES state format prefix changed from `UNKOST24` to `UNKOST25`: new builds
write only `UNKOST25` states and still read legacy `UNKOST24` slots (a
`UNKOST24` Coolboy state loads with PRG-RAM enabled and writable defaults).
The Coolboy legacy default applies only when the state magic is `UNKOST24`;
a `UNKOST25` state whose Coolboy mapper payload is short is rejected and
leaves the live game unchanged.
Older pre-bump builds reject `UNKOST25` states, so rolling back only the
binary after a new save cannot resume that `UNKOST25` progress: rollback
requires a compatible build and matching state, sidecars and disk images.
`UNKOST22`/`UNKOST23` and earlier slots are still rejected with a
bad magic/version error. Manual saving
never overwrites an older-format slot (including a readable `UNKOST24` slot):
it refuses and suggests another slot.
Automatic shutdown saving also refuses a legacy active slot. On an explicit
Stop it keeps the game open with a notice so new progress can be saved to
another slot and Stop retried; app exit instead uses the empty-slot or backup
fallback below. Pressing Stop a second time forces the stop without writing a state
when the checkpoint write fails; automatic switch or reload paths do not
consume that retry, so an explicit Stop must be used first. If battery or disk
data cannot be flushed before switching games, the switch is refused with an
error. Replacing an existing NES state slot requires both read and write
permission: the header is read to verify its format, and unreadable existing
files are preserved as conflicts; non-NES saves keep write-only behavior.
Ordinary saves update `.thumb`/`.meta` sidecars through a restrictive temp
file inside a private per-attempt staging directory and rename. The staging
directory is created owner-only: Unix mode `0o700` subject to the process
umask (any parent default ACL is masked to deny group/other access), macOS
`mkdirx_np` with mode `0o700` and an empty ACL carrying
`ACL_FLAG_NO_INHERIT`, and Windows `CreateDirectoryW` with a protected DACL
granting access only to the creating user SID. On Linux/Android and macOS/iOS
the temp file is created relative to a stage-directory descriptor opened
without following a final symlink using lookup/search-only flags
(`O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC` on Linux/Android,
`O_SEARCH | O_NOFOLLOW | O_CLOEXEC` on Apple targets), so directory read
permission is not required and a `0o300` directory left by a restrictive umask
such as `0477` still opens; the descriptor is verified to be a directory owned
by the current effective uid with no group/other permission bits. After that
verification, if the umask narrowed the directory below owner write+search
(for example `0577` leaves `0o200`), the missing owner write/search bits are
added through the pinned descriptor itself (`(mode & 0o2700) | 0o300`: the
verified owner bits and any inherited setgid bit, never through a mutable
path, so a replaced staging-directory path cannot redirect the chmod), owner
read stays as the umask left it (so a `0477` mode `0o300` is already owner
write+search and is left as is), group/other rwx bits are never added, and
the descriptor is re-verified to be this euid's owner-only directory with
owner write+search before the temp is created. On Linux and Apple targets the
kernel clears `S_ISGID` on chmod when the caller is not a member of the
staging directory's group and lacks `CAP_FSETID`, so a setgid save directory
whose group the caller reaches only through an ACL cannot retain the inherited
group on a newly staged sidecar; existing sidecars can still fall back to
in-place writes. On Apple targets the
`O_SEARCH` open itself is authorized with owner search, so a directory narrowed
to `0o200` or `0o000` fails to open before that descriptor-based repair can
run; when the open fails there, the missing owner write/search bits are
restored through the parent directory (`fstatat`/`fchmodat` with
`AT_SYMLINK_NOFOLLOW`, never following a final symlink, requiring the current
euid's owner-only directory, adding only the missing owner write/search bits
while preserving any inherited setgid (`(mode & 0o2700) | 0o300`), and
confirming the post-restore mode including the setgid bit), and
the `O_SEARCH` open is retried and then confirmed by device/inode, owner and
mode to be the same owned owner-only directory with owner write+search (a
directory replaced by a group-accessible one or by a symlink stays rejected,
and a target that strips the setgid bit fails cleanly as unusable).
Apple target behavior is compile-checked only on the Linux test host; it is
not exercised at runtime. The temp is created with
`openat` mode `0o600`, so replacing the staging directory path between
directory creation and temp creation cannot redirect the temp into another
directory; a failed open, verification or owner write/search restore is cleaned
up and retried. On
macOS
the stage directory's empty non-inheriting ACL means the temp inherits no
parent ACL entries and no descriptor can be opened before the file is
restricted; the later ACL clear remains a no-op safeguard. On Windows the temp
keeps the protected-DACL creation path, created inside the protected staging
directory with an owner-only restricted DACL. On Unix and macOS the staged
copy is written and receives its captured policy only inside the owner-only
staging directory, so other users cannot open the populated staged copy before
publication. On Windows the staged temp is created with a protected DACL that
grants access only to the creating user SID (its owner) and keeps that DACL
through write and revalidation; its handle shares only delete access so other
opens requesting read or write are denied. After revalidation and before
rename, the captured read-only attribute, owner SID and DACL are applied
through that still-open staged handle while its share mode still denies data
read or write opens, and the rename succeeds while the handle stays open, so
publication atomically exposes the final policy.
On all platforms the staged descriptor stays pinned open across the publish
rename through late-policy adoption. On Linux/Android and macOS/iOS the
verified staging-directory descriptor is also kept pinned from temp creation
through publication: before rename the staged entry is confirmed to still be
the staged file by device/inode and then renamed relative to that descriptor,
so replacing the staging-directory path cannot redirect publication, and
failure cleanup unlinks the staged entry relative to the same descriptor
without following symlinks.
For an existing sidecar the replacement applies
Unix owner and group first while the temp remains owner-only (`fchown` may be
denied and then use the in-place fallback below), then copies the Linux
`system.posix_acl_access` ACL xattr through the open temp file descriptor
(`fsetxattr`, with no path lookup for applying the ACL) or the macOS extended
access ACL through the libSystem ACL APIs, and restores the source mode last
before rename, so the staged temp never briefly regains owning-group access
that the copied ACL removes. On Windows the captured read-only attribute, owner
SID and DACL are applied through the still-open staged handle after
revalidation and before rename, and set the replacement's DACL protection
state to match the source (so an unprotected source clears the creation-time
protection and inherits later parent updates like the source; a Windows source
with a null DACL is rejected rather than silently replaced with a restricted
temp DACL; the owner SID is restored so the replacement is owned by the same
principal as the source rather than the current account). If applying the
captured Windows read-only attribute fails before rename, the staged temp and
staging directory are removed, the error is returned, and the existing
sidecar is left untouched; nothing is published. When applying the captured
owner SID or DACL to the staged temp is denied (for example a foreign sidecar
owner or DACL that cannot be restored) and the existing sidecar is a regular
single-link file, the staged temp and staging directory are removed and the
sidecar is rewritten in place preserving its owner and DACL, the same
in-place fallback Unix uses for owner/ACL failures; multi-link or non-regular
sidecars are never modified in place, so the error is returned with the
existing sidecar untouched. Runtime Windows behavior is not exercised on the
Linux test host; Windows changes are compile-checked only.
Failure to copy an existing Unix access ACL
fails the replacement (or selects the safe in-place fallback below) rather
than silently revoking access; other Unix ACL mechanisms and extended
attributes are not copied. When an existing source sidecar has no Linux access
ACL, any access ACL inherited from the directory's default ACL is removed from
the temp through its open descriptor before the source mode is restored, so a
named user granted access by that default ACL cannot be unmasked on the
replacement sidecar. New sidecars stay owner-only while staged. On Unix and
macOS they receive before rename the policy a normal new file would receive
from directory and process creation defaults (Unix umask and any parent
default ACL), and on Windows the captured owner SID, inherited parent DACL and
read-only attribute (captured from the probe) are applied through the
still-open staged handle after revalidation and before rename, matching normal
file creation behavior. On macOS the
new-sidecar probe's inherited extended ACL is captured through the probe
handle before staging so
revalidation compares against the ACL that was copied to the staged temp. An
existing sidecar must also be writable by the current process before
replacement is staged: directory rename permission alone does not replace a read-only
sidecar, and the check opens the old file without truncating it and leaves it
unchanged on failure. The existing sidecar is opened once for that writability
check, and its owner, group, mode, link count and Linux access ACL, macOS
extended ACL or Windows owner SID and DACL are captured through that same
opened source handle rather than re-opened by path, so a shared-directory path
replacement between capture and replacement cannot donate another file's
access policy; the handle stays open until the replacement's policy has been
applied and after publication. Before rename the live sidecar path is re-read
and checked against the captured policy (regular file, Unix
device/inode/owner/group/mode/link count and ACL bytes, or Windows file
identity, owner SID and DACL); if it disappeared, changed inode, stopped being
a regular file or changed policy, the staged temp and its staging directory
are removed and the replacement is refused instead of overwriting the newer
sidecar. POSIX rename has no compare-and-swap, so an external chmod, setfacl
or chgrp that lands on the old inode after this revalidation and before the
rename is detected through the still-open source handle after publish: when
the old inode's owner, group, mode or ACL/DACL changed in that window, the
published path is checked to still refer to the staged file's device/inode
(on Windows the published path is opened and compared by file identity, owner
SID and DACL), the pinned staged descriptor is checked to still carry the
staged captured policy, and the late ownership, ACL and mode (or Windows owner
SID and DACL) is applied through that bound staged descriptor in the same
order used before rename; a failure reports that the sidecar contents were
published but the updated live policy could not be preserved.
If the published path no longer carries the staged policy or is a different
file, adoption refuses to overwrite that concurrent change and reports the
same diagnostic.
The microsecond check-then-rename window itself is accepted as a residual risk.
A successful rename removes the now-empty staging directory best-effort
(leaving an empty owner-only directory behind is harmless); a process
interrupted before publish leaves only the owner-only staging directory and
its staged temp behind: on Unix and macOS other users cannot open or traverse
that staging directory or staged temp; on Windows the staged temp is
created with a protected DACL granting access only to the creating user SID
and keeps it through write and revalidation. While the staged handle remains
open (process running, through write, revalidation, policy apply and
rename), its share mode (`FILE_SHARE_DELETE` only) denies other opens
requesting read or write data access. If the process terminates before
rename, that handle is closed and the share mode no longer applies; the
temp's own DACL inside the owner-only protected staging directory then
governs access: an interruption before the policy apply leaves a temp readable
only by the creating user, while an interruption after the apply but before
rename leaves a temp carrying the captured source owner SID and DACL,
readable only where that DACL already grants read access to the live sidecar.
A hard-linked legacy backup is never modified through
the live sidecar name. If the save
directory refuses temp creation or rename (or a Unix `fchown` to the existing
owner/group is denied) and the existing sidecar is a regular single-link file,
the sidecar is rewritten in place preserving its owner/group/mode or DACL;
multi-link or non-regular sidecars are never modified in place. The in-place
path truncates before writing. When the existing sidecar was readable and at
most 64 KiB the fallback snapshots its previous contents and a failed write
attempts a best-effort restore by seeking to offset 0 and restoring the old
length; larger files and a sidecar that was writable but not readable (opened
write-only) have no snapshot available, and a failed write reports that
restoration was unavailable. In
either case the failure reports that the sidecar may be corrupted or
incomplete rather than only stale. Sidecar update failures are reported in
the save message, and named saves retain that warning alongside the requested
name when the rename succeeds.
On app exit, the app first attempts to save the active slot checkpoint
without repeating an already-attempted persistent-data flush, and falls back
to trying empty slots in order only if that fails (a slot with orphaned
sidecars is treated as occupied). A failed empty-slot write attempts
best-effort cleanup of the partial artifact it created, but cleanup ignores
removal errors: a residue may remain, later recovery counts that path as
occupied and skips it, retrying recovery does not clear it, and residue can
contribute to authorizing the legacy takeover fallback even though the legacy
state is preserved in its exclusive backup. If manually removing a suspected
residue, first verify it is the failed partial write because the filename
alone does not distinguish it from a valid checkpoint. If a candidate empty
slot fails, recovery tries later empty candidates; a successful empty-slot recovery is silent (it
does not report success or the recovered slot number, and suppresses the
original active-slot checkpoint error on stderr), while recovery reports
failure only when none succeeds. The legacy active-slot
takeover below is attempted only when no empty slot accepted the checkpoint;
if empty slots existed but every candidate failed, recovery reports the write
error and leaves the legacy active slot untouched. For FDS games, exit recovery does not save
progress when no empty slot exists: exit legacy active-slot eviction is
refused (see below), so the active legacy slot stays untouched. Before mutating anything the takeover
re-acquires the per-slot writer locks for all slots in fixed slot order and
re-checks under those locks that every slot is still occupied (state or
sidecar), holding them through temp creation, backup, publish and the final
directory sync; if another slot became empty or any slot lock cannot be
acquired, it reports that the legacy state was kept and leaves the legacy
state, backups, temp files and staging directories untouched. Persistent-data flush failures are reported
independently on stderr even when the active checkpoint is saved or recovered
in another slot. If the active checkpoint fails and recovery also fails,
stderr reports the original checkpoint error; when every slot is occupied and
the fallback below does not apply, the fallback error message is reported on
stderr during shutdown, with no separate notice that no empty slot was
available. If all slots are occupied and the active slot holds a readable and
writable legacy Unko state, the exit path takes a per-slot OS-owned advisory
lock file named `.unko-slot-<hash>.legacy.lock` in the slot directory (a
lock-only bounded identity hash: the ASCII-case-folded raw state basename
always, independent of whether the state exists, so a mixed-case slot keeps
the same lock path before and after creation/deletion; case-distinct slots on
a case-sensitive filesystem share one lock safely, and long ROM stems stay
under the filesystem filename limit; the lock file name may persist, but
process exit releases the lock so a stale file is harmless), and normal slot
saves/renames/deletes/clears/prunes take the same lock when it can be created
so recovery cannot overwrite a concurrent successor. Empty-slot exit recovery
holds the candidate slot's writer lock while creating its checkpoint and
retries short lock contention for a bounded period so a metadata-only
operation such as pruning can release the lock. Persistent contention or lock
errors fail the candidate slot so it does not report
`Saved`; however, in the documented unlocked fallback when an absent lock
path cannot be created because directory or filesystem permissions or a
read-only filesystem persistently restrict lock creation, the checkpoint may
still be created and the result reported as `Saved` without a lock. Transient
or unexpected lock-creation errors fail closed and refuse the slot rather
than run unlocked. Pruning takes the
per-slot writer locks for every slot in fixed slot order and holds them across
orphan removal; on contention or any lock error it reports the message and
prunes nothing. On Unix an existing lock path is
checked with metadata before it is opened: a non-regular entry (FIFO,
directory, symlink, socket or device) is refused without opening it, while a
regular lock file that cannot be opened read-write (for example because it is
read-only) is opened read-only and still locked exclusively when free; if
another owner holds it, contention is reported. If the lock path cannot be
opened or acquired at all, routine slot saves and legacy
recovery refuse rather than bypass it; routine slot saves proceed unlocked
only when the lock path does not exist and cannot be created because directory
or filesystem permissions or a read-only filesystem persistently restrict
lock creation, while legacy recovery still refuses rather than run without
the lock. During app exit shutdown retries short
writer-lock contention for a few seconds so a metadata-only rename can finish
and the matching-format checkpoint is written normally, while other slot
operations remain non-blocking apart from the bounded empty-slot candidate
retry above. Operational requirement for legacy takeover in
a shared save directory: stop any older or mixed-version Unko writer before
allowing takeover. Current builds take per-slot OS-owned writer locks, but
older builds take no writer locks and may still hold an open handle to the
legacy state; an older writer whose write completes after takeover's final
identity check can then rename its result over the new checkpoint even though
takeover reported success. Code cannot enforce cooperation from an older
build, so do not mix versions on the same save directory during takeover.
After an aborted takeover the retained `.legacy` backups are hard links to the
live legacy files; an older mixed-version writer saving into the slot rewrites
the shared inode in place, so rollback from those backups after such a save is
unsupported; stop older writers before takeover.
Shared-directory mixed-permission limitation: do not share a save directory
across Unix principals with different permissions (for example one principal
able to update an existing sidecar but persistently unable to create the
per-slot lock file because of directory or filesystem permissions, while
another can create and acquire the lock). A lockless collaborator
can update a sidecar after takeover's pre-publish identity check and before
the post-publish cleanup check; the post-publish check preserves the changed
sidecar, but the new checkpoint has already been promoted with the old slot's
metadata still beside it, so the slot is not left with rolled-back legacy
state. Recovery deliberately does not attempt a rollback in that mixed
permission case because restoring the legacy state under the lock and marker
rules could risk data loss; keep save directories single-principal (or give
all writers the same permissions, including lock creation) instead.
Recovery requires opening the existing legacy
state read+write; a read-only legacy state is reported as not writable and
left untouched. When every slot is occupied and the only legacy checkpoint is
owned by a different Unix uid, exit-save takeover refuses before creating
backups or publishing; the checkpoint owner must perform the transition, or
the player must free a slot and verify a new save. Recovery writes the new
`UNKOST25` checkpoint to a unique temp file inside a private owner-only staging
directory (`.tmpdir`, `.tmpdir.1`, ... if taken; the directory is created Unix
`0o700` subject to the process umask, on macOS through `mkdirx_np` with mode
`0o700` and an empty non-inheriting ACL, and on Windows through
`CreateDirectoryW` with a protected DACL granting access only to the creating
user SID, so the populated staged checkpoint cannot be opened by others before
publication). On Linux/Android and macOS/iOS the temp is created via `openat`
relative to a stage-directory descriptor opened without following a final
symlink using lookup/search-only flags
(`O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC` on Linux/Android,
`O_SEARCH | O_NOFOLLOW | O_CLOEXEC` on Apple targets), so directory read
permission is not required and a `0o300` directory left by a restrictive umask
such as `0477` still opens; the descriptor is verified to be a directory owned
by the current effective uid with no group/other permission bits. After that
verification, if the umask narrowed the directory below owner write+search
(for example `0577` leaves `0o200`), the missing owner write/search bits are
added through the pinned descriptor itself (`(mode & 0o2700) | 0o300`: the
verified owner bits and any inherited setgid bit, never
through a mutable path), owner read stays as the umask left it, group/other
rwx bits are never added, and the descriptor is re-verified through the descriptor
to be this euid's owner-only directory with owner write+search before the temp
is created, so replacing the staging-directory path between creation and temp
creation cannot redirect the temp; a failed open, verification or owner
write/search restore removes that path entry without following symlinks and
retries the next attempt, and the descriptor stays pinned through publication
(which confirms the staged entry identity and renames relative to it) and
cleanup. On Apple targets the `O_SEARCH` open itself requires owner search, so
a staging directory narrowed to `0o200` or `0o000` is repaired through the
parent directory (`fstatat`/`fchmodat` with `AT_SYMLINK_NOFOLLOW`, requiring
an owned owner-only directory, adding only the missing owner write/search bits
while preserving any inherited setgid, and confirming the post-restore mode
including the setgid bit), then the `O_SEARCH` open is retried and its
device/inode, owner and directory type confirmed to be the same directory (a
target that strips the setgid bit fails cleanly as unusable). On Linux and
Apple targets the kernel clears `S_ISGID` on chmod when the caller is not a
member of the staging directory's group and lacks `CAP_FSETID`, so a setgid
save directory whose group the caller reaches only through an ACL cannot
retain the inherited group on a newly staged sidecar; existing sidecars can
still fall back to in-place writes. The temp file itself
is created owner-only `0o600` on Unix, and on macOS with a non-inheriting
ACL so parent inheritable ACL entries are not applied; on Unix a legacy state
owned by a different uid is refused before backups or publication because the staged
temp cannot preserve another owner's access, then on Linux the temp is given
the verified legacy state's access ACL copied from the opened legacy-state
handle through the temp descriptor, or any inherited temp access ACL is
removed when the legacy state has none, and on macOS the captured
`source.access_acl` extended ACL bytes are applied through
`write_access_acl_fd` (or any extended ACL is cleared when the legacy state
has none), before the source mode is restored (a source ACL capture or
apply/clear failure refuses recovery rather than silently widening access),
and the temp is given the verified
legacy state's group and mode
where permitted (adopting the source group with `fchown` when it differs; if
the group cannot be preserved the temp file is removed and recovery refuses
rather than silently dropping collaborator group access; permissions are
applied before the write is flushed and synced).
The foreign-group setgid staging limitation described above also applies to
exit-checkpoint takeover: when the caller is not a member of the save
directory's setgid group and a restrictive umask makes the staging directory
require the owner write/search repair (which clears `S_ISGID` on Linux and
Apple targets when the caller lacks `CAP_FSETID`), the staged temp is created
in the caller's group. When the legacy state's group differs from that temp's
group, checkpoint group restoration is attempted with `fchown`, and if the
group cannot be restored takeover is refused rather than silently dropping
collaborator group access, the staged temp is removed, and exit takeover
leaves the legacy state intact with no exit checkpoint in the active slot
(unlike sidecars, an older-format checkpoint has no in-place fallback). When
the legacy state's group already equals the caller's group, no `fchown` is
needed and takeover proceeds even though `S_ISGID` was lost on the staging
directory. The workaround is setgid directory group membership for the caller
or a umask that leaves the created staging directory owner-rwx so no repair
chmod is needed. On Windows the exit temp file
is created owner-only through `create_restricted_new` and then the captured
owner SID and DACL (`source.dacl`) snapshot is applied once through the temp
handle before any contents are written, refusing recovery when the captured
owner SID or DACL is absent),
creates exclusive
backups of the legacy
state and any `.thumb`/`.meta` sidecars using one `.legacy` suffix group
(`.legacy.1`, ... when any backup path is taken) without overwriting
existing files, and fsyncs the backup files before any original is removed.
Backups are made as exclusive hard links where the filesystem supports them,
preserving the source file's inode, owner, group, mode and ACL/security
descriptor with no exposure window, and the source file contents are synced
through the shared inode (read+write, falling back to read-only only when the
read+write open fails; a sync failure on a successful read+write open is
reported rather than retried through a read-only handle, refusing the backup
and removing the new link) before the link is accepted; if a hard link is unavailable the fallback
copies into a new file that is created and left owner-only (`0o600`) on Unix,
with a non-inheriting ACL on macOS and any inherited Linux POSIX access ACL
cleared through the new backup descriptor on Linux before the payload is
copied, so parent inheritable ACL entries are not applied (source mode bits
and ACLs are not copied; the hard-link path preserves them);
on Windows the fallback captures the source owner SID and DACL once from the
opened source handle, applies them at backup creation through the creation
security descriptor, and applies the same snapshot again through the backup
handle after creation, both before any contents are written, with no
path-based re-read of the source owner or DACL (runtime Windows behavior is
not exercised on the Linux test host; Windows changes are compile-checked
only); other non-Unix platforms apply the source permissions after creation.
The fallback copy is bounded to the source length captured in the legacy
identity before backups start: the opened source handle must be a regular file
of exactly that length, the copy reads at most the captured length plus one
byte, and a source that is shorter or has grown beyond the captured length is
refused with the backup removed, so a changed source cannot force an unbounded
copy while every slot writer lock is held. The hard-link path is unchanged and
needs no length re-check because it shares the captured inode. File contents
are synced on all platforms; the slot
directory is fsynced as well on platforms that support directory fsync
(Unix), while Windows syncs file contents only and cannot confirm
directory-entry durability after power loss. On platforms without directory
fsync (Windows), after publication the takeover does not remove the legacy
sidecars or the cleanup marker; the marker stays so readers keep hiding the
matching legacy sidecars, and the result reports that sidecar cleanup is
deferred. Before publishing it
re-verifies the captured sidecar identities; a changed sidecar or state
identity aborts the takeover, removes the staged temp checkpoint and its
staging directory, and preserves the current path (possibly another
writer's successor or absence) while the legacy state and sidecars are
preserved in their exclusive backup rather than guaranteed live. Once backups and these
identity checks pass, it stages a pending-cleanup marker
`.unko-slot-<hash>.cleanup` in the slot directory containing the new
checkpoint magic together with a recorded raw state basename identity, plus a
fingerprint (length and FNV-1a hash) and presence flag for each legacy
`.thumb`/`.meta` sidecar as it exists before publish. A legacy
`.thumb`/`.meta` sidecar larger than 64 KiB (four times a normal 64x60
RGBA thumbnail) is refused before backups with an explicit
legacy-sidecar-too-large error, keeping the legacy state and sidecars intact
without publishing; a legacy `.thumb`/`.meta` sidecar must be a regular file
(checked without following symlinks) and at most 64 KiB, and a symlink or
other non-regular sidecar is refused before backups leaving the legacy state
and sidecars intact; fingerprint capture and reconciliation bound reads to the
same limit, and a recorded fingerprint longer than the limit does not match.
The state identity is
the ASCII-case-folded basename hash, flagged as folded, when the state exists
on a case-insensitive filesystem, the unfolded canonical stored basename hash
when it exists on a case-sensitive filesystem, and the non-folded caller
basename hash when it is missing. Reconciliation acts on a marker when the
live state exists and its canonical basename matches the recorded identity (a
folded marker also matches a case-insensitive alias), and when the state is
absent it retires an unflagged marker only when the caller's raw basename
matches while a flagged folded marker accepts the folded spelling. A
differently-cased missing alias sharing the folded marker path therefore
cannot retire another slot's unfolded marker. Startup
reconciliation's prefilter inspects the canonical, raw caller-spelling, folded
fallback and current-path marker and tombstone candidates using the same
ownership rules, so a raw-identity marker is still found after a mixed-case
state disappears while the no-work fast path still takes no lock or sync. When a
publish rename changes the stored canonical basename casing on a
case-insensitive filesystem, the marker is retargeted to its post-publish path
with the state identity recomputed from the published state while preserving
the recorded magic, published-state fingerprint and sidecar fingerprints; an
unreadable or malformed marker keeps the previous move/error behavior. The
bounded marker and temp names derive from the canonicalized state file name
when the state exists on a case-sensitive filesystem (so two state files
differing only by case keep distinct markers), while on a case-insensitive
filesystem they derive from the ASCII-case-folded basename even when the state
exists (so any case-only alias resolves to the same stored name and shares one
marker), falling back to the ASCII-case-folded basename hash when the state
cannot be canonicalized. The marker contents are written
and synced in an exclusive temporary file in the same directory, created
owner-only (`0o600`) on Unix and on Windows with a protected DACL granting
access only to the creating user SID, created on macOS with the same `openx_np`
mode `0o600` non-inheriting empty ACL creation (markers, tombstones, pending
records and temp markers all use this restricted creation), then installed at
the final marker path with a
hard link and the temp removed; a hard link atomically refuses to overwrite any
existing entry, so a marker path never exposes a zero-byte or partial marker
and an existing file or symlink (including a dangling symlink) is never opened,
followed or truncated. On filesystems without hard links the install falls back
to creating the final marker path directly with exclusive create (still
refusing an existing file or symlink and never truncating or following), also
with an owner-only protected DACL on Windows; that
fallback can expose a partial trusted marker on a mid-write crash, which the
incomplete-marker reconciliation path handles. If the primary marker path
already exists the takeover aborts before publishing, leaves the legacy state,
sidecars and backups intact, removes its staged temp file and staging directory
and reports that the
pending cleanup marker already exists, with one bounded exception: when the
primary path is an unremovable untrusted entry (for example a directory, or on
Unix a foreign-owned entry in a sticky parent or a parent directory that denies
unlink access) over a readable legacy state, the takeover installs the owned
marker at a free alternate candidate path derived from the stable raw or
folded caller-spelling basename identity in `cleanup_marker_candidates`
(canonical-only candidates are not used because a case-changing publish rename
can change them). Untrusted primary entries are never obeyed, never hide
sidecars and never authorize cleanup or eviction; `has_cleanup_marker`,
trusted-marker lookup, reconciliation and slot deletion recognize a trusted
owned alternate candidate with the same ownership checks, and if no free
alternate candidate exists the takeover still refuses safely. The parent
directory is synced where supported after installing the marker.
Marker provenance is authenticated before it is trusted: on Unix the marker
must be a regular file (checked without following symlinks) owned by the current
effective uid with owner read/write bits and no group or other permission
bits; on macOS its extended ACL must also grant no write-class allow entry
(any ACL read error is untrusted). On Windows the marker must be a regular file owned by the current
process token's user SID whose DACL grants no write-class access to any other
principal (no non-owner allow ACE carrying write, delete, `WRITE_DAC`,
`WRITE_OWNER`, generic write or generic all; a null DACL or any token, owner,
DACL or ACE read/parse failure is untrusted); markers are created with a
protected non-inherited DACL so parent directory permissions cannot silently
restore broader write authority. Once a marker is opened, Windows owner and
DACL trust for its contents is read from that opened handle rather than
re-queried by path, so a path swap between the pre-open metadata check and the
open cannot substitute another file. Marker authority is decided from metadata
(and ownership/type/mode or owner/DACL) before
opening or reading marker contents, so a foreign owner-only marker's open or
read error cannot block save/rename; untrusted markers are ignored when
deciding whether sidecars are hidden and by reconciliation, which leaves them
untouched and returns no pending cleanup so another principal's entry cannot
block saving or renaming. As the one exception, an untrusted marker entry
left by an interrupted pre-publish takeover over a readable legacy state (a
state header that is not the current `UNKOST25` format) is removed without
following symlinks and its directory synced on supported platforms (or without
a directory sync on platforms that lack one, including Windows); sidecars are
never touched. An
untrusted marker over a current-format, absent or unreadable state is still
left in place. The new checkpoint is
published first by renaming the staged temp out of its owner-only staging
directory onto the state path (after the legacy state's captured identity is
re-verified at publish); the now-empty staging directory is then removed
best-effort, since leaving an empty owner-only directory behind is harmless.
The directory is fsynced on platforms that support directory fsync. A process
interrupted before publish leaves the legacy state and sidecars live, and may
also leave the exclusive backup group (`.legacy`/`.legacy.N` backups of the
legacy state and its sidecars), the pending-cleanup marker
(`.unko-slot-<hash>.cleanup`, written and synced before publish), and the
owner-only staging directory containing the staged temp: the backup group is
created and the marker installed before publish, so both can remain; on Unix
and macOS other users cannot open or traverse the staging directory or staged
temp; on Windows the staged exit temp keeps the captured legacy-state owner
SID and DACL, so a principal can open it only where that DACL already grants
read access to the live legacy state. If that publish directory sync fails, the sidecars and marker are kept
so power loss cannot restore the legacy state without its sidecars, and the
result reports the publish sync diagnostic with the preserved backup while
counting the live checkpoint as saved. Only after the publish sync succeeds
and where directory fsync is supported are matching `.thumb`/`.meta`
sidecars removed, the directory fsynced again,
then the marker removed and the directory synced again. On platforms without
directory fsync (Windows), the sidecars and marker are kept and the result
reports that sidecar cleanup is deferred. A sidecar removal
failure or a sidecar-cleanup directory sync failure keeps the marker for the
next-start reconciliation. During reconciliation, a permission or read-only
filesystem failure on a cleanup directory entry (sidecar removal, marker
unlink, retirement tombstone or pending-record creation or removal, or clearing
an existing tombstone) is deferred with `Ok(false)`, retaining the trusted
marker, tombstone or pending record and any unremoved sidecars for a later
retry while saves and renames proceed; all other cleanup I/O errors still
block. If marker retirement fails, the published checkpoint stays saved, the
already-synced sidecar removals remain, the diagnostic is recorded and the
cleanup record stays for a later retry: a failure before the marker is
unlinked leaves the marker (and removes any staged tombstone), while a failure
after it leaves (or restores) a trusted `.retiring` tombstone that blocks
fresh sidecar writes until reconciliation clears it. If the final directory
sync after removing the tombstone fails, the checkpoint stays saved and the
prior sidecar removals were already synced; the diagnostic is recorded and the
code attempts to restore the tombstone so the next reconciliation retries its
removal. Tombstone restoration can also fail: both errors are reported and the
tombstone can remain absent, in which case the next reconciliation cannot retry
its removal (the marker is already retired and the sidecar removals were
already synced).
A
failed publish removes the marker. An `Occupied` publish failure (another
writer replaced or removed the active state before publication) keeps the
current path as that writer left it, preserves the legacy checkpoint in its
exclusive backup, removes the staged checkpoint temp and its staging directory,
and reports the backup
location; the legacy state is not guaranteed to still be live at the active
path in this case. An I/O
publish failure removes the temp and its staging directory and leaves the
legacy state and all sidecars
untouched. If marker retirement also fails after a failed publish, the app
reports the cleanup error without guaranteeing removal: the marker (before it
is unlinked) or a trusted `.retiring` retirement tombstone (after it is
unlinked or restored) can remain, and a later save must reconcile the retained
cleanup record before writing fresh state or sidecars. If the
process stops after publish before sidecar cleanup, the marker remains and
the next `Player::start_with` reconciles it under the
per-slot writer lock: when the live state's canonical basename matches the
recorded identity and the readable state header begins with the recorded
magic, it removes only those legacy sidecars whose
current content still matches their marker-recorded fingerprint and length
and whose modification time is not later than the marker's,
syncs the slot directory, then retires the marker through a sibling
`.retiring` tombstone (no-overwrite install by hard link, or by an exclusive
`create_new` copy of the complete marker when hard links are unavailable,
then unlink marker, sync directory, remove tombstone, sync directory again; an
occupied tombstone name is skipped and the copy fallback retries the next
bounded name without overwriting; if all bounded fixed tombstone names and
all pending-record names are occupied by untrusted entries, retirement is
deferred like an unavailable directory sync, leaving the trusted marker for a
later retry so saves and renames still proceed); a sidecar that differs (a successor
saved new metadata or a thumbnail) or that was absent at marker creation is
left untouched. Reconciliation does not compare the full state fingerprint or
length, so a successor generation with the same magic follows the same
cleanup path: only marker-matching legacy sidecars (content, length and
modification time not later than the marker's, including when a
shutdown-written checkpoint added no new sidecars) are removed while
successor-changed sidecars are left untouched, then the marker is retired.
When the readable header
differs (the pre-publish legacy state is still live), it discards only the
marker (through the same tombstone retirement) and keeps the legacy state and
sidecars. When the state is confirmed absent with a matching identity under the
marker's ownership rule (a raw basename match for an unflagged marker, the
folded basename match for a flagged folded marker, keeping unfolded
case-distinct matching on case-sensitive filesystems), reconciliation syncs
the publish rename, removes matching legacy sidecars, and retires the marker
only when no `.thumb` or `.meta` sidecar remains; otherwise it keeps the
marker. When
reconciliation finds a trusted `.retiring` tombstone it syncs
the directory to make the prior retirement durable, removes the tombstone and
syncs again; if either sync fails the tombstone is kept (or restored) and
reconciliation returns an error so no save proceeds until retirement is
durable, except when the failure is a permission error opening the Unix save
directory for synchronization (for example a write+execute-only save
directory) or a permission or read-only filesystem error while performing a
directory-entry cleanup operation: removing a sidecar, unlinking a marker,
creating or removing a retirement tombstone or pending record, or clearing an
existing tombstone. Reconciliation converts those failures to `Ok(false)`,
retains the trusted marker, tombstone or pending record and any unremoved
sidecars for a later retry, and leaves saves and renames unblocked. All other
cleanup I/O errors still block.
When reconciliation retires the marker successfully, it is therefore retired
before the caller can write fresh sidecars, so a power loss cannot restore the
marker over later saves; on Unix the parent-directory syncs make retirement
durable. This does not hold when reconciliation returns `Ok(false)`: a
deferred permission or read-only filesystem cleanup error leaves the trusted
marker, tombstone or pending record and any unremoved sidecars in place while
saves and renames proceed, and a later power loss may then leave that
marker or tombstone beside newer sidecars (later reconciliation removes only
marker-matching legacy sidecars, so successor sidecars stay untouched). On
platforms without directory sync (Windows), reconciliation does not remove sidecars, clear
tombstones or retire a published marker: it leaves the cleanup records and
legacy sidecars untouched, continues hiding matching legacy sidecars through
the trusted marker, and reports no reconciliation so ordinary saves and renames
proceed without deleting anything (deferred cleanup requires a platform or
filesystem with directory sync). Manual slot deletion and clear-all remove the
state and sidecars but, without directory sync, leave any owned cleanup marker
or tombstone pending and report a pending-cleanup diagnostic rather than
claiming durable retirement; supported-sync platforms retire the cleanup record
as before. The only exception
is a confirmed pre-publication marker over a readable legacy state (its header
is not `UNKOST25`) or an absent state with a matching identity, where only the
marker entry is removed without any directory sync and without touching
sidecars or the legacy state; for an absent state this happens only when no
`.thumb` or `.meta` sidecar remains, otherwise the marker is kept. An
untrusted marker is removed only over a readable legacy state; an absent,
current-format or unreadable state keeps the marker. For a trusted well-formed marker, an I/O-unreadable state
header is an error and keeps the marker for a later retry, while a short or
truncated state header (an interrupted ordinary save) returns `Ok(false)` and
retains the marker and sidecars so a subsequent save can repair the state and
later reconciliation can retry. A malformed marker (older eight-byte markers,
short markers or any other incomplete content) never deletes sidecars: with a
readable legacy or absent state header the marker is discarded while sidecars
stay (through the tombstone retirement); an incomplete marker over a
current-format `UNKOST25` state is always ignored (`Ok(false)`) with the marker
and sidecars left untouched, regardless of whether any backup-looking sibling
name exists, so ordinary saves and shutdown still proceed and no marker
retirement is attempted from a name-only backup check; an unreadable state
header keeps the marker. When reconciliation finds neither a marker nor a tombstone it
returns without opening or syncing the slot directory, so ordinary saves and
renames work in write+execute-only directories with no pending cleanup
history. If a directory sync during tombstone retirement fails with a
non-permission error, reconciliation leaves or restores the tombstone and
returns an error, so a later reconciliation retries retirement and the next
save/rename is refused rather than allowing fresh sidecars to be written under
a restored marker. A permission failure opening a Unix save directory for
synchronization, or a permission or read-only filesystem failure removing or
creating cleanup directory entries (sidecars, markers, tombstones or pending
records), is the exception: reconciliation converts it to `Ok(false)`, so a
retained tombstone or cleanup record does not block a subsequent save or
rename. While a
trusted well-formed marker's recorded header magic matches the live state's
readable header under the same canonical basename identity (or the state header
or body cannot be read under that identity),
`SlotStore::info`, `read_meta` and `Player::thumbnail` hide a legacy sidecar only
while the current file still matches the marker-recorded legacy fingerprint and
length and its recorded modification time is not strictly later than the
marker's; a successor-authored sidecar that differs, whose recorded modification
time is strictly later than the marker's (even when its bytes happen to equal
the legacy fingerprint), or a state with a different magic or identity is shown
instead. A successor-authored sidecar with bytes equal to the legacy fingerprint
and the same recorded modification time as the marker is still treated as
legacy and hidden (including on Windows, where a published marker may remain),
and becomes visible only when its recorded modification time is strictly later.
Visibility checks the live state header magic without
comparing the full state fingerprint, so a successor checkpoint with the same
magic but a different state fingerprint may still leave marker-matching legacy
sidecars hidden until reconciliation removes them or the successor changes
them or writes new sidecars; a matching legacy sidecar left under a changed
state generation is removed when reconciliation retires the marker.
`Player` save, named save, rename and shutdown
reconcile a pending marker under the held writer lock before writing any state
or sidecar; a reconciliation failure refuses the operation with the diagnostic
instead of writing fresh files that the marker would later delete. On
success it reports the backup location on stderr; other slots are
untouched. If the active slot is unreadable, not writable, foreign or
current-format, or lock, backup, backup sync or I/O publish fails, no existing
file is overwritten: the prior legacy state stays live with its sidecars. If
the sidecar identity check fails because another writer replaced the state and
its sidecars before publish, publication aborts with the successor files live
and the legacy files preserved in the exclusive backup (as below).
Publication requires the live state's captured
identity unchanged since capture: on Unix device, inode, length, mtime, owner,
group, mode and metadata change time; on non-Unix platforms the captured bytes,
length and mtime, plus on Windows the captured owner SID and DACL snapshot
(including the protected-DACL flag and null-DACL state). A Windows owner SID or
DACL that cannot be read or parsed refuses recovery rather than skipping the
check. This operation's own hard-link backup bumps the source
inode's metadata change time; that ctime bump is accounted for by re-verifying
every other captured field (including Linux access ACL or macOS extended ACL
bytes) before adopting only the ctime change. If publication returns `Occupied`
because another writer replaced or removed the active state, or an external
permission, ACL, ownership or Windows owner SID/DACL change altered that
identity before publication, the current path is preserved (possibly that
successor or absence), the legacy state is preserved in its exclusive backup
rather than guaranteed live, the staged checkpoint temp and its staging
directory are removed, and the backup location is reported. An exclusive backup
group remains intact for failures after the group was created; a failure while
creating the backup group attempts best-effort removal of any partial group
(see the exclusive backup step above), but cleanup ignores removal errors, so
a partial group can remain. A failed operation does not report a leftover
group as a completed backup. If sidecar removal fails, the marker is kept for the
next-start reconciliation; if sidecar removal fails or a sidecar changed after a
successful publish, the published checkpoint stays saved and the backup is
preserved; the result reports the diagnostic with the backup location instead
of claiming the state is unsaved. A failed post-publish directory sync likewise
reports the diagnostic, keeps the replaced checkpoint, sidecars, marker and
preserved backup, and counts as recovered so shutdown does not also report the
state as not auto-saved. A failed replacement
load leaves the running game intact. Rolling back an exit checkpoint created
by this fallback requires moving the current
`UNKOST25` slot file aside and restoring the `.state.legacy` (or
`.state.legacy.N`) backup and matching `.thumb.legacy`/`.meta.legacy`
sidecars to their original names. Before restoring the legacy state, also move
aside any current `.thumb` or `.meta` sidecar that has no matching legacy
backup (for example one written by a later save), so stale later sidecars are
not shown or mixed with the restored legacy state; for very long state basenames, backup and
staging-directory names use a bounded hashed
`.unko-<hash>.legacy`/`.unko-<hash>.tmpdir` form in the same directory while
keeping the `.legacy`/`.tmpdir` markers (the staged checkpoint temp inside the
staging directory is named `tmp`).
The hash is 64-bit FNV-1a (offset basis `0xcbf29ce484222325`, prime
`0x100000001b3`, each byte XOR then multiplied modulo 2^64) over the full
candidate basename including the suffix, encoded as exactly 16 lowercase hex
digits: `.unko-<16-hex>` followed by `.legacy` or `.legacy.N` for backups
(and `.tmpdir`/`.tmpdir.N` for staging directories). Bytes are the raw filesystem basename
bytes on Unix and the lossy UTF-8 basename on non-Unix platforms. Each hashed
backup hashes its own source file's basename plus the suffix: for example the
state backup candidate basename is `<state basename>.legacy[.N]`, while the
thumbnail and metadata backups hash `<thumb basename>.legacy[.N]` and
`<meta basename>.legacy[.N]`, so the three hashes differ even though the
suffix group matches. To find and roll back a matching group, take the
`.legacy` or `.legacy.N` suffix from the reported state backup path (or
choose a suffix attempt), then assess each sidecar candidate basename
independently with the implementation's 255-byte encoded-name test: encode the
full candidate basename (including the suffix) as raw filesystem bytes on Unix
or as lossy UTF-8 bytes on non-Unix platforms, and use the plain
`<sidecar basename>.legacy[.N]` name only when that encoded candidate is at
most 255 bytes; otherwise use the hashed `.unko-<hash>.legacy[.N]` name
computed from that sidecar's own candidate basename with the same suffix (or
list `.unko-<hash>.legacy[.N]` entries and match the computed hashes). This
eligibility test is the implementation's own encoded name length, not the
filesystem's component limit, and it applies separately to each sidecar
candidate. Thumbnail and metadata backups can use different naming forms
(plain for one sidecar, hashed for another) depending on each basename's
encoded length; the success message reports only the state backup
path, so derive the sidecar backups this way.
Rolling back to a copied legacy slot
otherwise requires moving the current `UNKOST25` slot file aside (preserve
it) before placing that legacy slot back at the live
`<rom>.<core>.slotN.state` path, and doing the same for any current
`.thumb` or `.meta` sidecar that has no matching legacy copy (for example
one written by a later save) so stale sidecars are not mixed with the restored
state. Before opening the game with a copied legacy slot, also copy its legacy
`.thumb` and `.meta` sidecars (or identify their matching legacy backups)
alongside the legacy state, and restore those legacy sidecars with the legacy
state during rollback; there is no automatic backup outside the exit fallback
and the takeover only removes sidecars it took over with a live legacy state. When hard links are unavailable and a fallback backup was made
as an owner-only copy, moving that backup back to the live name does not restore
collaborator group or other access; the backup owner (or another authorized
operator) must restore the effective group/mode/ACL permissions and verify a
compatible build can load the restored slot (the current build reads
`UNKOST24`; `UNKOST22`/`UNKOST23` need an older build). For
FDS games the slot checkpoint's fingerprint depends on the FDS disk image
content loaded at the start of the session that created the checkpoint,
together with the same FDS BIOS. The current build normalizes a headerless
input to the canonical (header-normalized) image before computing that
fingerprint, so restoring the original headerless image works for checkpoints
created by the current build: startup normalizes it to the same identity. Keep
that session-start disk image alongside the slot; because the Player loads the
save-directory `<stem>.fds` image, keeping the session-start copy beside the
slot is not enough. Before opening the game, move
the current save-directory `<stem>.fds` image aside and restore the preserved
session-start image to that live path; otherwise the save-directory image may
contain later flushed contents and fail the checkpoint's recorded fingerprint.
Do not preserve an image captured at checkpoint creation or after shutdown: a
failed Stop can flush modified disk contents, and the checkpoint fingerprint is
from the session load, so a later image may not match the checkpoint's recorded
disk fingerprint. If the
original disk image is unavailable the checkpoint may not load, so rollback
also requires that same disk image and FDS BIOS. Checkpoints created by older
builds from a headerless image recorded the unnormalized raw-input fingerprint.
That recovery path applies to `UNKOST24` checkpoints, the previous state format
the current build still reads: for those, the current build also accepts the
legacy raw-input fingerprint for the loaded FDS image, so restoring the
original headerless image together with the same FDS BIOS lets them load.
`UNKOST23` and earlier checkpoints are rejected before fingerprint validation
and still need a compatible older build. New checkpoints record the canonical
fingerprint; a genuinely different disk image or BIOS still fails with a
"belongs to a different ROM" error. `flush_persistent` writes the `.fds` disk image on every flush whenever the
supplied image is nonempty, whether or not its contents changed (a plain file
write, best-effort on the shared disk). Exit legacy active-slot
eviction is refused entirely for FDS sessions: the checkpoint's validity
depends on the shared disk image, which another session can legitimately
change after this session flushes or publishes, so no checkpoint that
displaced a legacy live slot could be guaranteed independently loadable. The
refusal leaves the legacy state, sidecars, backups, temp files and staging
directories untouched
and reports that the legacy state was kept because the FDS checkpoint depends
on the shared disk image. Consequence for a full slot set with an active
`UNKOST24` FDS checkpoint: exit auto-checkpoint is refused (no empty slot is
available and legacy eviction is refused), so the player must move a slot
aside (preserve or remove one slot's files) and verify a manual save before
exiting; an independent `flush_persistent` disk-image write is not a
checkpoint substitute because the shared disk image can be invalidated by
another session and no automatic disk-image backup is kept with the
checkpoint. Normal same-format saves and empty-slot saves are
unaffected. Input movies whose embedded NES start state is `UNKOST24` are
still playable because the core reads that format; movies with an older
embedded state (`UNKOST22`/`UNKOST23` or earlier) remain refused and require
a compatible older build. Restoring a `.state.legacy` slot backup also needs
a build that reads its format: `UNKOST24` backups are readable by the current
build, while `UNKOST22`/`UNKOST23` backups require a compatible older build.
GGRS sessions need both peers on matching builds.
