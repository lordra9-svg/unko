#!/usr/bin/env bash
# memrun - run a memory-heavy command under a cgroup v2 memory ceiling.
#
# Every cargo build/test/clippy, semgrep and mutants run in an agent session
# should go through this wrapper so a runaway build cannot push the host into
# swap. See "Build and check" in AGENTS.md.
#
#   UNKO_MEM_MAX   memory ceiling (default 4G), any systemd size unit
#   UNKO_SWAP_MAX  swap ceiling (default 1G)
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

mem_max=${UNKO_MEM_MAX:-4G}
swap_max=${UNKO_SWAP_MAX:-1G}

run_limited() {
  systemd-run --user --quiet --collect --scope \
    -p "MemoryMax=$mem_max" -p "MemorySwapMax=$swap_max" -- "$@"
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
  # A cap hit kills a process (137) and, because the scope's OOMPolicy is
  # "stop", also terminates the rest of the scope (143). Say where to look.
  warn "command exited $status (killed); if it hit the memory ceiling, raise UNKO_MEM_MAX (currently $mem_max); the scope records the reason in journalctl --user"
  ;;
esac
exit "$status"