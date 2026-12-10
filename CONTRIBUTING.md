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
