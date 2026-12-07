/*
 * nestopia-capture - drive the Nestopia UE libretro core headlessly and dump
 * one RGB frame per retro_run().
 *
 * Usage: nestopia-capture <core.so> <rom.nes> <frames> <outdir>
 *
 * The core is loaded with dlopen so the capture tool has no link-time
 * dependency on it.  The environment callback pins the core to a lossless
 * configuration:
 *
 *   nestopia_blargg_ntsc_filter = disabled   (no filter; 1:1 PPU pixels)
 *   nestopia_overscan_*         = 0          (full 256x240 picture)
 *   nestopia_palette            = raw        (R=chroma, G=level, B=emphasis)
 *
 * "raw" is a palette the core itself documents: each output pixel's RGB
 * channels carry the PPU's raw chroma (0..15), level (0..3) and emphasis
 * (0..7), so a pixel decodes exactly to the native 9-bit index
 * (emphasis << 6 | colour) with no nearest-colour guess.  The Python
 * converter (nestopia_capture.py) turns the dumped RGB frames into the same
 * u16 little-endian index sequence ares/Mesen write.
 *
 * Writes <outdir>/frames.raw (width*height*3 bytes per frame, row-major) and
 * <outdir>/info.txt.  It performs no network access and no input.
 */

#define _POSIX_C_SOURCE 200809L

#include <dlfcn.h>
#include <errno.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>

/* Minimal libretro ABI: only the pieces this tool needs. */
enum retro_pixel_format {
    RETRO_PIXEL_FORMAT_0RGB1555 = 0,
    RETRO_PIXEL_FORMAT_XRGB8888 = 1,
    RETRO_PIXEL_FORMAT_RGB565 = 2
};

enum retro_region {
    RETRO_REGION_NTSC = 0,
    RETRO_REGION_PAL = 1
};

enum retro_log_level {
    RETRO_LOG_DEBUG = 0,
    RETRO_LOG_INFO = 1,
    RETRO_LOG_WARN = 2,
    RETRO_LOG_ERROR = 3
};

struct retro_game_info {
    const char *path;
    const void *data;
    size_t size;
    const char *meta;
};

struct retro_game_geometry {
    unsigned base_width;
    unsigned base_height;
    unsigned max_width;
    unsigned max_height;
    float aspect_ratio;
};

struct retro_system_timing {
    double fps;
    double sample_rate;
};

struct retro_system_av_info {
    struct retro_game_geometry geometry;
    struct retro_system_timing timing;
};

struct retro_variable {
    const char *key;
    const char *value;
};

struct retro_log_callback {
    void (*log)(enum retro_log_level level, const char *fmt, ...);
};

enum {
    RETRO_ENVIRONMENT_GET_CAN_DUPE = 3,
    RETRO_ENVIRONMENT_SET_PERFORMANCE_LEVEL = 8,
    RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY = 9,
    RETRO_ENVIRONMENT_SET_PIXEL_FORMAT = 10,
    RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS = 11,
    RETRO_ENVIRONMENT_GET_VARIABLE = 15,
    RETRO_ENVIRONMENT_SET_VARIABLES = 16,
    RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE = 17,
    RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME = 18,
    RETRO_ENVIRONMENT_GET_LOG_INTERFACE = 27,
    RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY = 31,
    RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO = 32,
    RETRO_ENVIRONMENT_SET_CONTROLLER_INFO = 35,
    RETRO_ENVIRONMENT_SET_MEMORY_MAPS = 36,
    RETRO_ENVIRONMENT_SET_GEOMETRY = 37,
    RETRO_ENVIRONMENT_GET_VFS_INTERFACE = 45,
    RETRO_ENVIRONMENT_GET_INPUT_BITMASKS = 51,
    RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION = 52,
    RETRO_ENVIRONMENT_GET_PREFERRED_HW_RENDER = 56,
    RETRO_ENVIRONMENT_SET_MESSAGE_EXT = 60,
    RETRO_ENVIRONMENT_GET_TARGET_REFRESH_RATE = 62
};

