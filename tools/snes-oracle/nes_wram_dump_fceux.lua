-- FCEUX Lua: dump the vblank-probe result tables from NES internal RAM.
--
-- The vblank-probe ROM keeps $0300..$033F (bit 7 of every probe read) and
-- $03C0..$03FF (one when the probe suppressed that frame's NMI).  FCEUX's Lua
-- has no PPU-position API, so it cannot produce read dots; this gives the
-- phase-entry transition, which is directly comparable to the other engines.
--
-- FCEUX's Lua sandbox has io.  Replace @FRAME@ and @OUT@ (the mesen/ares
-- wrappers use the same substitution convention) and load with --loadlua.
local FRAME = @FRAME@
local OUT = "@OUT@"
local done = false

local function hex_byte(value)
  return string.format("%02X", value)
end

local function emit()
  if done or emu.framecount() < FRAME then
    return
  end
  done = true
  local f = io.open(OUT, "w")
  f:write(string.format("iter %d\n", memory.readbyte(0x10)))
  local status = {}
  for i = 0, 63 do
    status[i + 1] = hex_byte(memory.readbyte(0x300 + i))
  end
  f:write("status " .. table.concat(status, " ") .. "\n")
  local suppress = {}
  for i = 0, 63 do
    suppress[i + 1] = hex_byte(memory.readbyte(0x3C0 + i))
  end
  f:write("suppress " .. table.concat(suppress, " ") .. "\n")
  f:close()
end

emu.registerafter(emit)