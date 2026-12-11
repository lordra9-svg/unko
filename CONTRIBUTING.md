# Contributing

Thanks for taking a look at Unko. The project is MIT-licensed and aims to be
a clean, multi-system emulator shell with a reference-parity NES core.

## Ground rules

- **No ROMs, BIOS images, or copyrighted firmware** may be committed. Tests
  that need public test ROMs look under `test-roms/` and skip when it is
  absent.
- **No GPL source** (MesenCE, RustyNES, Mednafen, Dolphin, gopher64) may be copied,
  translated, vendored or linked. They are behaviour oracles only.
- ares (ISC) may be adapted with attribution. Record every such adaptation in
  `crates/unko-nes/PROVENANCE.md` and keep the ares notice in
  `NOTICE` / `licenses/ares-LICENSE.txt`.
- Keep the accuracy claims honest. Do not raise the accuracy badge, and do not
  remove a divergence from `docs/accuracy-divergences.md`, without a passing
  test or a hardware capture.

## Build and check

```sh
cargo build --release
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Every cargo build/test/clippy, semgrep and mutants run in an agent session
goes through `tools/memrun.sh`, which caps it in a cgroup v2 scope (see
AGENTS.md, "Memory limits").

`cargo test` and the AccuracyCoin example skip cleanly when `test-roms/` is not
present.

## Markdown style

Documentation is linted with
[markdownlint-cli](https://github.com/igorshubovych/markdownlint-cli) 0.50.1.
CI installs exactly that version, so use the same one locally:

```sh
npm install --global markdownlint-cli@0.50.1
```

Lint the files you touched, or the whole tree:

```sh
markdownlint --config .markdownlint.json docs/accuracy.md
markdownlint --config .markdownlint.json \
  $(find . -name '*.md' -not -path './target/*' -not -path './.git/*')
```

`.markdownlint.json` is markdownlint's default rule set, with line length
(MD013) off, duplicate headings checked only between siblings (MD024), and
tables pinned to the `| a | b |` style the corpus already uses (MD060). The
reason for each override is a comment in that file. `markdownlint --fix`
repairs most findings.

It cannot repair MD018 — a heading with no space after its `#` — and that is
what this gate is for: a re-wrapped paragraph can leave a line that starts with
`#3.` or `#11566`, which Markdown then reads as a broken heading. Nothing else
in CI looks at prose.

`.markdownlintignore` lists the documents that predate the gate. It is a
**ratchet**: it may only shrink. Fix one of those files, delete its line in the
same PR, and it is linted from then on. Do not add a file to it — a new document
is expected to pass as written. CI lints only the `.md` files a change touches
(see the "Markdown style (changed files)" step in
`.github/workflows/ci.yml`); the full-tree run above is the belt-and-braces
check.

## Local review

`xtask review` runs the deterministic half of a pull-request review over the
whole tree, the things a reviewer would otherwise ask for by hand. It prints
one line per tool and exits non-zero if any of them reports a finding:

```sh
cargo run -p xtask -- review          # everything
cargo run -p xtask -- review --fast   # skip semgrep and mutation testing
cargo run -p xtask -- review --mutants crates/unko-nes/src/clock.rs  # + mutation testing
```

Each tool runs on its own, so one missing binary does not hide the others. A
tool that is not installed is reported as `skipped (not installed)`; that is
not a pass, and CI installs every one of them, so a local skip means CI is
stricter than this run. The `Review stack` step of the `check` job in
`.github/workflows/ci.yml` runs exactly this command, with the tools installed
at the versions the configs were measured against.

| tool | what it covers | what it cannot see |
|---|---|---|
| `cargo fmt --check` | layout | whether the code is right |
| `clippy -D warnings` | suspicious Rust, wrong-by-default APIs | intent, and it stops at what a lint knows |
| `cargo-deny` | duplicate, banned, GPL or unknown-licence crates | a licence text that changed in a patch release |
| `cargo-audit --deny unmaintained` | RustSec advisories, including unmaintained crates | a vulnerability with no advisory yet |
| `markdownlint` | prose structure, broken headings, table style | whether the prose is true |
| `actionlint` | workflow YAML, expression syntax, shellcheck inside `run:` | whether the workflow does what the commit says |
| `typos` | misspellings in code, comments and docs | a wrong word that is spelled correctly |
| `shellcheck` | the capture scripts under `tools/` | quoting bugs that only show at runtime with real data |
| `semgrep` | the project rules in `.semgrep.yml` | anything outside those patterns |
| `ruff` | Python defects in `tools/` (see the config) | type errors; there is no type checker here |
| `cargo-mutants` | tests that pass with the code broken | behaviour that no test exercises at all |

