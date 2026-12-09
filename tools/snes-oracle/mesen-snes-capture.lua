-- MesenCE SNES headless frame capture.  mesen-snes-capture.sh replaces
-- @FRAMES@.  Mesen's Lua sandbox disables file I/O, so stdout is the only
-- channel out; mesen_snes_capture.py turns that stream into an ares-geometry
-- RGBA8 frame.raw and a per-frame trace.txt.
--
-- Why a dictionary: a raw 256x239 (or 512x478 hi-res) integer dump is too
-- large to stream for hundreds of frames.  Each frame is emitted once per
-- unique RGB value followed by one fixed-width index per pixel.  The index is
-- 4 hex digits, not the NES script's 2, because a SNES frame can change CGRAM
-- mid-frame and exceed 256 distinct colours.
--
-- Frame numbering: at the first endFrame callback Mesen's frameCount is 0, so
-- frameCount-1 is -1.  The first callback is the first rendered frame; the
-- ares/unko frame index for a Mesen label f is f+1 (measured on Super Mario
-- World at 500 frames: Mesen 498 == ares/unko 499, bit-exact).  The converter
-- records both the Mesen label and the ares frame index.
local FRAMES = @FRAMES@
local count = 0
local baseFrame = nil
local indexHex = {}

local function hexrgb(value)
  return string.format("%06X", value & 0xFFFFFF)
end

local function slotHex(slot)
  local text = indexHex[slot]
  if text == nil then
    text = string.format("%04X", slot)
    indexHex[slot] = text
  end
  return text
end

local function emit()
  local state = emu.getState()
  -- endFrame fires after the frame whose 0-based index is frameCount-1.
  local frame = state.frameCount - 1
  local size = emu.getScreenSize()
  local width, height = size.width, size.height
  local region = tostring(state["region"])
  local overscan = state["ppu.overscanMode"] and "1" or "0"

  if baseFrame == nil then
    baseFrame = frame
    print("MESENSNES-INFO\tregion=" .. region ..
          "\tstart=" .. tostring(baseFrame) ..
          "\twidth=" .. width .. "\theight=" .. height ..
          "\toverscan=" .. overscan)
  end

  local screen = emu.getScreenBuffer()
  local dictionary, order, pixels = {}, {}, {}
  for p = 1, width * height do
    local rgb = screen[p] & 0xFFFFFF
    local slot = dictionary[rgb]
    if slot == nil then
      slot = #order
      if slot > 0xFFFF then
        error("more than 65536 distinct colours in one frame")
      end
      dictionary[rgb] = slot
      order[#order + 1] = hexrgb(rgb)
    end
    pixels[p] = slotHex(slot)
  end

  print("MESENSNES\t" .. frame .. "\t" .. region .. "\t" .. overscan ..
        "\t" .. width .. "\t" .. height ..
        "\t" .. table.concat(order, ",") .. "\t" .. table.concat(pixels))

  count = count + 1
  if count >= FRAMES then
    print("MESENSNES-END\t" .. count)
    emu.stop()
  end
end

emu.addEventCallback(emit, emu.eventType.endFrame)
emu.resume()
