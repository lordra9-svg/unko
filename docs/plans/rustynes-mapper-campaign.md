# RustyNES mapper campaign — survey and order (2026-12-08)

Status: **survey complete; no mapper implemented.** This document decides the
order of the RustyNES mapper work that follows PR #687 (mapper 224). It is a
campaign record in Unko, not a RustyNES design document; the per-PR changes land
in `refs/rustynes` (GPL-3.0-or-later), one mapper per branch.

## Why this exists

Unko's 2026-12-08 RustyNES accuracy pass records **337 `UnsupportedMapper`
errors** (`docs/accuracy-campaign.md`, "Error breakdown and mapper
priorities"). PR #687 adds mapper 224 (40 rows). The next eight mapper IDs
account for 115 rows; this survey covers the seven that PR #687 does not.

"Rows blocked" below is the number of ledger rows that fail because RustyNES
returns `UnsupportedMapper` for that ID. It is **not** a rendering-quality
claim: a mapper that loads can still be blank or wrong, and a row that clears
`UnsupportedMapper` is only "no longer an error", not "fixed".

| Mapper | Rows blocked | Source |
|---:|---:|---|
| 319 | 17 | `docs/accuracy-campaign.md` table |
| 59 | 13 | same |
| 196 | 12 | same |
| 108 | 11 | same |
| 558 | 10 | same |
| 216 | 6 | same |
| 199 | 6 | same |

224 (40 rows) is excluded: PR #687 covers it. The next group (222/27/168 at 6
rows each and 256/332/515/551/187 at 5 each) is noted at the end and is **not**
part of this campaign's first pass.

## Method and firewall

* Surveyed RustyNES `refs/rustynes` at `e4401b7` (main) on 2026-12-08; this
  document is committed on Unko's `docs/rustynes-mapper-campaign` branch from
  `main` `ee944139`.
* Fetched the raw NESdev wiki page for each ID on 2026-12-08 with
  `https://www.nesdev.org/wiki/<page>?action=raw` and saved it under
  `/var/home/Lordra/ai/refs/nesdev/mapper-<id>.wiki`. The exact page name is in
  the table (several IDs use `NES_2.0_Mapper_<id>`, and 59/27 need the
  zero-padded `INES_Mapper_059` / `INES_Mapper_027`).
* Read RustyNES's own `crates/rustynes-mappers` structure, module headers,
  `tier.rs`, `docs/mappers.md`, and the relevant test files to answer "is
  there partial support?".
* **No other emulator source and no HDL was opened.** The RustyNES
  `AGENTS.md` and `docs/agents/provenance-firewall.md` are binding: Mesen2,
  ares, FCEUX, puNES, Nestopia, higan, GeraNES, TriCNES, and any NES `rtl/`
  are black boxes. The NESdev wiki and RustyNES's own `ref-docs/`/docs are the
  only specification sources used here.
* **A `// Provenance:` file is not a template to copy.** RustyNES already
  contains regions derived from Mesen2 (for example
  `m176_bmc_fk23c.rs`, `mmc3_clones.rs`, `multicart_discrete.rs`,
  `m016_bandai_fcg.rs`). Those regions are disclosed, licensed, and audited,
  but a new mapper written by copying them would be a **new** derivation. The
  campaign writes each board from its NESdev page. If a PR does adapt a
  derived region, it must add the `// Provenance:` header, the
  `docs/originality-and-provenance.md` §1 row, and the `NOTICE` entry, and
  stop for maintainer approval before proceeding (RustyNES `AGENTS.md`,
  "If you derive, say so — and stop").
* Classification used in the table:
  * **documented** — a register map, banking, mirroring, and IRQ/audio where
    applicable, enough to implement without another emulator's source;
  * **stub** — a board name and a pointer to another page/board, with the
    board-specific behaviour missing;
  * **undocumented** — no usable register/banking description.

## The stub rule (why 224 is the template)

Mapper 224's page is 242 bytes: it names the Jncota KT-008 PCB and says the
chipset is the same as MINDKIDS (NES 2.0 mapper 268, submapper 1). That is a
**stub**, but it is implementable because `NES_2.0_Mapper_268` is a full
13 KiB specification. PR #687 follows the pointer; this survey uses the same
rule. A stub that points at a documented board is not a blocker. A stub that
points at another emulator's source (mapper 222) or at nothing (mapper 216) is.

## Survey table

