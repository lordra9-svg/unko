-- Mesen Lua: log every CPU read of $2002 with the PPU position it observed.
--
-- Mesen's Lua sandbox has no I/O, so this prints lines to stdout; run it under
-- the same cage/headless invocation mesen-capture.sh uses:
--
--   Mesen --lua nes_2002_read_log.lua <rom>
--
-- Each line is
--
--   READ <frame> <ppu.scanline> <ppu.cycle> <value>
--
-- and the first line is the frame at which Mesen attached the script, so
-- treat the ordinal-0 entry as frame-relative rather than absolute.  The
-- first read with bit 7 set is the first probe read that saw vblank.
local LIMIT = 400
local n = 0

local function on_read(_, value)
  if n >= LIMIT then
    return
  end
  n = n + 1
  local state = emu.getState()
  print(string.format("READ\t%d\t%d\t%d\t%d", state.frameCount,
                      state["ppu.scanline"], state["ppu.cycle"], value))
end

emu.addMemoryCallback(on_read, emu.callbackType.read, 0x2002, 0x2002)