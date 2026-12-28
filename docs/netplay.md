# NetPlay

NetPlay lives in `unko-netplay` and depends on `unko-core` plus the GGRS
rollback library, so it works with any core that implements `Core` save
states.

## Engines

| Path | Rollback engine |
|---|---|
| Direct UDP | **GGRS** (`gschup/ggrs` 0.13, `ggrs::P2PSession`) |
| UDP hole punching | **GGRS** over a `NonBlockingSocket` adapter |
| `unko-relay` room | **GGRS** over a directed relay adapter |

`GgrsNetplay` implements `ggrs::Config` (`Input = u16`, `State = Vec<u8>`,
`Address = GgrsAddress::{Direct, Relay}`) and translates GGRS requests into
`Core` calls:

- `SaveGameState` serializes the core state and passes a 128-bit FNV-1a
  checksum to GGRS for desync detection.
- `LoadGameState` restores the requested state before GGRS resimulates.
- `AdvanceFrame` applies every player's input to its controller port and runs
  one core frame.

Both peers must run the same build and core state format because GGRS
checksums the raw serialized state; mixed formats (such as `UNKOST24` versus
`UNKOST25`) produce desync reports when desync detection is enabled
(`SessionConfig::hash_states`). `SessionConfig::default()` disables desync
detection (`hash_states: false`), while the desktop app enables it
(`hash_states: true`).

The app resets the core when a GGRS session starts and does not advance frames
until the handshake reaches `Running`, so both peers begin at frame 0 from the
same power-on state. GGRS handles input exchange, repeat-last prediction,
rollback scheduling, time synchronization and checksum comparison. The window
reports the active engine, frame, confirmed frame, rollbacks, predicted
port-frames, deepest rollback, ping/frames-behind and desync reports. GGRS cannot repair a desync:
the session pauses and must be restarted.

Relay sessions use the player slot as a stable member id (a 16-bit id on the
wire). The relay server prepends the sender's id to forwarded frames, and the
client adapter maps that id to `GgrsAddress::Relay(id)`, so GGRS needs no
public peer addresses. Hole punching maps the confirmed peer address to
`GgrsAddress::Direct(addr)`.

The legacy engine remains as a library fallback and for
`netplay_harness --engine legacy`:

- One instance owns one controller slot; 2-4 players are supported. Input
  messages carry the sender's player tag (`UNKOI2`), and each session keeps a
  per-peer history and merges the four-port frame every tick.
- Missing remote input is predicted with **last input** or **neutral**.
- A fixed **input delay** (0-16 frames) maps simulation frame `s` to input
  frame `s-delay` on every peer.
- Late inputs restore a saved state, truncate the newer states and resimulate.
- **Desync detection**: peers hash the pre-frame save state and exchange hashes
  for frames that fell out of the rollback buffer.
- **In-session repair**: on a mismatch the lowest-numbered player streams a
  save state in 1024-byte chunks (`StateChunk`, frame + length + FNV-1a
  checksum), sends the newest fully-known buffered state
  (`transfer_snapshot`), and the receiver reassembles it, loads it, discards
  its history (`RollbackSession::resync`), clears its wait state and
  acknowledges (`StateAck`). `StateChunk` carries raw state bytes with only
  an FNV-1a transfer checksum, so a snapshot that fails to load (for example
  from a different build or state format) leaves both peers unrepaired: the
  receiver reports the load error and stops waiting, while the player sender
  keeps retransmitting the snapshot until the session is restarted. In
  `netplay_harness --engine legacy` the receiver exits on a snapshot load
  failure and the sender stops waiting with `state transfer timed out` after
  30 seconds. Both legacy peers must
  therefore run the same build and state format for in-session repair. The
  desktop GGRS path does not use this repair protocol: it is pause-and-restart.

## Trust boundary

