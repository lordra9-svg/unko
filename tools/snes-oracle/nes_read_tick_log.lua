-- Mesen Lua: log the read-tick-pin ROM's $2002 reads and NMI entries,
-- then dump the 128-byte RESULT table and stop.
--
-- The ROM uses two variants.  The "read" variant has NMI disabled and stores
-- the $2002 bit 7 in RESULT; the "nmi" variant makes no $2002 read and stores
-- its NMI-handler flag.  Run this with the same headless Mesen invocation as
-- tools/snes-oracle/mesen-capture.sh.
--
-- Output lines:
--   READ <frame> <scanline> <dot> <value>
--   NMI  <frame> <scanline> <dot>     (CPU handler entry, not the PPU edge)
--   R    <index> <byte>               (RESULT[0..127])
local LIMIT = 400
local n = 0

local function on_read(_, value)
  if n >= LIMIT then return end
  n = n + 1
  local s = emu.getState()
  print(string.format("READ\t%d\t%d\t%d\t%d", s.frameCount,
        s["ppu.scanline"], s["ppu.cycle"], value))
end
emu.addMemoryCallback(on_read, emu.callbackType.read, 0x2002, 0x2002)

local function on_nmi()
  local s = emu.getState()
  print(string.format("NMI\t%d\t%d\t%d", s.frameCount,
        s["ppu.scanline"], s["ppu.cycle"]))
end
emu.addEventCallback(on_nmi, emu.eventType.nmi)

local done = false
local function on_end()
  local s = emu.getState()
  if s.frameCount >= 150 and not done then
    done = true
    for i = 0, 127 do
      print(string.format("R\t%d\t%d", i,
            emu.read(0x300 + i, emu.memType.nesInternalRam)))
    end
    print("PIN-END")
    emu.stop()
  end
end
emu.addEventCallback(on_end, emu.eventType.endFrame)