typedef bool (*env_cb_t)(unsigned cmd, void *data);
typedef void (*video_cb_t)(const void *data, unsigned width, unsigned height,
                           size_t pitch);
typedef void (*audio_sample_cb_t)(int16_t left, int16_t right);
typedef size_t (*audio_batch_cb_t)(const int16_t *data, size_t frames);
typedef void (*input_poll_cb_t)(void);
typedef int16_t (*input_state_cb_t)(unsigned port, unsigned device,
                                    unsigned index, unsigned id);

static void (*p_retro_init)(void);
static void (*p_retro_deinit)(void);
static void (*p_retro_set_environment)(env_cb_t);
static void (*p_retro_set_video_refresh)(video_cb_t);
static void (*p_retro_set_audio_sample)(audio_sample_cb_t);
static void (*p_retro_set_audio_sample_batch)(audio_batch_cb_t);
static void (*p_retro_set_input_poll)(input_poll_cb_t);
static void (*p_retro_set_input_state)(input_state_cb_t);
static bool (*p_retro_load_game)(const struct retro_game_info *);
static void (*p_retro_unload_game)(void);
static void (*p_retro_run)(void);
static void (*p_retro_get_system_av_info)(struct retro_system_av_info *);
static unsigned (*p_retro_get_region)(void);
static void *(*p_retro_get_memory_data)(unsigned id);

static const char *g_system_dir = ".";
static const char *g_save_dir = ".";
static enum retro_pixel_format g_pixel_format = RETRO_PIXEL_FORMAT_0RGB1555;
static bool g_pixel_format_seen;

static FILE *g_raw;
static unsigned g_frames_wanted;
static unsigned g_frames_written;
static unsigned g_bad_geometry;

#define WIDTH 256
#define HEIGHT 240
#define MAX_FRAMES 100000

static void log_line(enum retro_log_level level, const char *fmt, ...)
{
    va_list args;
    if (level < RETRO_LOG_INFO)
        return;
    va_start(args, fmt);
    fputs("nestopia: ", stderr);
    vfprintf(stderr, fmt, args);
    va_end(args);
}

/* The core configuration this tool requires.  Returning false for an unknown
 * key leaves the core's own default in place; the keys below are the ones
 * that make the dump lossless and the frame geometry exact. */
static const char *variable_value(const char *key)
{
    static const struct {
        const char *key;
        const char *value;
    } vars[] = {
        { "nestopia_blargg_ntsc_filter", "disabled" },
        { "nestopia_palette", "raw" },
        { "nestopia_overscan_v_top", "0" },
        { "nestopia_overscan_v_bottom", "0" },
        { "nestopia_overscan_h_left", "0" },
        { "nestopia_overscan_h_right", "0" },
        { "nestopia_aspect", "uncorrected" },
        { "nestopia_show_crosshair", "disabled" },
        { NULL, NULL },
    };
    size_t i;
    for (i = 0; vars[i].key; i++)
        if (strcmp(vars[i].key, key) == 0)
            return vars[i].value;
    return NULL;
}

static bool environment_cb(unsigned cmd, void *data)
{
    switch (cmd) {
    case RETRO_ENVIRONMENT_SET_PIXEL_FORMAT: {
        enum retro_pixel_format fmt = *(const enum retro_pixel_format *)data;
        g_pixel_format = fmt;
        g_pixel_format_seen = true;
        return fmt == RETRO_PIXEL_FORMAT_XRGB8888;
    }
    case RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY:
        *(const char **)data = g_system_dir;
        return true;
    case RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY:
        *(const char **)data = g_save_dir;
        return true;
    case RETRO_ENVIRONMENT_GET_VARIABLE: {
        struct retro_variable *var = (struct retro_variable *)data;
        const char *value = variable_value(var->key);
        if (!value)
            return false;
        var->value = value;
        return true;
    }
    case RETRO_ENVIRONMENT_SET_VARIABLES:
        return true;
    case RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE:
        *(bool *)data = false;
        return true;
    case RETRO_ENVIRONMENT_GET_LOG_INTERFACE: {
        struct retro_log_callback *cb = (struct retro_log_callback *)data;
        cb->log = log_line;
        return true;
    }
    case RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION:
        /* Force the v0 SET_VARIABLES path; this tool supplies values through
         * GET_VARIABLE and has no core-option UI. */
        *(unsigned *)data = 0;
        return true;
    case RETRO_ENVIRONMENT_GET_CAN_DUPE:
        /* Always ask for a real frame so no frame is skipped. */
        *(bool *)data = false;
        return true;
    case RETRO_ENVIRONMENT_GET_INPUT_BITMASKS:
        *(bool *)data = false;
        return true;
    case RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME:
    case RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS:
    case RETRO_ENVIRONMENT_SET_CONTROLLER_INFO:
    case RETRO_ENVIRONMENT_SET_MEMORY_MAPS:
    case RETRO_ENVIRONMENT_SET_GEOMETRY:
    case RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO:
    case RETRO_ENVIRONMENT_SET_PERFORMANCE_LEVEL:
    case RETRO_ENVIRONMENT_SET_MESSAGE_EXT:
        return true;
    default:
        return false;
    }
}