GGRS traffic is plaintext UDP. Relay rooms are password-protected: the first
successful `JOIN` pins a room to a proof derived from the room name and
password, and later joins with a different proof are rejected. A join with the
matching proof may also take over an existing member id from a different source
address, which lets a client that crashed or changed its source port reclaim its
slot. A room rejects only joins that would add a new id once it is full (16
members). This closes the old hole where anyone who knew the room name could
join or inject datagrams.
It is **not** a defence against an on-path observer or an active network
attacker: the proof crosses the wire in the clear and can be replayed, and the
DATA bodies are neither authenticated nor encrypted. Use netplay with trusted
peers or a private relay. Optional pre-shared-key authentication/AEAD is a
future transport layer, not part of the current session.

When UPnP-IGD is enabled, the app asks the router for a UDP mapping with a
1-hour lease and deletes it when the netplay session stops (Stop, punch
teardown) or the app exits. Deletion is best-effort: if the router ignores the
SOAP delete, the lease expires on its own, so the forwarded port is not left
open indefinitely.

## Transports

| Transport | Use |
|---|---|
| GGRS UDP socket | Direct UDP to one peer per player (LAN or forwarded port) |
| `HolePunchTransport` + adapter | Hole-punched direct UDP; exchange `PUNCH`/`PONG` and start only after bidirectional traffic |
| `RelayTransport` + adapter | Password-protected relay room (`unko-relay`), member ids = player slots |
| `UdpMesh` | Legacy direct/mesh transport used by the legacy engine and tests |
| UPnP-IGD | Ask the router to open the UDP port with a 1-hour lease and report the public endpoint; the mapping is deleted when the session stops or the app exits (best-effort, so the lease expires if the router ignores the delete) |
| STUN (RFC 5389) | Discover the external IP when UPnP is unavailable |
| Manual endpoint | User-supplied public `ip:port` |

The window is **Tools → NetPlay…**: role, players, slot, ports, peers, public
endpoint, UPnP/STUN detection, hole punch, relay server/room/password, prediction and
input delay. Direct UDP starts GGRS and resets the core; the console is paused
during a hole-punch handshake so both peers start from the same frame.

## Two-host harness

`crates/unko-nes-dev/src/bin/netplay_harness.rs` runs one side of a real UDP
session on the actual NES core. `--engine ggrs` validates any GGRS transport
(`mesh`, `punch`, `relay`) in lockstep mode (no prediction): it runs exactly
the requested frames, then compares the final save-state hash with an
independent local run of both deterministic input sequences. The GGRS library
also has loopback integration tests for rollback and lockstep sessions over
direct, punch and relay adapters using a `Core` test double. The harness builds
a synthetic NROM whose RAM accumulates both controller ports, runs a
deterministic input sequence and needs no commercial ROM.

```sh
cargo build --release -p unko-nes-dev --bin netplay_harness
cargo build --release -p unko-netplay --bin unko-relay

# Direct UDP with GGRS (replace the addresses with two hosts on the same LAN)
netplay_harness --role host --engine ggrs --bind 192.168.12.252:7901 \
    --peer 192.168.12.252:7902 --frames 240
netplay_harness --role join --engine ggrs --bind 192.168.12.252:7902 \
    --peer 192.168.12.252:7901 --frames 240

# Hole punching with GGRS
netplay_harness --role host --engine ggrs --transport punch \
    --bind 192.168.12.252:7911 --peer 192.168.12.252:7912 --frames 240
netplay_harness --role join --engine ggrs --transport punch \
    --bind 192.168.12.252:7912 --peer 192.168.12.252:7911 --frames 240

# Relay with GGRS (run unko-relay first)
unko-relay --bind 192.168.12.252:7900
netplay_harness --role host --engine ggrs --transport relay \
    --relay 192.168.12.252:7900 --room demo --room-password secret --bind 192.168.12.252:7901 --frames 240
netplay_harness --role join --engine ggrs --transport relay \
    --relay 192.168.12.252:7900 --room demo --room-password secret --bind 192.168.12.252:7902 --frames 240

# Direct UDP with the legacy engine (the default)
netplay_harness --role host --bind 192.168.12.252:7901 \
    --peer 192.168.12.252:7902 --frames 240
netplay_harness --role join --bind 192.168.12.252:7902 \
    --peer 192.168.12.252:7901 --frames 240

# Hole punching
netplay_harness --role host --transport punch --bind 192.168.12.252:7911 \
    --peer 192.168.12.252:7912 --frames 240
netplay_harness --role join --transport punch --bind 192.168.12.252:7912 \
    --peer 192.168.12.252:7911 --frames 240

# Relay
unko-relay --bind 192.168.12.252:7900
netplay_harness --role host --transport relay --relay 192.168.12.252:7900 \
    --room demo --room-password secret --bind 192.168.12.252:7901 --frames 240
netplay_harness --role join --transport relay --relay 192.168.12.252:7900 \
    --room demo --room-password secret --bind 192.168.12.252:7902 --frames 240
```