| Mapper | Rows | Page / status | What the page actually specifies | Complexity and closest RustyNES board | Partial support today | Blocker / decision | Effort |
|---:|---:|---|---|---|---|---|---|
| **319** | 17 | [NES 2.0 Mapper 319](https://www.nesdev.org/wiki/NES_2.0_Mapper_319) — **documented** (small) | HP-898F / KD-7/9-E. Two 16 KiB switchable PRG windows (`$8000`, `$C000`), one 8 KiB CHR-ROM bank, H/V mirroring, NROM-128/256 mode. Registers at `$6004` (PRG bank + A14 mode + mirroring) and `$6000` (CHR bank); a `$5FF0` solder-pad bit (mask "probably `$F000`"). UNIF bank-order note for one dump. | Simple multicart; no IRQ, no audio. Closest structural board: **mapper 58** (`Multicart58`, address-decoded PRG/CHR/mirroring with NROM mode) or **mapper 231** (dual 16 KiB PRG + mirroring). `multicart_discrete.rs` is provenance-flagged, so use it for the shape, not the code. | None: no parse arm, no tier entry, no fixture (grep confirmed). | The `$5FF0` solder-pad bit and the CHR register's "Mask: `$6004`" line are the only ambiguities. Pick a default (0), pin it in a test, and record it as an assumption; do not invent a second pad value. No hard blocker. | New small module/arm; 1 PR, ~150–250 lines + tests. |
| **59** | 13 | [iNES Mapper 059](https://www.nesdev.org/wiki/INES_Mapper_059) — **documented** | BMC-T3H53 / BMC-D1038 multicart. One address latch at `$8000-$FFFF`: 8 KiB CHR bank, H/V mirroring, 16 KiB PRG bank, NROM-128/256 mode, jumper-read control, and a lock bit. Reads in the window return open bus plus the current jumper value. The Errata explains why some emulators put T3H53 at mapper 60. | Simple address-latch multicart; no IRQ/audio. Closest: **mapper 58** (`Multicart58`, same latch concept) or **mapper 231**. Again, `multicart_discrete.rs` is provenance-flagged. Do **not** reuse mapper 60: RustyNES's 60 is the reset-based 4-in-1, not T3H53. | None. | None on the spec. Implement the lock, the jumper read, and the NROM mode; the page is explicit. | New small module/arm; 1 PR, ~150–250 lines + tests. |
| **196** | 12 | [iNES Mapper 196](https://www.nesdev.org/wiki/INES_Mapper_196) — **documented** (heuristic for submapper 0) | MRCM MMC3 clone. The clone's CPU A0 input is wired to A1 or A2 instead of A0, so the even/odd register pairs move. Submapper 1: A0=A1, normal MMC3 PRG. 2: A0=A2, normal PRG. 3: A0=A1, mapper 189-style 32 KiB PRG. Submapper 0: unknown variant; the page gives a heuristic — the MMC3's A0 input is `(A1 OR A2 OR A3) AND NOT A0`; use normal PRG until `$6000-$7FFF` is written, then 189-style. | MMC3-derived with no audio; IRQ is the MMC3 A12 counter. Closest: **mapper 4** (`m004_mmc3.rs`, clean) plus **mapper 189**'s 32 KiB PRG latch. The existing 189 arm is in `mmc3_clones.rs` (provenance-flagged); write the 189 formula from the wiki rather than copying it. | MMC3 and 189 cores exist; no 196 arm, tier entry, or fixture. | Submapper 0 is a documented heuristic, not an exact board; iNES 1.0 has no submapper. Implement the heuristic for 0 and exact behaviour for 1–3. No hard blocker. | New wrapper/arm; 1 PR, ~200–300 lines + tests. |
| **108** | 11 | [iNES Mapper 108](https://www.nesdev.org/wiki/INES_Mapper_108) — **documented** (four submappers) | FDS-to-cartridge conversions, four PCBs. All: 8 KiB switchable PRG at `$6000-$7FFF`, last 32 KiB fixed at `$8000-$FFFF`, hard-wired mirroring. Sub 1 (DH-08): CHR-RAM, PRG register at `$F000-$FFFF`. Sub 2: CHR-ROM, `$E000-$FFFF` selects both PRG and 8 KiB CHR. Sub 3: like 1 but the PRG register answers the full `$8000-$FFFF` (Falsion, Meikyuu Jiin Dababa). Sub 4: like 2 but CHR only at `$8000-$FFFF`, PRG fixed to the last 8 KiB (Pro Wrestling). The page gives a heuristic for iNES 1.0. | Simple banking; no IRQ, no audio. Closest: **mapper 42** (`m042_fds_conv_bio_miracle.rs`, clean) — 8 KiB PRG at `$6000`, fixed last 32 KiB, CHR banking and a timer (108 does not need the timer) — or **mapper 50** (`m050_fds_conv_smb2j.rs`). | None. 42/50 exist; no 108 arm/tier/fixture. | No hard blocker. The page's heuristic is the only route for iNES 1.0; implement it from the prose, not by copying the wiki's code block verbatim. | New file; 1 PR, ~250–350 lines + tests (four submappers). |
| **558** | 10 | [NES 2.0 Mapper 558](https://www.nesdev.org/wiki/NES_2.0_Mapper_558) — **documented** | Yànchéng YC-03-09. 32 KiB switchable PRG at `$8000-$FFFF`, 8 KiB unbanked CHR-RAM, hard-wired mirroring, 8 KiB PRG-RAM at `$6000-$7FFF` (Waixing variant) or a 512-byte 93C66 serial EEPROM (Yànchéng variant). PRG low at `$5000` (A18-A15), high at `$5100` (A20-A19), mode at `$5300` (D0/D1 swap and A15/A16 force), Microwire at `$5200`/`$5500`. Reset `$00` boots 32 KiB bank #3. NES 2.0 PRG-NVRAM distinguishes WRAM from EEPROM. | Simple PRG banking, but the serial EEPROM is extra. Closest: **mapper 162** (`waixing.rs`, clean) for the `$5000`/`$5100`/`$5200`/`$5300` window and D0/D1 swap; **mapper 163** for boot-in-bank-3 and CHR-RAM; **mapper 178** for the mode/PRG layout. | None for 558; 162/163/178 exist. | Banking/boot/render are implementable from the page. The 93C66 command protocol is not on the page (the page gives only the interface), so **save** needs a public 93C66 datasheet model or a follow-up. No hard blocker for clearing `UnsupportedMapper`; do not claim save support until the EEPROM is modelled. | New file; 1 PR for banking (and a follow-up for the EEPROM); ~300–500 lines total. |
| **216** | 6 | [iNES Mapper 216](https://www.nesdev.org/wiki/INES_Mapper_216) — **undocumented / stub** | 248 bytes: names *Bonza*, *Videopoker Bonza*, *Magic Jewelry II* (RCM Group), and warns that some revisions need Dendy timings. **No banks, no registers, no pointer to a documented board.** | Unknown; no closest board. The Unko audit's write-address decode is not a public NESdev specification and must not be used as the source under this firewall. | None. | **Hard blocker: no public register map.** Implementing it would require reverse-engineering a ROM/die or reading another emulator's source. Do not attempt until NESdev documents the board. | Blocked; no estimate. |
| **199** | 6 | [iNES Mapper 199](https://www.nesdev.org/wiki/INES_Mapper_199) — **stub** (points at 176 / TxROM) | FS309: TNROM-compatible MMC3, 32 KiB battery PRG-RAM of which 12 KiB is at `$5000-$7FFF`, 8 KiB unbanked CHR-RAM, an MMC3 clone that supports more than 512 KiB PRG. The page also says some 199 images are duplicates of 176 (write `$02` to `$5FF3`). It does **not** give the FS309-specific extra-register map; Unko's audit records extra PRG/CHR bank registers, but that is not a NESdev specification. | MMC3-derived; no audio; MMC3 A12 IRQ. Closest: **mapper 176** (`m176_bmc_fk23c.rs`), which already models extended MMC3 and FS005 RAM configuration, and **mapper 4** (`m004_mmc3.rs`, clean). The 176 file is provenance-flagged; do not copy it. | 176 core exists (extended MMC3, FS005), no 199 arm/tier/fixture. | The MMC3 core and the 12 KiB RAM window are documented; the FS309-specific extra bank registers are not. Implement the documented subset (MMC3 + RAM window + unbanked CHR-RAM) and test it; if the games need the extra registers, stop and report the gap. Do not infer the missing decode from another emulator. | New module/arm; 1 PR for the documented subset, ~200–400 lines; extra-register follow-up only with a public source or a dump. |

### What the pages say, in one line each

* **319** — two 16 KiB PRG windows, 8 KiB CHR, mirroring, NROM-128/256; very
  small.
* **59** — one address latch with PRG/CHR/mirroring/NROM, lock, and jumper
  read; very small.
* **196** — MMC3 clone with A0 rewired; four submappers; 189-style PRG for the
  variants that need it.
* **108** — four FDS-conversion boards; 8 KiB PRG at `$6000`, fixed last
  32 KiB, CHR-RAM or CHR-ROM; no timer.
* **558** — Waixing/Yànchéng 32 KiB PRG banking with D0/D1 swap; WRAM or
  93C66 EEPROM save.
* **216** — no specification.
* **199** — FS309 MMC3 + 12 KiB RAM window; the extra registers are missing
  from the page.

**Proximity verdict.** 108 and 558 are genuinely cheap: `m042_fds_conv_bio_miracle.rs` and
`waixing.rs` are clean files whose banking skeletons match. 319, 59, 196 and
199 are only structurally close: their nearest files (`multicart_discrete.rs`,
`mmc3_clones.rs`, `m176_bmc_fk23c.rs`) carry `// Provenance:` headers, so the
new code must be written from the page. That costs design time but not a new
framework. 216 has no neighbour at all.

## Recommended implementation order

Order by **rows cleared per unit of risk**, not by raw row count alone. The
first four are documented and small; 319/59/196 have close structural
neighbours, but those modules carry provenance headers, so use them for shape,
not code; 108's neighbour is clean. 558 and 199 carry an explicit
follow-up/uncertainty; 216 is blocked.

1. **319 — 17 rows, lowest risk.** The largest group in the campaign and the
   smallest board: two registers, no IRQ, no audio, no save. The only
   ambiguities (the `$5FF0` pad and a likely `$6004` typo) are pinned by a
   synthetic fixture. This is the best first PR after 224.
2. **59 — 13 rows, low risk.** Fully explicit address latch. The lock and
   jumper read are the only unusual pieces; both are testable with synthetic
   reads/writes. It is a natural second PR because it shares the multicart
   shape with 319 without sharing code.
3. **196 — 12 rows, low–medium risk.** The MMC3 core is already clean and
   tested; the work is the A0 remap and the 189-style PRG latch. Do this before
   108 because it reuses the most mature core and the page gives exact
   submappers 1–3. The submapper-0 heuristic is the only soft spot.
4. **108 — 11 rows, low–medium risk.** Four small variants, but each is a
   register-window change on the same 8 KiB-at-`$6000` skeleton. The page's
   heuristic resolves iNES 1.0. This is the last "safe" PR before the two with
   caveats.
5. **558 — 10 rows, medium risk.** The banking is a close variant of the
   clean `waixing.rs` boards and should boot/render, but the Yànchéng save is a
   93C66 EEPROM that RustyNES does not model. Split it: banking first, EEPROM
   second. Doing it after the four safe boards keeps the campaign from
   stalling on a serial protocol.
6. **199 — 6 rows, medium risk / documentation gap.** The MMC3+RAM subset is
   small and the 176 core is close (but provenance-flagged), and the page does
   not document the FS309 extra registers. Attempt the documented subset only after the safe wins;
   stop and report if the games need the missing decode. Its 6 rows are worth
   less than 558's 10, and its risk is higher.
7. **216 — 6 rows, blocked.** No public register map. Do not attempt. If NESdev
   publishes a page, move it to the front of the queue (6 rows, probably
   small); until then it is a documentation task, not an emulator task.

The order is a recommendation, not a gate. If 196's A0 remap turns out to
require a change to the shared MMC3 core, split that shared change out and
re-evaluate 108 vs 196; do not let a shared-core refactor ride in a mapper PR.

## Mappers that should not be attempted (and why)

* **216 — do not attempt.** The NESdev page is a 248-byte stub with game names
  and a Dendy-timing note. There is no register map, no banking description,
  and no pointer to a documented board. The only way to implement it today is
  to reverse-engineer a ROM/die or read another emulator's source; both are
  outside this campaign. Leave the 6 rows as `UnsupportedMapper` and record
  the blocker.
* **222 — do not attempt.** The page says, in full, "No better information than
  FCEUX's source is currently available." FCEUX is a black box under the
  firewall. The 6 rows stay blocked until a public NESdev analysis exists.
  This is the clearest firewall refusal in the group.
* **27 — do not attempt yet.** The page is explicitly uncertain: it calls the
  mapper a "believed" VRC4 variant, lists questions it cannot answer, and then
  records that FCEUX later reallocated the number to a different "Mi Hun Che"
  board. There are two contradictory specifications on one page. Implementing
  either would be guessing; 6 rows is not worth a wrong board.
* **256 — defer, not refuse.** The page is documented, but it is a VTxx OneBus
  family with native and MMC3-compatible registers, address/opcode scrambling,
  and a submapper table. It is a multi-PR project for 5 rows. Do it after the
  main seven only if a maintainer wants the VTxx family.
* **515 — defer.** Documented, but it adds a YM2413 clone (K-663A), a
  microphone ADC, and an expansion-cartridge select for 5 rows. Expansion
  audio is a separate feature gate and a separate test problem; not a first-pass
  mapper.
* **168 — defer.** Documented, but the software is a RacerMate exercise-bike
  title; the board adds a 1024-cycle IRQ, battery-backed CHR-RAM protection,
  and jumper variants. It is implementable, but 6 rows and a hardware
  dependency make it a poor early PR.
* **332 / 551 / 187 — second wave.** They are documented and relatively
  small (332 is a multicart with "probably" masks; 551 is a mapper-178
  variant; 187 is MMC3 + an NROM override, close to 121/123). They are better
  candidates than 216/222/27 once the main seven are done, but they are not in
  this campaign's first pass.

## Per-PR checklist (the campaign's definition of done)

One mapper per branch and PR. Branch name `feat/mapper-<id>-<board>`; work in
a worktree from `main`; never commit to `main`; do not push, merge, or
deploy from the agent session.

### 1. Source and provenance

- [ ] The module's `//!` docs cite the exact NESdev page URL and the board
      name. If the page is a stub, cite the target page (for example 176 /
      `TxROM` for 199, `NES_2.0_Mapper_268` for 224) and say which part is
      board-specific.
- [ ] No Mesen/ares/FCEUX/puNES/Nestopia/HDL source was opened. If the only
      spec is another emulator's source (222), stop.
- [ ] No code was copied from a `// Provenance:` region. If the new work does
      adapt one, add the header, the `docs/originality-and-provenance.md` §1
      row, and the `NOTICE` entry, and stop for maintainer approval.
- [ ] Run the standing audit:
      `cargo test -p rustynes-test-harness --test provenance_record_audit`.
      The command `grep -rln "^// Provenance:" crates` is the authority for
      the list; do not trust a remembered count.

### 2. Code

- [ ] New module `crates/rustynes-mappers/src/m<id>_<board>.rs`, or an arm in
      an existing module only when the board is a true variant. Prefer a new
      clean file over editing a provenance-flagged file.
- [ ] Implement the `Mapper` surface the board needs:
      `cpu_read`/`cpu_write`, `ppu_read`/`ppu_write`,
      `save_state`/`load_state`, `sram`/`sram_mut`,
      `cpu_read_unmapped`/`cpu_read_driven_mask` where relevant,
      `debug_prg_rom_mut`/`debug_chr_rom_mut` for plain ROM buffers,
      `chr_reads_are_pure` when a CHR read mutates state, `reset` when the
      board has a reset action, and the IRQ hooks when the board has an IRQ.
- [ ] Power-on state is written down. If the page is silent (for example the
      exact 319 solder-pad value), choose a default, pin it in a test, and
      mark the assumption in the module docs and `docs/mappers.md`.
- [ ] Every bank select is masked or wrapped (`% count`, `get`, or a safe
      slice). A register write must not be able to panic.
- [ ] Bus conflicts only where the page says they exist. Do not add them
      speculatively.
- [ ] Hard-wired mirroring vs register-controlled is modelled correctly,
      including `has_hardwired_mirroring` for the per-game database.
- [ ] IRQ timing follows the page and the existing core's mechanism (A12
      filter for MMC3-like boards, `notify_cpu_cycle` for M2 counters). If the
      page is ambiguous, stop rather than invent a timing.
- [ ] Audio is implemented only if the page documents it; otherwise do not
      add a silent mixer stub that pretends to be audio.
- [ ] `save_state` carries the board's RAM/EEPROM in a versioned blob, with
      exact-length validation and no older-version reader (ADR 0042).
- [ ] `sram()` exposes the battery-backed memory the host persists. A board
      with no `$6000` RAM must report open bus there; a board with registers
      in the window must override `cpu_read_unmapped` as needed.

### 3. Tests (synthetic fixtures, no copyrighted ROMs)

- [ ] **Register decode:** every register address/mask, each bank field,
      mirroring bits, mode bits, ignored writes, lock bits, jumper reads, and
      power-on values.
- [ ] **Bank mapping:** each PRG/CHR window at power-on and after a write;
      NROM-128/256 modes; fixed banks; out-of-range values wrap.
- [ ] **Save state:** round-trip and wrong-length rejection; the RAM/EEPROM
      survives a snapshot when the board has one.
- [ ] **IRQ** (if any): latch/reload/enable/ack and the documented clock
      (A12 or CPU cycle).
- [ ] **Audio** (if any): register writes and a non-silent mix, behind the
      project's `mapper-audio` feature.
- [ ] **Integration sweeps:** add the board to the relevant
      `crates/rustynes-mappers/tests/` sweep only when its behaviour is known:
      `battery_sram_exposed`, `chr_ram_read_back`, `documented_wram`,
      `prg_ram_window_open_bus`, `hardwired_mirroring`. Do not weaken a
      sweep to make a board pass; add a board-specific test instead.
- [ ] **Synthetic fixture:** build a minimal iNES/NES 2.0 image in the test
      (or use `Cartridge::synthetic` plus a header builder), with PRG/CHR
      banks filled by index so a bank swap is visible. No ROM file is added to
      the repository.
- [ ] **Local dump (optional, D23):** if a cleanly booting local dump is
      available, add an `external_extended` boot test and a
      `docs/compatibility.md` D23 row (title, header-excluded SHA-256, frames,
      committed screenshot). The ROM stays in the gitignored
      `tests/roms/external/`; do not commit it.

### 4. Documentation and tier

- [ ] Add the `docs/mappers.md` coverage-matrix row: mapper, submapper,
      board, tier, IRQ, games/notes, and every unstated assumption.
- [ ] Add the `CHANGELOG.md` `[Unreleased]` entry under `### Added` (or
      `### Fixed` for a correction), naming the mapper and board.
- [ ] Update `docs/STATUS.md`'s mapper matrix/count if it tracks families.
- [ ] **Tier classification.** Default to `BestEffort` for a board whose only
      evidence is a synthetic fixture and a page; promote to `Curated` only
      with a D23 record (a local dump that boots to a correct picture), and
      never to `Core` without an accuracy/oracle gate.
- [ ] If `BestEffort`, add the ID to `BEST_EFFORT_IDS` in
      `crates/rustynes-mappers/src/tier.rs` and update the comment's count.
      Current length: **27** (25 NES 2.0/high-ID + 194 + 230). Adding one
      makes 28; adding all seven would make 34, but 216/199 may not land.
      If `Curated`, add it to `CURATED_IDS` instead. The tests
      `all_best_effort_ids_classify_as_best_effort` and
      `tiers_are_pairwise_disjoint` must pass.
- [ ] If the mapper changes a documented count in `docs/mappers.md` or
      `docs/STATUS.md`, update the prose in the same PR. Do not leave a
      "27" that is now 28.

### 5. Gates

Run the strongest checks that run on this machine; say which were skipped and
why. CI is the full gate, not the local subset.

- [ ] `cargo fmt --all --check`
- [ ] `cargo test -p rustynes-mappers`
- [ ] `cargo clippy -p rustynes-mappers --all-targets -- -D warnings`
- [ ] `cargo test --workspace --exclude rustynes-frontend` — this is the
      campaign's local workspace gate because `libudev` blocks the frontend
      on this host. If the frontend builds, run the full workspace instead.
- [ ] `cargo clippy --workspace --exclude rustynes-frontend --all-targets -- -D warnings`
      (same reason; CI runs the full clippy, including the frontend and its
      feature combinations).
- [ ] `cargo test -p rustynes-test-harness --test provenance_record_audit`
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` if the
      host can build the docs; otherwise record it as not run.
- [ ] `cargo build --release --workspace` (or `cargo check --workspace` if
      the release build is impractical on this host; CI is the authority).
- [ ] CI is the full gate. A local green subset is not "all tests pass".

### 6. PR description

- [ ] State the mapper, board, NESdev page, rows blocked, tier, and what is
      modelled vs deferred (for example 558's EEPROM, 199's extra registers,
      196's submapper-0 heuristic).
- [ ] List every command actually run with its result. Do not claim a pass for
      a command that was skipped or for a workspace gate that excluded the
      frontend.
- [ ] Name any assumption the page did not state and the test that pins it.
- [ ] No "production-ready" or "license-clean" self-certification. Surface
      provenance for human review.

## Effort estimates (new file vs small arm)

| Mapper | Shape | Estimated size | Risk | Rows |
|---:|---|---|---|---:|
| 319 | new small module (or arm in a clean multicart module) | ~150–250 lines + tests | Low | 17 |
| 59 | new small module | ~150–250 lines + tests | Low | 13 |
| 196 | new wrapper/arm around `Mmc3` + a 189-style latch | ~200–300 lines + tests | Low–medium | 12 |
| 108 | new file, four submappers | ~250–350 lines + tests | Low–medium | 11 |
| 558 | new file; banking first, 93C66 EEPROM follow-up | ~300–500 lines total | Medium | 10 |
| 199 | new module/arm for the documented MMC3+RAM subset | ~200–400 lines; extra-register follow-up | Medium | 6 |
| 216 | blocked | — | — | 6 |

These are estimates, not commitments. The line counts include unit tests in the
module; they exclude the integration-test and docs edits, which are small but
mandatory.

## Secondary watchlist (not in the first pass)

| Mapper | Rows | Page status | One-line assessment |
|---:|---:|---|---|
| 222 | 6 | **stub, points at FCEUX source** | Firewall refusal. Do not attempt until NESdev has an independent analysis. |
| 27 | 6 | **uncertain / contradictory** | VRC4 "believed", then reallocated to a different Mi-Hun-Che board. Do not guess. |
| 168 | 6 | documented | Racermate bike board; IRQ + CHR-RAM protection + battery. Defer. |
| 256 | 5 | documented | VTxx OneBus with opcode scrambling and submappers. Multi-PR; defer. |
| 332 | 5 | documented ("probably" masks) | Simple Super 40/500-in-1 multicart; second wave. |
| 515 | 5 | documented | Family Noraebang: UNROM banking + YM2413 + mic ADC; defer. |
| 551 | 5 | documented | Mapper-178 variant; second wave. |
| 187 | 5 | documented | MMC3 + NROM override; close to 121/123; second wave. |

## Decision log

* **2026-12-08 — 224 is the template, not the exception.** A 242-byte stub that
  points at a 13 KiB documented board is implementable. The same rule is used
  here for 199 (points at 176/TxROM), and it is **not** used for 216 (points at
  nothing) or 222 (points at FCEUX source).
* **2026-12-08 — do not let a provenance-flagged file make a board look
  cheap.** 176, 189 and the multicart module are close in shape, but their
  regions are Mesen2-derived. The campaign writes from the NESdev page; the
  "closest board" column is a design hint, not a source to copy.
* **2026-12-08 — 558's EEPROM is a follow-up, not a reason to leave the 10
  rows blocked.** Banking/boot/render can land first; save support is a
  separate, honest claim.
* **2026-12-08 — 199 is attempted after 558.** Its 6 rows are fewer and its
  page has a real documentation gap; the safe 10 rows come first.
* **2026-12-08 — 216 is not attempted.** The campaign records the blocker
  rather than guessing a register map from another emulator.

## Appendix: fetched pages

Raw wikitext saved on 2026-12-08 under
`/var/home/Lordra/ai/refs/nesdev/`:

```
mapper-319.wiki   NES_2.0_Mapper_319
mapper-59.wiki    INES_Mapper_059
mapper-196.wiki   INES_Mapper_196
mapper-108.wiki   INES_Mapper_108   (page title: NES 2.0 Mapper 108)
mapper-558.wiki   NES_2.0_Mapper_558
mapper-216.wiki   INES_Mapper_216
mapper-199.wiki   INES_Mapper_199
mapper-224.wiki   INES_Mapper_224   (stub; target NES_2.0_Mapper_268)
mapper-268.wiki   NES_2.0_Mapper_268
mapper-222.wiki   INES_Mapper_222
mapper-27.wiki    INES_Mapper_027
mapper-168.wiki   INES_Mapper_168
mapper-256.wiki   NES_2.0_Mapper_256
mapper-332.wiki   NES_2.0_Mapper_332
mapper-515.wiki   NES_2.0_Mapper_515
mapper-551.wiki   NES_2.0_Mapper_551
mapper-187.wiki   INES_Mapper_187
```

The wiki content is reference material only; see the NESdev wiki's copyright
page before redistributing it. Nothing here is committed to the Unko repository
except this document.
