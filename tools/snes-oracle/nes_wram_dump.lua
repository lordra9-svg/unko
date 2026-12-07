-- Dump the vblank-probe result tables from NES internal RAM at a fixed frame.
local FRAME = @FRAME@
local done = false
local function onEndFrame()
  local state = emu.getState()
  local frame = state.frameCount
  if frame == FRAME and not done then
    done = true
    for i = 0, 63 do
      print("S\t" .. i .. "\t" .. emu.read(0x300 + i, emu.memType.nesInternalRam))
    end
    for i = 0, 63 do
      print("P\t" .. i .. "\t" .. emu.read(0x3C0 + i, emu.memType.nesInternalRam))
    end
    print("ITER\t" .. emu.read(0x10, emu.memType.nesInternalRam))
    print("NESWRAM-END")
  end
end
emu.addEventCallback(onEndFrame, emu.eventType.endFrame)