Start both sides within about a second. A two-phase `SYNC`/`READY` handshake
then aligns the frame loops; frames that arrive during the handshake are
stored for their frame numbers.

`--inject-desync N` deliberately applies a different local input on the join
side at frame `N` (the wire input stays correct) to prove detection. After a
mismatch the host streams its state in chunks; the join reassembles it,
verifies the checksum, loads it, resynchronises and acknowledges. Both then
continue for `--recover-frames` from the transferred frame to prove
in-session recovery.

Expected output (both sides):

```text
role=host frames=240 received=240 rollbacks=235 predicted=235 depth=2 \
  hash=0c6f6706deada347 reference=0c6f6706deada347 match=true
```

### Local validation (2026-11-14)

Run on one Linux host over its LAN address (`192.168.12.252`), two separate
processes and the real `AccuracyCore`:

| Transport | Host hash | Join hash | Match |
|---|---|---|---|
| Direct UDP mesh | `0c6f6706deada347` | `0c6f6706deada347` | yes (depth 2) |
| Hole punch | `0c6f6706deada347` | `0c6f6706deada347` | yes (depth 6) |
| Relay (`unko-relay`) | `0c6f6706deada347` | `0c6f6706deada347` | yes (depth 70/112) |

All runs delivered 240/240 remote inputs and converged to the independent
reference hash.

### Desync detection and recovery (2026-11-14)

Two processes, direct UDP, 300 frames, hashes exchanged every 30 frames:

```text
normal run   host/join: 300/300 inputs, 143 hashes, 0 mismatches, match=true
injected     join applies input^1 at frame 100 (wire input stays correct),
             detected once frame 112 settled:
             desync=detected frame=112 player=1 local=26d761f09280ef68 remote=2df7722e654c5586
             state-transfer ack frame=241 checksum=095ff293e97c4ed5
             recovered=state-transfer frame=441 hashes=52 mismatches=0 \
               hash=b8bb578e43a68454 reference=b8bb578e43a68454 match=true
```

Both processes printed the same detection, transfer and recovery lines. The
same run over the `unko-relay` room transport (port 7900, room `demo3`)
produced the identical detection, transfer (`frame=241`,
`checksum=095ff293e97c4ed5`) and recovery (`frame=441`, 52 hashes, 0
mismatches, `b8bb578e43a68454`). Three consecutive direct runs also all
matched.

A true Internet run still needs two networks/hosts; the commands above are the
reproducible procedure.

## Limitations

- The relay is deliberately simpler than RFC 5766 TURN: one shared relay
  endpoint, room membership by source address, no permissions, channels or
  encryption. Rooms now require a password, but the proof is sent in cleartext
  and can be replayed by an on-path observer; this stops room-name guessing,
  not an active attacker.
- Hole punching cannot traverse symmetric NATs; use the relay there.
- Live Internet latency/loss has not been measured from two networks yet.
- State hashing reuses the rollback save states, but it still hashes the full
  serialized state at the configured cadence and costs some CPU on large
  boards (FDS/MMC5); it is off for local play and only enabled in netplay.
- A repair transfer needs a fully-settled buffered state. If the buffer was
  just cleared, the authority waits (and keeps retrying) until one exists;
  chunks are retransmitted until the acknowledgement arrives.
