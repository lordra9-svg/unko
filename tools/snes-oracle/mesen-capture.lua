-- Mesen headless frame capture. mesen-capture.sh replaces @FRAMES@.  Mesen's
-- Lua sandbox disables all I/O, so stdout is the only way out; mesen_capture.py
-- turns that stream into the same frame.raw.idxseq layout as
-- tools/snes-oracle/ares-capture.sh, with the same 9-bit colour index
-- (emphasis << 6 | colour) unko and ares write.
--
-- Mesen's screen buffer is RGB shaded for PPU emphasis, which is not
-- invertible on its own (black stays black under every emphasis state).  This
-- script therefore also tracks $2001 writes and the scanline they land on, so
-- the converter knows which emphasis state each scanline of the frame used.
-- The pixels are emitted once per unique RGB value (a per-frame dictionary)
-- followed by one 2-hex-digit index per pixel, which keeps the stdout stream
-- about the same size as the old 2-hex-digit index dump.
local FRAMES = @FRAMES@
local WIDTH, HEIGHT = 256, 240
local PIXELS = WIDTH * HEIGHT
local count = 0
local baseFrame = nil

-- frameBase is the emphasis the frame being rendered starts with; pendingBase
-- is the last $2001 value seen, which the next frame starts with; lineWrites
-- holds $2001 writes that land inside the visible area of this frame.
local frameBase = nil
local pendingBase = nil
local lineWrites = {}
local sequence = 0

local function emphasisOf(mask)
  return (mask >> 5) & 7
end

local function onMaskWrite(address, value)
  -- PPU registers mirror every eight bytes up to $3FFF, and Mesen's callback
  -- range filter is unreliable for a single address, so watch the window and
  -- keep only $2001.  Non-$2001 writes return before the (slower) state read.
  if (address & 7) ~= 1 then return end
  local scanline = emu.getState()["ppu.scanline"]
  local emphasis = emphasisOf(value)
  -- $2001 persists, so the last write is always the register value the next
  -- frame starts with.  A write inside the visible area also changes the rest
  -- of this frame, from that scanline on.
  pendingBase = emphasis
  if scanline ~= nil and scanline < 240 then
    sequence = sequence + 1
    lineWrites[#lineWrites + 1] = {
      scanline = scanline, emphasis = emphasis, sequence = sequence,
    }
  end
end
emu.addMemoryCallback(onMaskWrite, emu.callbackType.write, 0x2000, 0x3FFF)

local function stateEmphasis()
  local state = emu.getState()
  local value = 0
  if state["ppu.mask.intensifyRed"] then value = value + 1 end
  if state["ppu.mask.intensifyGreen"] then value = value + 2 end
  if state["ppu.mask.intensifyBlue"] then value = value + 4 end
  return value
end

local function emit()
  local state = emu.getState()
  -- endFrame runs after frame "frameCount - 1" (Mesen's frameCount is 1-based).
  local frame = state.frameCount - 1
  if baseFrame == nil then
    baseFrame = frame
    print("MESENCAP-INFO\tregion=" .. tostring(state.region) ..
          "\tstart=" .. tostring(baseFrame))
  end

  if frameBase == nil then frameBase = stateEmphasis() end
  local lines = {}
  for y = 0, HEIGHT - 1 do lines[y] = frameBase end
  table.sort(lineWrites, function(a, b)
    if a.scanline ~= b.scanline then return a.scanline < b.scanline end
    return a.sequence < b.sequence
  end)
  for _, write in ipairs(lineWrites) do
    for y = write.scanline, HEIGHT - 1 do lines[y] = write.emphasis end
  end
  local emphasis = {}
  for y = 0, HEIGHT - 1 do emphasis[y + 1] = string.format("%X", lines[y]) end

  local palette = {}
  for i = 0, 31 do
    palette[i + 1] = string.format("%02X", emu.read(i, emu.memType.nesPaletteRam))
  end

  local screen = emu.getScreenBuffer()
  local dictionary, order, pixels = {}, {}, {}
  for p = 1, PIXELS do
    local rgb = screen[p] & 0xFFFFFF
    local slot = dictionary[rgb]
    if slot == nil then
      slot = #order
      if slot > 255 then
        error("more than 256 distinct colours in one frame")
      end
      dictionary[rgb] = slot
      order[#order + 1] = string.format("%06X", rgb)
    end
    pixels[p] = string.format("%02X", slot)
  end

  print("MESENCAP\t" .. frame .. "\t" .. table.concat(palette) .. "\t" ..
        table.concat(emphasis) .. "\t" .. table.concat(order, ",") .. "\t" ..
        table.concat(pixels))

  frameBase = pendingBase or frameBase
  pendingBase = nil
  lineWrites = {}
  count = count + 1
  if count >= FRAMES then
    print("MESENCAP-END\t" .. count)
    emu.stop()
  end
end

emu.addEventCallback(emit, emu.eventType.endFrame)
emu.resume()
