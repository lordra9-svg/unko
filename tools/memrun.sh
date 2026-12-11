#!/usr/bin/env bash
# memrun - run a memory-heavy command under a cgroup v2 memory ceiling.
#
# Every cargo build/test/clippy, semgrep and mutants run in an agent session
# should go through this wrapper so a runaway build cannot push the host into
# swap. See "Build and check" in AGENTS.md.
#
#   UNKO_MEM_MAX          memory ceiling (default 4G), any systemd size unit
#   UNKO_MUTANTS_MEM_MAX  ceiling for `cargo mutants` when UNKO_MEM_MAX is
#                         unset (default 4G).
#   UNKO_MEMRUN_PROPS     extra systemd properties for the scope, as a
#                         whitespace-separated word list, e.g.
#                         "-p OOMPolicy=continue". Unset by default: a build or
#                         test run should stop when the kernel OOM-kills a
#                         process in it. Mutation runs set OOMPolicy=continue
#                         so one runaway mutant does not end the whole run.
#   UNKO_SWAP_MAX         swap ceiling (default 1G)
#
# Falls back to running the command directly, with a warning, when systemd-run
# or a delegated user scope is unavailable, so the wrapper never blocks work on
# a machine without cgroup delegation.

set -u

warn() {
  printf 'memrun: %s\n' "$*" >&2
}

if [ "$#" -eq 0 ]; then
  printf 'usage: %s COMMAND [ARG...]\n' "$0" >&2
  exit 2
fi

# Safe defaults for the workloads this wraps. A caller-provided value wins.
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export RUST_TEST_THREADS="${RUST_TEST_THREADS:-2}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"

# A mutation run is expected to contain a mutant that allocates without
# bound; give it its own ceiling so a runaway is killed early without loosening
# the ceiling the build and test gates rely on. An explicit UNKO_MEM_MAX still
# wins, for a deliberate heavier run.
mem_max_var=UNKO_MEM_MAX
if [ -n "${UNKO_MEM_MAX:-}" ]; then
  mem_max=${UNKO_MEM_MAX}
elif [ "${1:-}" = "cargo" ] && [ "${2:-}" = "mutants" ]; then
  mem_max_var=UNKO_MUTANTS_MEM_MAX
  mem_max=${UNKO_MUTANTS_MEM_MAX:-4G}
else
  mem_max=4G
fi
swap_max=${UNKO_SWAP_MAX:-1G}

# Extra scope properties, e.g. "-p OOMPolicy=continue". Split as a word list so
# the caller can pass more than one; values must not contain whitespace.
extra_props=()
if [ -n "${UNKO_MEMRUN_PROPS:-}" ]; then
  read -r -a extra_props <<< "${UNKO_MEMRUN_PROPS}"
fi

run_limited() {
  systemd-run --user --quiet --collect --scope \
    -p "MemoryMax=$mem_max" -p "MemorySwapMax=$swap_max" \
    "${extra_props[@]}" -- "$@"
}

if ! command -v systemd-run >/dev/null 2>&1; then
  warn "systemd-run not found; running without a memory ceiling"
  exec "$@"
fi

if [ ! -r /sys/fs/cgroup/cgroup.controllers ] ||
  ! grep -qw memory /sys/fs/cgroup/cgroup.controllers; then
  warn "cgroup v2 memory controller unavailable; running without a memory ceiling"
  exec "$@"
fi

# A user scope can still fail when cgroups are not delegated to the user
# manager or there is no session bus. Probe with the real properties first:
# systemd-run execs the child, so afterwards its exit status is the child's and
# a scope-creation failure can no longer be told apart from a command failure.
if ! run_limited true >/dev/null 2>&1; then
  warn "cannot create a memory-limited user scope; running without a memory ceiling"
  exec "$@"
fi

run_limited "$@"
status=$?
case "$status" in
137 | 143)
  # A cap hit kills a process (137). For build and test scopes the default
  # OOMPolicy also stops the rest of the scope (143); mutation scopes set
  # OOMPolicy=continue so the run carries on. Say where to look either way.
  warn "command exited $status (killed); if it hit the memory ceiling, raise $mem_max_var (currently $mem_max); the scope records the reason in journalctl --user"
  ;;
esac
exit "$status"