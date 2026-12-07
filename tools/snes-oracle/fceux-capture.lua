-- FCEUX headless frame capture. fceux-capture.sh substitutes @FRAMES@ and
-- @OUTDIR@.
--
-- gui.gdscreenshot() returns FCEUX's raw framebuffer, which probe runs
-- established is a 12-byte header followed by 256x240 32-bit little-endian
-- RGBx pixels (the emulator's XBuf; the PNG path clips to 224 lines, the raw
-- buffer keeps all 240).  The header is stripped here, so frames.raw is
-- exactly FRAMES * 256 * 240 * 4 bytes; fceux_capture.py converts it to NES
-- palette indices with the table derived by derive-fceux-palette.py.
--
-- FCEUX's palette repeats an RGB triple for several palette values (ten
-- blacks, two whites) and exposes no Lua call that returns palette RAM, so
-- writing the framebuffer alone cannot tell $20 white from $30 white.  The
-- script therefore reconstructs the 32 palette bytes from the CPU bus: it
-- tracks $2006 (PPUADDR latch) and $2007 writes through memory.registerwrite.
-- frames.txt carries the 32 bytes per frame next to emu.framecount(), which
-- lets fceux_capture.py resolve every pixel to the value the game is using.
--
-- PPU emphasis is baked into the framebuffer RGB, and the 512-entry palette
-- cannot always separate emphasis states from a single pixel (black is black
-- everywhere).  The last $2001 value is logged alongside the palette so the
-- converter can break those ties with the emphasis the game actually set.
--
-- FCEUX's Lua sandbox has io, so there is no stdout protocol to parse: the
-- script closes both files and writes done.txt when the requested number of
-- frames has been captured.  emu.exit() is not reliable from an end-of-frame
-- callback in 2.8.0, so the wrapper kills the process group after done.txt
-- appears.
local FRAMES = @FRAMES@
local OUT = "@OUTDIR@"
local WIDTH, HEIGHT = 256, 240
local HEADER = 12
local BYTES = WIDTH * HEIGHT * 4

local raw = io.open(OUT .. "/frames.raw", "wb")
local log = io.open(OUT .. "/frames.txt", "w")
local count = 0

-- Lua 5.1 has no bitwise operators (FCEUX embeds 5.1), so the PPU address
-- arithmetic is written with % and math.floor.
local ppuaddr = 0
local latch = 0
local palette = {}
for i = 0, 31 do palette[i] = 0 end
local mask = 0

local function on2001(_address, _size, value)
  mask = value % 256
end

memory.registerwrite(0x2001, 1, on2001)

local function on2006(_address, _size, value)
  if latch == 0 then
    ppuaddr = (ppuaddr % 256) + (value % 64) * 256
    latch = 1
  else
    ppuaddr = (ppuaddr - (ppuaddr % 256)) + value
    latch = 0
  end
end

local function on2007(_address, _size, value)
  local address = ppuaddr % 16384
  if address >= 0x3F00 then
    local slot = (address - 0x3F00) % 32
    palette[slot] = value % 64
    -- $3F10/$3F14/$3F18/$3F1C mirror $3F00/$3F04/$3F08/$3F0C on hardware, and
    -- the PPU renders the mirrored value (SMB sets its backdrop this way).
    if slot >= 16 and slot % 4 == 0 then
      palette[slot - 16] = value % 64
    end
  end
  local increment = 1
  if math.floor((memory.readbyte(0x2000) % 8) / 4) == 1 then
    increment = 32
  end
  ppuaddr = (ppuaddr + increment) % 32768
end

memory.registerwrite(0x2006, 1, on2006)
memory.registerwrite(0x2007, 1, on2007)

local function palette_hex()
  local bytes = {}
  for i = 0, 31 do bytes[i + 1] = string.format("%02X", palette[i]) end
  return table.concat(bytes)
end

local function emit()
  local shot = gui.gdscreenshot()
  -- FCEUX hands back one byte fewer than the buffer holds (the final NUL of
  -- the last pixel's alpha byte is dropped); anything smaller means the
  -- framebuffer geometry is not what this script assumes.
  if #shot < HEADER + BYTES - 1 then
    error(string.format("gdscreenshot is %d bytes, expected %d", #shot, HEADER + BYTES))
  end
  -- Pad every frame back to BYTES; otherwise each frame would start one byte
  -- before the previous one and the RGB decoding would drift.
  local body = string.sub(shot, HEADER + 1)
  if #body < BYTES then
    body = body .. string.rep("\0", BYTES - #body)
  end
  raw:write(body)
  log:write(string.format("frame %d %s %02X\n", emu.framecount(), palette_hex(), mask))
  count = count + 1
  if count >= FRAMES then
    raw:close()
    log:close()
    local done = io.open(OUT .. "/done.txt", "w")
    done:write(string.format("frames=%d last=%d\n", count, emu.framecount()))
    done:close()
  end
end

emu.registerafter(emit)