static void video_cb(const void *data, unsigned width, unsigned height,
                     size_t pitch)
{
    unsigned y, x;
    if (!data) {
        fprintf(stderr, "nestopia: video callback with no frame data\n");
        g_bad_geometry++;
        return;
    }
    if (width != WIDTH || height != HEIGHT) {
        fprintf(stderr,
                "nestopia: unsupported geometry %ux%u (expected %ux%u)\n",
                width, height, WIDTH, HEIGHT);
        g_bad_geometry++;
        return;
    }
    if (!g_raw) {
        fprintf(stderr, "nestopia: no output file\n");
        g_bad_geometry++;
        return;
    }
    if (g_frames_written >= g_frames_wanted)
        return;

    for (y = 0; y < height; y++) {
        const uint8_t *src = (const uint8_t *)data + (size_t)y * pitch;
        for (x = 0; x < width; x++) {
            /* XRGB8888 is little-endian 0x00RRGGBB: bytes B,G,R,X.  Write
             * RGB triplets so the dump is endian-independent. */
            const uint8_t *p = src + (size_t)x * 4;
            uint8_t rgb[3] = { p[2], p[1], p[0] };
            if (fwrite(rgb, sizeof rgb, 1, g_raw) != 1) {
                fprintf(stderr, "nestopia: write failed: %s\n", strerror(errno));
                g_bad_geometry++;
                return;
            }
        }
    }
    g_frames_written++;
}

static void audio_sample_cb(int16_t left, int16_t right)
{
    (void)left;
    (void)right;
}

static size_t audio_batch_cb(const int16_t *data, size_t frames)
{
    (void)data;
    return frames;
}

static void input_poll_cb(void) {}

static int16_t input_state_cb(unsigned port, unsigned device, unsigned index,
                              unsigned id)
{
    (void)port;
    (void)device;
    (void)index;
    (void)id;
    return 0;
}

static void *must_sym(void *handle, const char *name)
{
    void *sym = dlsym(handle, name);
    if (!sym)
        fprintf(stderr, "nestopia: %s missing from core: %s\n", name, dlerror());
    return sym;
}

static int write_info(const char *outdir, unsigned frames, unsigned region)
{
    char path[4096];
    FILE *info;
    snprintf(path, sizeof path, "%s/info.txt", outdir);
    info = fopen(path, "w");
    if (!info) {
        fprintf(stderr, "nestopia: cannot write %s: %s\n", path, strerror(errno));
        return 1;
    }
    fprintf(info, "region=%s\n", region == RETRO_REGION_PAL ? "PAL" : "NTSC");
    fprintf(info, "source=nestopia\n");
    fprintf(info, "core_pixel_format=XRGB8888\n");
    fprintf(info, "pixel_format=raw-index\n");
    fprintf(info, "geometry=%ux%u\n", WIDTH, HEIGHT);
    fprintf(info, "screen_top=0\n");
    fprintf(info, "frames=%u\n", frames);
    fprintf(info, "first_frame=0\n");
    fprintf(info, "last_frame=%u\n", frames ? frames - 1 : 0);
    fclose(info);
    return 0;
}