None of this replaces reading the diff. The stack knows nothing about the
accuracy ledgers, the ares provenance rules, or whether a divergence note is
still true; those are the reviewer's job, and `AGENTS.md` says where.

### Configuration, and why it looks like this

Every config here was written after measuring the corpus, not before:

- `_typos.toml` holds the project vocabulary (console, mapper and chip
  mnemonics, board names, the emulators we compare against) plus a small
  exclude list for paths that are data rather than prose:
  `compatibility/*.json(l)` are keyed by game titles copied from the DATs, and
  `licenses/` must stay byte-identical to upstream. Both are counted in the
  file. Add a word only after the tool reports it.
- `ruff.toml` scopes ruff to `tools/`. The select list is the defect-shaped
  rule families; ruff's own defaults add 541 findings of style churn
  (percent-formatting, shebang bits, `open()` without `with`). The ignore list
  is the part of the defect families this corpus already trips, with the
  measured count next to each code. It is a backlog: delete a line when its
  count reaches zero, and put a measurement in before adding one.
- `.semgrep.yml` is a local rule file rather than a registry pack. `p/rust`
  has no ERROR or WARNING rules at all (only INFO audits for `temp_dir`,
  `env::args`, `unsafe` and `current_exe`, which this tree uses on purpose),
  and `p/python` at ERROR/WARNING reports 34 findings in `tools/`, all of them
  sha1/md5 for ROM hashes and subprocess calls with a path from argv. A rule
  set that is silent, or that has to be excluded everywhere, is not worth
  running, so the file holds four project rules instead: `dbg!`,
  `todo!`/`unimplemented!`, `shell=True`, and `eval`/`exec`. They are also
  offline and version-controlled, which a registry pack is not.

`.markdownlint.json` and `.markdownlintignore` are described under "Markdown
style" above; the ratchet rule there applies to the ignore lists in this
section too.

### Mutation testing

`--mutants` runs [cargo-mutants](https://mutants.rs) and reports the mutants
the tests did not kill. It is off by default and it refuses a crate name
unless `--all` is given, because it is slow: it rebuilds and re-tests once per
mutant. Measured on this tree, unko-nes has 30,755 mutants, and merely
enumerating them takes 44 seconds, so a whole-crate run is an overnight job
rather than a review step. Point it at the file you changed:

```sh
cargo run -p xtask -- review --fast --mutants crates/unko-nes/src/clock.rs
```

The refusal is the point: a flag that silently takes hours gets deleted by the
first person it inconveniences. `--all` is there for the deliberate run, not
for the default one.

It is worth the wait when the change is mostly test code. A test that asserts
nothing, or that only exercises the happy path, still passes when the code
under it is deliberately broken, which is the one defect no other check here
can see: clippy and the test suite are both green in that case.

## Accuracy workflow

1. Pick a failure from `docs/accuracy-divergences.md`.
2. Reproduce it with the isolated runner:

   ```sh
   cargo run -p unko-nes-dev --release --example accuracycoin -- \
     test-roms/AccuracyCoin.nes test-roms/AccuracyCoin.tsv --isolated --only 46A
   ```

3. Make the smallest change that fixes the sub-test. Prefer matching the
   documented behaviour over answer-key patching.
4. Re-run the isolated test, the nearby tests in the same suite, and the full
   battery:

   ```sh
   cargo run -p unko-nes-dev --release --example accuracycoin -- \
     test-roms/AccuracyCoin.nes test-roms/AccuracyCoin.tsv --isolated
   ```

5. Update `docs/accuracy-status.md` (dated log) and
   `docs/accuracy-divergences.md` (open list / recently closed).

## Pull requests

- One logical change per PR, with the test evidence in the description.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D
  warnings` and `cargo test --workspace` must pass.
- Call out any behaviour change that is not covered by a test ROM.
