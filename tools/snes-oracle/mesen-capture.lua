-- Mesen headless frame capture. mesen-capture.sh prepends mesen-palette.lua
-- (which defines PAL) and replaces @FRAMES@. Mesen's Lua sandbox disables all
-- I/O, so stdout is the only way out; mesen_capture.py turns that stream into
-- the same frame.raw.idxseq layout as tools/snes-oracle/ares-capture.sh.
local FRAMES = @FRAMES@
local WIDTH, HEIGHT = 256, 240
local PIXELS = WIDTH * HEIGHT
local count = 0
local baseFrame = nil

local function emit()
  local state = emu.getState()
  -- endFrame runs after frame "frameCount - 1" (Mesen's frameCount is 1-based).
  local frame = state.frameCount - 1
  if baseFrame == nil then
    baseFrame = frame
    print("MESENCAP-INFO\tregion=" .. tostring(state.region) ..
          "\tstart=" .. tostring(baseFrame))
  end

  local screen = emu.getScreenBuffer()
  local palette = {}
  for i = 0, 31 do palette[i] = emu.read(i, emu.memType.nesPaletteRam) end

  -- Invert Mesen's RGB output using only the entries the PPU is using now.
  -- Several black entries share RGB 000000; prefer the conventional 0x0F.
  local rgbToIndex = {}
  for slot = 0, 31 do
    local value = palette[slot]
    local rgb = PAL[value + 1]
    if rgbToIndex[rgb] == nil or value == 0x0F then
      rgbToIndex[rgb] = value
    end
  end

  local pixels = {}
  local unmatched = 0
  for p = 1, PIXELS do
    local rgb = screen[p] & 0xFFFFFF
    local value = rgbToIndex[rgb]
    if value == nil then
      value = 0xFF
      unmatched = unmatched + 1
    end
    pixels[p] = string.format("%02X", value)
  end
  print("MESENCAP\t" .. frame .. "\t" .. unmatched .. "\t" .. table.concat(pixels))
end

local function onEndFrame()
  emit()
  count = count + 1
  if count >= FRAMES then
    print("MESENCAP-END\t" .. count)
    emu.stop()
  end
end

emu.addEventCallback(onEndFrame, emu.eventType.endFrame)
emu.resume()