static uint8_t *read_file(const char *path, size_t *size)
{
    FILE *fp = fopen(path, "rb");
    uint8_t *buf;
    long length;
    if (!fp) {
        fprintf(stderr, "nestopia: cannot open %s: %s\n", path, strerror(errno));
        return NULL;
    }
    if (fseek(fp, 0, SEEK_END) != 0 || (length = ftell(fp)) <= 0 ||
        fseek(fp, 0, SEEK_SET) != 0) {
        fprintf(stderr, "nestopia: cannot size %s\n", path);
        fclose(fp);
        return NULL;
    }
    buf = (uint8_t *)malloc((size_t)length);
    if (!buf) {
        fprintf(stderr, "nestopia: out of memory for %s\n", path);
        fclose(fp);
        return NULL;
    }
    if (fread(buf, 1, (size_t)length, fp) != (size_t)length) {
        fprintf(stderr, "nestopia: short read on %s\n", path);
        free(buf);
        fclose(fp);
        return NULL;
    }
    fclose(fp);
    *size = (size_t)length;
    return buf;
}

int main(int argc, char **argv)
{
    const char *core_path, *rom_path, *outdir;
    unsigned frames, region;
    uint8_t *rom;
    size_t rom_size;
    struct retro_game_info game;
    struct retro_system_av_info av;
    void *handle;
    char path[4096];
    int status = 1;

    if (argc != 5) {
        fprintf(stderr,
                "usage: %s <core.so> <rom.nes> <frames> <outdir>\n", argv[0]);
        return 2;
    }
    core_path = argv[1];
    rom_path = argv[2];
    frames = (unsigned)strtoul(argv[3], NULL, 10);
    outdir = argv[4];
    if (frames == 0 || frames > MAX_FRAMES) {
        fprintf(stderr, "nestopia: <frames> must be 1..%d\n", MAX_FRAMES);
        return 2;
    }
    if (mkdir(outdir, 0755) != 0 && errno != EEXIST) {
        fprintf(stderr, "nestopia: cannot create %s: %s\n", outdir,
                strerror(errno));
        return 2;
    }

    rom = read_file(rom_path, &rom_size);
    if (!rom)
        return 1;

    snprintf(path, sizeof path, "%s/frames.raw", outdir);
    g_raw = fopen(path, "wb");
    if (!g_raw) {
        fprintf(stderr, "nestopia: cannot write %s: %s\n", path, strerror(errno));
        free(rom);
        return 1;
    }
    g_frames_wanted = frames;
    g_frames_written = 0;

    handle = dlopen(core_path, RTLD_NOW | RTLD_LOCAL);
    if (!handle) {
        fprintf(stderr, "nestopia: cannot load %s: %s\n", core_path, dlerror());
        goto done;
    }
    p_retro_init = (void (*)(void))must_sym(handle, "retro_init");
    p_retro_deinit = (void (*)(void))must_sym(handle, "retro_deinit");
    p_retro_set_environment =
        (void (*)(env_cb_t))must_sym(handle, "retro_set_environment");
    p_retro_set_video_refresh =
        (void (*)(video_cb_t))must_sym(handle, "retro_set_video_refresh");
    p_retro_set_audio_sample =
        (void (*)(audio_sample_cb_t))must_sym(handle, "retro_set_audio_sample");
    p_retro_set_audio_sample_batch =
        (void (*)(audio_batch_cb_t))must_sym(handle,
                                             "retro_set_audio_sample_batch");
    p_retro_set_input_poll =
        (void (*)(input_poll_cb_t))must_sym(handle, "retro_set_input_poll");
    p_retro_set_input_state =
        (void (*)(input_state_cb_t))must_sym(handle, "retro_set_input_state");
    p_retro_load_game =
        (bool (*)(const struct retro_game_info *))must_sym(handle,
                                                           "retro_load_game");
    p_retro_unload_game =
        (void (*)(void))must_sym(handle, "retro_unload_game");
    p_retro_run = (void (*)(void))must_sym(handle, "retro_run");
    p_retro_get_system_av_info =
        (void (*)(struct retro_system_av_info *))must_sym(
            handle, "retro_get_system_av_info");
    p_retro_get_region =
        (unsigned (*)(void))must_sym(handle, "retro_get_region");
    /* Optional: used by the vblank probe to dump the 2 KiB CPU RAM. */
    p_retro_get_memory_data =
        (void *(*)(unsigned))dlsym(handle, "retro_get_memory_data");
    if (!p_retro_init || !p_retro_deinit || !p_retro_set_environment ||
        !p_retro_set_video_refresh || !p_retro_set_audio_sample ||
        !p_retro_set_audio_sample_batch || !p_retro_set_input_poll ||
        !p_retro_set_input_state || !p_retro_load_game ||
        !p_retro_unload_game || !p_retro_run || !p_retro_get_system_av_info ||
        !p_retro_get_region) {
        dlclose(handle);
        goto done;
    }

    p_retro_set_environment(environment_cb);
    p_retro_init();
    p_retro_set_video_refresh(video_cb);
    p_retro_set_audio_sample(audio_sample_cb);
    p_retro_set_audio_sample_batch(audio_batch_cb);
    p_retro_set_input_poll(input_poll_cb);
    p_retro_set_input_state(input_state_cb);

    memset(&game, 0, sizeof game);
    game.path = rom_path;
    game.data = rom;
    game.size = rom_size;
    if (!p_retro_load_game(&game)) {
        fprintf(stderr, "nestopia: retro_load_game failed for %s\n", rom_path);
        p_retro_deinit();
        dlclose(handle);
        goto done;
    }

    p_retro_get_system_av_info(&av);
    region = p_retro_get_region();
    fprintf(stderr,
            "nestopia: %s, %ux%u, %.2f fps, %u frames\n",
            region == RETRO_REGION_PAL ? "PAL" : "NTSC",
            av.geometry.base_width, av.geometry.base_height, av.timing.fps,
            frames);
    if (!g_pixel_format_seen || g_pixel_format != RETRO_PIXEL_FORMAT_XRGB8888)
        fprintf(stderr, "nestopia: warning: core did not accept XRGB8888\n");
    if (av.geometry.base_width != WIDTH || av.geometry.base_height != HEIGHT)
        fprintf(stderr,
                "nestopia: warning: core reports %ux%u, expected %ux%u\n",
                av.geometry.base_width, av.geometry.base_height, WIDTH, HEIGHT);

    {
        unsigned i;
        for (i = 0; i < frames; i++)
            p_retro_run();
    }

    /* Optional CPU work-RAM dump for the first-party vblank probe.  The
     * core exposes 2 KiB of system RAM through the standard libretro
     * RETRO_MEMORY_SYSTEM_RAM (2) id. */
    {
        const char *wram_path = getenv("NESTOPIA_WRAM");
        if (wram_path && *wram_path && p_retro_get_memory_data) {
            const unsigned char *ram =
                (const unsigned char *)p_retro_get_memory_data(2);
            if (ram) {
                FILE *wram = fopen(wram_path, "wb");
                if (wram) {
                    fwrite(ram, 1, 2048, wram);
                    fclose(wram);
                } else {
                    fprintf(stderr, "nestopia: cannot write %s\n", wram_path);
                }
            } else {
                fprintf(stderr, "nestopia: core has no system RAM pointer\n");
            }
        }
    }

    p_retro_unload_game();
    p_retro_deinit();
    dlclose(handle);

    if (g_frames_written != frames) {
        fprintf(stderr, "nestopia: wrote %u of %u frames\n", g_frames_written,
                frames);
        goto done;
    }
    if (g_bad_geometry) {
        fprintf(stderr, "nestopia: %u bad frames\n", g_bad_geometry);
        goto done;
    }
    status = write_info(outdir, frames, region);

done:
    if (g_raw)
        fclose(g_raw);
    free(rom);
    if (status == 0)
        fprintf(stderr, "nestopia: %u frames, %ux%u\n", g_frames_written, WIDTH,
                HEIGHT);
    return status;
}
