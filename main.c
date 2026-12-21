/* cosmic-meta-osd: lightweight OSD frontend for cosmic-meta-osd-daemon.
 *
 * Reads (read-only) the runtime state files written by the daemon:
 *   $XDG_RUNTIME_DIR/cosmic-meta-osd/state.json
 *   $XDG_RUNTIME_DIR/cosmic-meta-osd/icons.json
 * and renders a top-center workspace-icon OSD using raw Wayland
 * + wlr-layer-shell + wl_shm + cairo/pango. No GTK, no Python,
 * no provider plugins, no evdev, no desktop/icon-theme scanning.
 */
#define _GNU_SOURCE
#include "snapshot.h"
#include "json_helpers.h"

#include <cairo.h>
#include <pango/pangocairo.h>
#include <wayland-client.h>

#include <errno.h>
#include <fcntl.h>
#include <glob.h>
#include <limits.h>
#include <math.h>
#include <poll.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/inotify.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#include "wlr-layer-shell-unstable-v1-client-protocol.h"

#define RENDER_SCALE 2
#define MAX_CONFIG_ICONS 16
#define OSD_NAMESPACE "cosmic-meta-osd"
#define STATE_STALE_MS 3000

static bool g_verbose;
static void log_err(const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    fputc('\n', stderr);
    va_end(ap);
}

static int64_t now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

/* ------------------------------------------------------------------ */
/* Frontend config (~/.config/cosmic-meta-osd/config.json)               */
/* ------------------------------------------------------------------ */

typedef struct {
    double r, g, b, a;
} Rgba;

typedef struct {
    char position[32];
    int margin_top, margin_bottom, margin_left, margin_right;
    double ui_scale;
    double icon_size;
    int max_icons;
    char font_family[128];
    double number_font_size, more_font_size;
    double padding_x, padding_y;
    double pill_padding_x, pill_padding_y;
    double pill_gap, item_gap;
    double osd_radius, pill_radius, border_width;
    double minimized_opacity;
    Rgba color_background, color_border;
    Rgba color_pill, color_pill_border;
    Rgba color_pill_active, color_pill_active_border;
    Rgba color_urgent, color_text, color_text_active;
} OsdConfig;

static OsdConfig g_cfg;
static char g_config_path[PATH_MAX];
static bool g_config_stat_valid;
static struct stat g_config_stat;
static int64_t g_config_check_at;

static void config_defaults(OsdConfig *c) {
    memset(c, 0, sizeof(*c));
    snprintf(c->position, sizeof(c->position), "top-center");
    c->margin_top = 48;
    c->margin_bottom = 48;
    c->margin_left = 24;
    c->margin_right = 24;
    c->ui_scale = 1.0;
    c->icon_size = 22.0;
    c->max_icons = 5;
    snprintf(c->font_family, sizeof(c->font_family), "Sans");
    c->number_font_size = 15.0;
    c->more_font_size = 11.0;
    c->padding_x = 10.0;
    c->padding_y = 8.0;
    c->pill_padding_x = 10.0;
    c->pill_padding_y = 5.0;
    c->pill_gap = 6.0;
    c->item_gap = 5.0;
    c->osd_radius = 18.0;
    c->pill_radius = 13.0;
    c->border_width = 1.0;
    c->minimized_opacity = 0.45;
    c->color_background = (Rgba){ 18 / 255.0, 19 / 255.0, 24 / 255.0, 0.88 };
    c->color_border = (Rgba){ 1.0, 1.0, 1.0, 0.10 };
    c->color_pill = (Rgba){ 1.0, 1.0, 1.0, 0.08 };
    c->color_pill_border = (Rgba){ 1.0, 1.0, 1.0, 0.04 };
    c->color_pill_active = (Rgba){ 0xa1 / 255.0, 0xc0 / 255.0, 0xeb / 255.0, 1.0 };
    c->color_pill_active_border = (Rgba){ 1.0, 1.0, 1.0, 0.30 };
    c->color_urgent = (Rgba){ 0xe0 / 255.0, 0x6c / 255.0, 0x75 / 255.0, 1.0 };
    c->color_text = (Rgba){ 1.0, 1.0, 1.0, 0.92 };
    c->color_text_active = (Rgba){ 0x12 / 255.0, 0x14 / 255.0, 0x1a / 255.0, 1.0 };
}

static int hex_digit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static bool parse_color(const char *s, Rgba *out) {
    if (!s) return false;
    while (*s == ' ' || *s == '\t') s++;
    if (strcasecmp(s, "transparent") == 0) {
        *out = (Rgba){ 0, 0, 0, 0 };
        return true;
    }
    if (*s == '#') {
        size_t len = strlen(s + 1);
        int d[8];
        if (len != 3 && len != 6 && len != 8) return false;
        for (size_t i = 0; i < len; i++) {
            d[i] = hex_digit(s[1 + i]);
            if (d[i] < 0) return false;
        }
        if (len == 3) {
            *out = (Rgba){ (d[0] * 17) / 255.0, (d[1] * 17) / 255.0,
                           (d[2] * 17) / 255.0, 1.0 };
        } else if (len == 6) {
            *out = (Rgba){ (d[0] * 16 + d[1]) / 255.0,
                           (d[2] * 16 + d[3]) / 255.0,
                           (d[4] * 16 + d[5]) / 255.0, 1.0 };
        } else {
            *out = (Rgba){ (d[0] * 16 + d[1]) / 255.0,
                           (d[2] * 16 + d[3]) / 255.0,
                           (d[4] * 16 + d[5]) / 255.0,
                           (d[6] * 16 + d[7]) / 255.0 };
        }
        return true;
    }
    if (strncasecmp(s, "rgb", 3) == 0) {
        const char *p = strchr(s, '(');
        if (!p) return false;
        p++;
        double vals[4] = { 0, 0, 0, 1 };
        bool pct[4] = { false, false, false, false };
        int n = 0;
        while (*p && *p != ')' && n < 4) {
            while (*p == ' ' || *p == '\t' || *p == ',') p++;
            if (*p == ')' || !*p) break;
            char *end = NULL;
            double v = strtod(p, &end);
            if (end == p) return false;
            p = end;
            while (*p == ' ' || *p == '\t') p++;
            if (*p == '%') { pct[n] = true; p++; }
            vals[n] = v;
            n++;
        }
        if (n < 3) return false;
        out->r = pct[0] ? vals[0] / 100.0 : vals[0] / 255.0;
        out->g = pct[1] ? vals[1] / 100.0 : vals[1] / 255.0;
        out->b = pct[2] ? vals[2] / 100.0 : vals[2] / 255.0;
        if (n >= 4) {
            out->a = pct[3] ? vals[3] / 100.0 : vals[3];
            if (out->a > 1.0) out->a /= 255.0;
        } else {
            out->a = 1.0;
        }
        out->r = fmax(0.0, fmin(1.0, out->r));
        out->g = fmax(0.0, fmin(1.0, out->g));
        out->b = fmax(0.0, fmin(1.0, out->b));
        out->a = fmax(0.0, fmin(1.0, out->a));
        return true;
    }
    return false;
}

static void config_set_color(json_object *colors, const char *key, Rgba *dst) {
    const char *s = j_str(colors, key);
    if (!s) return;
    Rgba c;
    if (parse_color(s, &c)) *dst = c;
}

static void load_frontend_config(void) {
    OsdConfig c;
    config_defaults(&c);
    FILE *fp = fopen(g_config_path, "r");
    if (fp) {
        fseek(fp, 0, SEEK_END);
        long len = ftell(fp);
        if (len >= 0 && len <= 1024 * 1024) {
            fseek(fp, 0, SEEK_SET);
            char *text = malloc((size_t)len + 1);
            if (text) {
                size_t n = fread(text, 1, (size_t)len, fp);
                text[n] = '\0';
                json_object *root = json_tokener_parse(text);
                free(text);
                if (root && json_object_is_type(root, json_type_object)) {
                    const char *pos = j_str(root, "position");
                    if (pos) snprintf(c.position, sizeof(c.position), "%s", pos);
                    c.margin_top = j_int(root, "margin_top", c.margin_top);
                    c.margin_bottom = j_int(root, "margin_bottom", c.margin_bottom);
                    c.margin_left = j_int(root, "margin_left", c.margin_left);
                    c.margin_right = j_int(root, "margin_right", c.margin_right);
                    c.ui_scale = j_double(root, "ui_scale", c.ui_scale);
                    c.icon_size = j_double(root, "icon_size", c.icon_size);
                    c.max_icons = j_int(root, "max_icons", c.max_icons);
                    const char *font = j_str(root, "font_family");
                    if (font) snprintf(c.font_family, sizeof(c.font_family), "%s", font);
                    c.number_font_size = j_double(root, "number_font_size", c.number_font_size);
                    c.more_font_size = j_double(root, "more_font_size", c.more_font_size);
                    c.padding_x = j_double(root, "padding_x", c.padding_x);
                    c.padding_y = j_double(root, "padding_y", c.padding_y);
                    c.pill_padding_x = j_double(root, "pill_padding_x", c.pill_padding_x);
                    c.pill_padding_y = j_double(root, "pill_padding_y", c.pill_padding_y);
                    c.pill_gap = j_double(root, "pill_gap", c.pill_gap);
                    c.item_gap = j_double(root, "item_gap", c.item_gap);
                    c.osd_radius = j_double(root, "osd_radius", c.osd_radius);
                    c.pill_radius = j_double(root, "pill_radius", c.pill_radius);
                    c.border_width = j_double(root, "border_width", c.border_width);
                    c.minimized_opacity = j_double(root, "minimized_opacity", c.minimized_opacity);
                    json_object *colors = j_obj(root, "colors");
                    if (colors) {
                        config_set_color(colors, "background", &c.color_background);
                        config_set_color(colors, "border", &c.color_border);
                        config_set_color(colors, "pill", &c.color_pill);
                        config_set_color(colors, "pill_border", &c.color_pill_border);
                        config_set_color(colors, "pill_active", &c.color_pill_active);
                        config_set_color(colors, "pill_active_border", &c.color_pill_active_border);
                        config_set_color(colors, "urgent", &c.color_urgent);
                        config_set_color(colors, "text", &c.color_text);
                        config_set_color(colors, "text_active", &c.color_text_active);
                    }
                }
                if (root) json_object_put(root);
            }
        }
        fclose(fp);
    }
    if (c.margin_top < 0) c.margin_top = 0;
    if (c.margin_bottom < 0) c.margin_bottom = 0;
    if (c.margin_left < 0) c.margin_left = 0;
    if (c.margin_right < 0) c.margin_right = 0;
    if (c.padding_x < 0) c.padding_x = 0;
    if (c.padding_y < 0) c.padding_y = 0;
    if (c.pill_padding_x < 0) c.pill_padding_x = 0;
    if (c.pill_padding_y < 0) c.pill_padding_y = 0;
    if (c.pill_gap < 0) c.pill_gap = 0;
    if (c.item_gap < 0) c.item_gap = 0;
    if (c.osd_radius < 0) c.osd_radius = 0;
    if (c.pill_radius < 0) c.pill_radius = 0;
    if (c.border_width < 0) c.border_width = 0;
    if (c.number_font_size < 1) c.number_font_size = 1;
    if (c.more_font_size < 1) c.more_font_size = 1;
    if (c.ui_scale < 0.25) c.ui_scale = 0.25;
    if (c.ui_scale > 4.0) c.ui_scale = 4.0;
    if (c.icon_size < 4.0) c.icon_size = 4.0;
    if (c.icon_size > 128.0) c.icon_size = 128.0;
    if (c.max_icons < 1) c.max_icons = 1;
    if (c.max_icons > MAX_CONFIG_ICONS) c.max_icons = MAX_CONFIG_ICONS;
    if (c.minimized_opacity < 0.0) c.minimized_opacity = 0.0;
    if (c.minimized_opacity > 1.0) c.minimized_opacity = 1.0;
    if (!c.position[0]) snprintf(c.position, sizeof(c.position), "top-center");
    if (!c.font_family[0]) snprintf(c.font_family, sizeof(c.font_family), "Sans");
    g_cfg = c;
}

static bool stat_changed_cfg(const struct stat *a, const struct stat *b) {
    return a->st_ino != b->st_ino || a->st_size != b->st_size ||
           a->st_mtim.tv_sec != b->st_mtim.tv_sec ||
           a->st_mtim.tv_nsec != b->st_mtim.tv_nsec;
}

static bool reload_frontend_config(bool force) {
    if (!g_config_path[0]) return false;
    struct stat st;
    bool exists = stat(g_config_path, &st) == 0;
    if (!force && exists == g_config_stat_valid &&
        (!exists || !stat_changed_cfg(&st, &g_config_stat))) {
        return false;
    }
    if (exists) {
        g_config_stat = st;
        g_config_stat_valid = true;
    } else {
        g_config_stat_valid = false;
    }
    load_frontend_config();
    if (g_verbose) log_err("frontend config: position=%s scale=%.2f icon=%.1f",
                           g_cfg.position, g_cfg.ui_scale, g_cfg.icon_size);
    return true;
}

/* ------------------------------------------------------------------ */
/* Runtime files / state                                                 */
/* ------------------------------------------------------------------ */

static char g_runtime_dir[PATH_MAX];
static char g_state_path[PATH_MAX];
static char g_icons_path[PATH_MAX];
static bool g_state_loaded;
static bool g_state_meta_held;
static int64_t g_state_updated_ms;
static OsdSnapshot g_snapshot;
static bool g_snapshot_valid;

typedef struct {
    char *app_id;
    char *path;
} IconPathEntry;

static IconPathEntry *g_icon_paths;
static size_t g_icon_paths_n, g_icon_paths_cap;
static char *g_last_icons_raw;

typedef struct {
    char *app_id;
    cairo_surface_t *surface;
} IconCacheEntry;

static IconCacheEntry *g_icon_cache;
static size_t g_icon_cache_n, g_icon_cache_cap;

static void setup_runtime_paths(void) {
    const char *override = getenv("COSMIC_META_OSD_RUNTIME_DIR");
    if (override && *override) {
        snprintf(g_runtime_dir, sizeof(g_runtime_dir), "%s", override);
    } else {
        const char *xdg = getenv("XDG_RUNTIME_DIR");
        if (xdg && *xdg) snprintf(g_runtime_dir, sizeof(g_runtime_dir), "%s/cosmic-meta-osd", xdg);
        else snprintf(g_runtime_dir, sizeof(g_runtime_dir), "/tmp/cosmic-meta-osd-%d", (int)getuid());
    }
    snprintf(g_state_path, sizeof(g_state_path), "%s/state.json", g_runtime_dir);
    snprintf(g_icons_path, sizeof(g_icons_path), "%s/icons.json", g_runtime_dir);

    const char *cfg_override = getenv("COSMIC_META_OSD_CONFIG");
    if (cfg_override && *cfg_override) {
        snprintf(g_config_path, sizeof(g_config_path), "%s", cfg_override);
    } else {
        const char *xdg_cfg = getenv("XDG_CONFIG_HOME");
        const char *home = getenv("HOME");
        if (xdg_cfg && *xdg_cfg) {
            snprintf(g_config_path, sizeof(g_config_path), "%s/cosmic-meta-osd/config.json", xdg_cfg);
        } else if (home && *home) {
            snprintf(g_config_path, sizeof(g_config_path), "%s/.config/cosmic-meta-osd/config.json", home);
        }
    }
}

static char *read_file(const char *path) {
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return NULL;
    struct stat st;
    if (fstat(fd, &st) != 0 || st.st_size < 0 || st.st_size > 8 * 1024 * 1024) {
        close(fd);
        return NULL;
    }
    size_t size = (size_t)st.st_size;
    char *buf = malloc(size + 1);
    if (!buf) { close(fd); return NULL; }
    size_t off = 0;
    while (off < size) {
        ssize_t r = read(fd, buf + off, size - off);
        if (r < 0) {
            if (errno == EINTR) continue;
            free(buf);
            close(fd);
            return NULL;
        }
        if (r == 0) break;
        off += (size_t)r;
    }
    buf[off] = '\0';
    close(fd);
    return buf;
}

/* ------------------------------------------------------------------ */
/* Icon path table / PNG cache (read-only from icons.json)               */
/* ------------------------------------------------------------------ */

static void clear_icon_cache(void) {
    for (size_t i = 0; i < g_icon_cache_n; i++) {
        free(g_icon_cache[i].app_id);
        if (g_icon_cache[i].surface) cairo_surface_destroy(g_icon_cache[i].surface);
    }
    g_icon_cache_n = 0;
}

static void clear_icon_paths(void) {
    for (size_t i = 0; i < g_icon_paths_n; i++) {
        free(g_icon_paths[i].app_id);
        free(g_icon_paths[i].path);
    }
    g_icon_paths_n = 0;
}

static const char *lookup_icon_path(const char *app_id) {
    if (!app_id) return NULL;
    for (size_t i = 0; i < g_icon_paths_n; i++) {
        if (strcmp(g_icon_paths[i].app_id, app_id) == 0) return g_icon_paths[i].path;
    }
    return NULL;
}

static cairo_surface_t *get_app_icon(const char *app_id) {
    if (!app_id) app_id = "";
    for (size_t i = 0; i < g_icon_cache_n; i++) {
        if (strcmp(g_icon_cache[i].app_id, app_id) == 0) return g_icon_cache[i].surface;
    }
    const char *path = lookup_icon_path(app_id);
    cairo_surface_t *surf = NULL;
    if (path && *path) {
        surf = cairo_image_surface_create_from_png(path);
        if (surf && cairo_surface_status(surf) != CAIRO_STATUS_SUCCESS) {
            cairo_surface_destroy(surf);
            surf = NULL;
        }
    }
    if (g_icon_cache_n == g_icon_cache_cap) {
        g_icon_cache_cap = g_icon_cache_cap ? g_icon_cache_cap * 2 : 32;
        g_icon_cache = realloc(g_icon_cache, g_icon_cache_cap * sizeof(*g_icon_cache));
    }
    g_icon_cache[g_icon_cache_n++] = (IconCacheEntry){ strdup(app_id), surf };
    return surf;
}

/* ------------------------------------------------------------------ */
/* Wayland OSD surface                                                   */
/* ------------------------------------------------------------------ */

struct shm_buffer {
    struct wl_buffer *wl;
    void *data;
    size_t size;
    struct shm_buffer *next;
};

struct wayland_ctx {
    struct wl_display *display;
    struct wl_registry *registry;
    struct wl_compositor *compositor;
    struct wl_shm *shm;
    struct zwlr_layer_shell_v1 *layer_shell;
    struct wl_surface *surface;
    struct zwlr_layer_surface_v1 *layer_surface;
    bool surface_ready;
    int req_w, req_h;
    int conf_w, conf_h;
    struct shm_buffer *buffers;
};

static struct wayland_ctx g_wl;
static bool g_visible;
static cairo_t *g_measure_cr;
static cairo_surface_t *g_measure_surf;

static void render_current(void);

static void buffer_release(void *data, struct wl_buffer *wl_buffer) {
    struct shm_buffer *b = data;
    wl_buffer_destroy(wl_buffer);
    if (b->data && b->data != MAP_FAILED) munmap(b->data, b->size);
    struct shm_buffer **pp = &g_wl.buffers;
    while (*pp && *pp != b) pp = &(*pp)->next;
    if (*pp == b) *pp = b->next;
    free(b);
}
static const struct wl_buffer_listener buffer_listener = {
    .release = buffer_release,
};

static void layer_configure(void *data, struct zwlr_layer_surface_v1 *ls,
                            uint32_t serial, uint32_t width, uint32_t height) {
    (void)data;
    zwlr_layer_surface_v1_ack_configure(ls, serial);
    g_wl.conf_w = width ? (int)width : g_wl.req_w;
    g_wl.conf_h = height ? (int)height : g_wl.req_h;
    g_wl.surface_ready = true;
    render_current();
}

static void layer_closed(void *data, struct zwlr_layer_surface_v1 *ls) {
    (void)data;
    if (g_wl.layer_surface == ls) {
        zwlr_layer_surface_v1_destroy(ls);
        g_wl.layer_surface = NULL;
    }
    if (g_wl.surface) {
        wl_surface_destroy(g_wl.surface);
        g_wl.surface = NULL;
    }
    g_wl.surface_ready = false;
    if (g_visible) render_current();
}
static const struct zwlr_layer_surface_v1_listener layer_listener = {
    .configure = layer_configure,
    .closed = layer_closed,
};

static void destroy_osd_surface(void) {
    if (g_wl.layer_surface) {
        zwlr_layer_surface_v1_destroy(g_wl.layer_surface);
        g_wl.layer_surface = NULL;
    }
    if (g_wl.surface) {
        wl_surface_destroy(g_wl.surface);
        g_wl.surface = NULL;
    }
    g_wl.surface_ready = false;
}

static void create_osd_surface(int w, int h) {
    destroy_osd_surface();
    g_wl.req_w = w;
    g_wl.req_h = h;
    g_wl.conf_w = w;
    g_wl.conf_h = h;
    g_wl.surface = wl_compositor_create_surface(g_wl.compositor);
    wl_surface_set_buffer_scale(g_wl.surface, RENDER_SCALE);
    g_wl.layer_surface = zwlr_layer_shell_v1_get_layer_surface(
        g_wl.layer_shell, g_wl.surface, NULL,
        ZWLR_LAYER_SHELL_V1_LAYER_OVERLAY, OSD_NAMESPACE);
    zwlr_layer_surface_v1_add_listener(g_wl.layer_surface, &layer_listener, NULL);
    uint32_t anchor = 0;
    bool bottom = strstr(g_cfg.position, "bottom") != NULL;
    bool left = strstr(g_cfg.position, "left") != NULL;
    bool right = strstr(g_cfg.position, "right") != NULL;
    anchor |= bottom ? ZWLR_LAYER_SURFACE_V1_ANCHOR_BOTTOM : ZWLR_LAYER_SURFACE_V1_ANCHOR_TOP;
    if (left) anchor |= ZWLR_LAYER_SURFACE_V1_ANCHOR_LEFT;
    else if (right) anchor |= ZWLR_LAYER_SURFACE_V1_ANCHOR_RIGHT;
    zwlr_layer_surface_v1_set_anchor(g_wl.layer_surface, anchor);
    zwlr_layer_surface_v1_set_margin(g_wl.layer_surface,
                                     (uint32_t)g_cfg.margin_top,
                                     (uint32_t)g_cfg.margin_right,
                                     (uint32_t)g_cfg.margin_bottom,
                                     (uint32_t)g_cfg.margin_left);
    zwlr_layer_surface_v1_set_exclusive_zone(g_wl.layer_surface, 0);
    zwlr_layer_surface_v1_set_keyboard_interactivity(
        g_wl.layer_surface, ZWLR_LAYER_SURFACE_V1_KEYBOARD_INTERACTIVITY_NONE);
    zwlr_layer_surface_v1_set_size(g_wl.layer_surface, (uint32_t)w, (uint32_t)h);
    struct wl_region *empty = wl_compositor_create_region(g_wl.compositor);
    wl_surface_set_input_region(g_wl.surface, empty);
    wl_region_destroy(empty);
    wl_surface_commit(g_wl.surface);
    wl_display_flush(g_wl.display);
}

static void set_rgba(cairo_t *cr, const Rgba *c) {
    cairo_set_source_rgba(cr, c->r, c->g, c->b, c->a);
}

static void rounded_rect(cairo_t *cr, double x, double y, double w, double h, double r) {
    if (r > w / 2) r = w / 2;
    if (r > h / 2) r = h / 2;
    cairo_new_sub_path(cr);
    cairo_arc(cr, x + w - r, y + r, r, -M_PI / 2, 0);
    cairo_arc(cr, x + w - r, y + h - r, r, 0, M_PI / 2);
    cairo_arc(cr, x + r, y + h - r, r, M_PI / 2, M_PI);
    cairo_arc(cr, x + r, y + r, r, M_PI, 3 * M_PI / 2);
    cairo_close_path(cr);
}

static void text_size(const char *text, double px, PangoWeight weight, int *w, int *h) {
    if (!text) text = "";
    if (!g_measure_cr) {
        g_measure_surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 1, 1);
        g_measure_cr = cairo_create(g_measure_surf);
    }
    PangoLayout *layout = pango_cairo_create_layout(g_measure_cr);
    PangoFontDescription *fd = pango_font_description_new();
    pango_font_description_set_family(fd, g_cfg.font_family);
    pango_font_description_set_weight(fd, weight);
    pango_font_description_set_absolute_size(fd, px * PANGO_SCALE);
    pango_layout_set_font_description(layout, fd);
    pango_layout_set_text(layout, text, -1);
    pango_layout_get_pixel_size(layout, w, h);
    pango_font_description_free(fd);
    g_object_unref(layout);
}

static void draw_text(cairo_t *cr, const char *text, double x, double y,
                      double px, PangoWeight weight, const Rgba *color) {
    PangoLayout *layout = pango_cairo_create_layout(cr);
    PangoFontDescription *fd = pango_font_description_new();
    pango_font_description_set_family(fd, g_cfg.font_family);
    pango_font_description_set_weight(fd, weight);
    pango_font_description_set_absolute_size(fd, px * PANGO_SCALE);
    pango_layout_set_font_description(layout, fd);
    pango_layout_set_text(layout, text ? text : "", -1);
    cairo_move_to(cr, x, y);
    set_rgba(cr, color);
    pango_cairo_show_layout(cr, layout);
    pango_font_description_free(fd);
    g_object_unref(layout);
}

static double cfg_px(double v) { return v * g_cfg.ui_scale; }
static double cfg_icon(void) { return g_cfg.icon_size * g_cfg.ui_scale; }

typedef struct {
    const char *app_id;
    bool minimized;
    bool maximized;
    bool all_minimized;
} AppItem;

typedef struct {
    OsdWorkspace *ws;
    const char *name;
    AppItem items[MAX_CONFIG_ICONS];
    int n_items;
    int overflow;
} WsLayout;

static void build_ws_layouts(const OsdSnapshot *snap, WsLayout **out_layouts, size_t *out_n) {
    WsLayout *layouts = calloc(snap->n_workspaces ? snap->n_workspaces : 1, sizeof(*layouts));
    size_t n = 0;
    for (size_t i = 0; i < snap->n_workspaces; i++) {
        OsdWorkspace *ws = &snap->workspaces[i];
        if (ws->hidden) continue;
        WsLayout *wl = &layouts[n++];
        wl->ws = ws;
        wl->name = (ws->name && *ws->name) ? ws->name : "?";
        typedef struct { char *app_id; bool minimized; bool maxed; } Tmp;
        Tmp *tmp = calloc(ws->n_windows ? ws->n_windows : 1, sizeof(*tmp));
        size_t ntmp = 0;
        for (size_t j = 0; j < ws->n_windows; j++) {
            OsdWindow *win = &ws->windows[j];
            const char *app = (win->app_id && *win->app_id) ? win->app_id : "unknown";
            size_t k;
            for (k = 0; k < ntmp; k++) if (strcmp(tmp[k].app_id, app) == 0) break;
            if (k == ntmp) {
                tmp[ntmp].app_id = (char *)app;
                tmp[ntmp].minimized = win->minimized;
                tmp[ntmp].maxed = win->maximized;
                ntmp++;
            } else {
                tmp[k].minimized = tmp[k].minimized && win->minimized;
                tmp[k].maxed = tmp[k].maxed || win->maximized;
            }
        }
        int max_icons = g_cfg.max_icons;
        int shown = ntmp > (size_t)max_icons ? max_icons : (int)ntmp;
        for (int k = 0; k < shown; k++) {
            wl->items[k].app_id = tmp[k].app_id;
            wl->items[k].minimized = tmp[k].minimized;
            wl->items[k].maximized = tmp[k].maxed;
            wl->items[k].all_minimized = tmp[k].minimized;
        }
        wl->n_items = shown;
        wl->overflow = (int)ntmp - shown;
        free(tmp);
    }
    *out_layouts = layouts;
    *out_n = n;
}

static void measure_layout(const OsdSnapshot *snap, double *out_w, double *out_h) {
    WsLayout *layouts = NULL;
    size_t n = 0;
    build_ws_layouts(snap, &layouts, &n);
    double pad_x = cfg_px(g_cfg.padding_x);
    double pad_y = cfg_px(g_cfg.padding_y);
    double pill_pad_x = cfg_px(g_cfg.pill_padding_x);
    double pill_pad_y = cfg_px(g_cfg.pill_padding_y);
    double pill_gap = cfg_px(g_cfg.pill_gap);
    double item_gap = cfg_px(g_cfg.item_gap);
    double num_px = cfg_px(g_cfg.number_font_size);
    double more_px = cfg_px(g_cfg.more_font_size);
    double icon_l = cfg_icon();
    if (n == 0) {
        int tw, th;
        text_size("…", num_px, PANGO_WEIGHT_BOLD, &tw, &th);
        *out_w = ceil(2 * pad_x + tw + 2 * pill_pad_x);
        *out_h = ceil(2 * pad_y + th + 2 * pill_pad_y);
        free(layouts);
        return;
    }
    int total_w = (int)ceil(2 * pad_x + pill_gap * (n - 1));
    int max_h = 0;
    for (size_t i = 0; i < n; i++) {
        WsLayout *wl = &layouts[i];
        int nw, nh;
        text_size(wl->name, num_px, PANGO_WEIGHT_BOLD, &nw, &nh);
        double content_w = nw;
        double content_h = nh;
        if (wl->n_items > 0) {
            content_w += item_gap;
            content_w += wl->n_items * icon_l + (wl->n_items - 1) * item_gap;
            if (icon_l > content_h) content_h = icon_l;
        }
        if (wl->overflow > 0) {
            char ns[32];
            snprintf(ns, sizeof(ns), "+%d", wl->overflow);
            int ow, oh;
            text_size(ns, more_px, PANGO_WEIGHT_NORMAL, &ow, &oh);
            content_w += item_gap + ow;
            if (oh > content_h) content_h = oh;
        }
        int pw = (int)ceil(content_w + 2 * pill_pad_x);
        int ph = (int)ceil(content_h + 2 * pill_pad_y);
        total_w += pw;
        if (ph > max_h) max_h = ph;
    }
    *out_w = total_w;
    *out_h = (int)ceil(2 * pad_y + max_h + 0.5);
    free(layouts);
}

static void draw_snapshot(cairo_t *cr, const OsdSnapshot *snap) {
    cairo_set_operator(cr, CAIRO_OPERATOR_SOURCE);
    cairo_set_source_rgba(cr, 0, 0, 0, 0);
    cairo_paint(cr);
    cairo_set_operator(cr, CAIRO_OPERATOR_OVER);

    double pad_x = cfg_px(g_cfg.padding_x);
    double pad_y = cfg_px(g_cfg.padding_y);
    double pill_pad_x = cfg_px(g_cfg.pill_padding_x);
    double pill_pad_y = cfg_px(g_cfg.pill_padding_y);
    double pill_gap = cfg_px(g_cfg.pill_gap);
    double item_gap = cfg_px(g_cfg.item_gap);
    double num_px = cfg_px(g_cfg.number_font_size);
    double more_px = cfg_px(g_cfg.more_font_size);
    double icon_l = cfg_icon();
    double osd_r = cfg_px(g_cfg.osd_radius);
    double pill_r = cfg_px(g_cfg.pill_radius);
    double border_w = cfg_px(g_cfg.border_width);

    WsLayout *layouts = NULL;
    size_t n = 0;
    build_ws_layouts(snap, &layouts, &n);

    if (n == 0) {
        int tw, th;
        text_size("…", num_px, PANGO_WEIGHT_BOLD, &tw, &th);
        double w = ceil(2 * pad_x + tw + 2 * pill_pad_x);
        double h = ceil(2 * pad_y + th + 2 * pill_pad_y);
        rounded_rect(cr, 0.5, 0.5, w - 1, h - 1, osd_r);
        set_rgba(cr, &g_cfg.color_background);
        cairo_fill_preserve(cr);
        set_rgba(cr, &g_cfg.color_border);
        cairo_set_line_width(cr, border_w);
        cairo_stroke(cr);
        draw_text(cr, "…", pad_x + pill_pad_x, pad_y + pill_pad_y, num_px,
                  PANGO_WEIGHT_BOLD, &g_cfg.color_text);
        free(layouts);
        return;
    }

    double total_w = 2 * pad_x + pill_gap * (n - 1);
    double max_h = 0;
    int *pill_ws = calloc(n, sizeof(int));
    for (size_t i = 0; i < n; i++) {
        WsLayout *wl = &layouts[i];
        int nw, nh;
        text_size(wl->name, num_px, PANGO_WEIGHT_BOLD, &nw, &nh);
        double content_w = nw;
        double content_h = nh;
        if (wl->n_items > 0) {
            content_w += item_gap + wl->n_items * icon_l + (wl->n_items - 1) * item_gap;
            if (icon_l > content_h) content_h = icon_l;
        }
        if (wl->overflow > 0) {
            char ns[32];
            snprintf(ns, sizeof(ns), "+%d", wl->overflow);
            int ow, oh;
            text_size(ns, more_px, PANGO_WEIGHT_NORMAL, &ow, &oh);
            content_w += item_gap + ow;
            if (oh > content_h) content_h = oh;
        }
        pill_ws[i] = (int)ceil(content_w + 2 * pill_pad_x);
        int ph = (int)ceil(content_h + 2 * pill_pad_y);
        total_w += pill_ws[i];
        if (ph > max_h) max_h = ph;
    }
    double outer_w = total_w;
    double outer_h = ceil(2 * pad_y + max_h + 0.5);

    rounded_rect(cr, 0.5, 0.5, outer_w - 1, outer_h - 1, osd_r);
    set_rgba(cr, &g_cfg.color_background);
    cairo_fill_preserve(cr);
    set_rgba(cr, &g_cfg.color_border);
    cairo_set_line_width(cr, border_w);
    cairo_stroke(cr);

    double x = pad_x;
    for (size_t i = 0; i < n; i++) {
        WsLayout *wl = &layouts[i];
        int pw = pill_ws[i];
        double ph = max_h;
        double py = pad_y;
        rounded_rect(cr, x, py, pw, ph, pill_r);
        if (wl->ws->active) set_rgba(cr, &g_cfg.color_pill_active);
        else set_rgba(cr, &g_cfg.color_pill);
        cairo_fill_preserve(cr);
        if (wl->ws->urgent) set_rgba(cr, &g_cfg.color_urgent);
        else if (wl->ws->active) set_rgba(cr, &g_cfg.color_pill_active_border);
        else set_rgba(cr, &g_cfg.color_pill_border);
        cairo_set_line_width(cr, border_w);
        cairo_stroke(cr);

        int nw, nh;
        text_size(wl->name, num_px, PANGO_WEIGHT_BOLD, &nw, &nh);
        double cursor = x + pill_pad_x;
        draw_text(cr, wl->name, cursor, py + (ph - nh) / 2.0, num_px,
                  PANGO_WEIGHT_BOLD,
                  wl->ws->active ? &g_cfg.color_text_active : &g_cfg.color_text);
        cursor += nw;

        if (wl->n_items > 0) cursor += item_gap;
        for (int k = 0; k < wl->n_items; k++) {
            if (k > 0) cursor += item_gap;
            double iy = py + (ph - icon_l) / 2.0;
            cairo_surface_t *icon = get_app_icon(wl->items[k].app_id);
            if (icon) {
                int sw = cairo_image_surface_get_width(icon);
                int sh = cairo_image_surface_get_height(icon);
                if (sw > 0 && sh > 0) {
                    cairo_save(cr);
                    cairo_translate(cr, cursor, iy);
                    cairo_scale(cr, icon_l / sw, icon_l / sh);
                    cairo_set_source_surface(cr, icon, 0, 0);
                    cairo_paint_with_alpha(cr, wl->items[k].all_minimized ? g_cfg.minimized_opacity : 1.0);
                    cairo_restore(cr);
                } else {
                    rounded_rect(cr, cursor, iy, icon_l, icon_l, cfg_px(5));
                    Rgba fc = g_cfg.color_text;
                    fc.a = wl->items[k].all_minimized ? 0.12 : 0.22;
                    set_rgba(cr, &fc);
                    cairo_fill(cr);
                }
            } else {
                rounded_rect(cr, cursor, iy, icon_l, icon_l, cfg_px(5));
                Rgba fc = g_cfg.color_text;
                fc.a = wl->items[k].all_minimized ? 0.12 : 0.22;
                set_rgba(cr, &fc);
                cairo_fill(cr);
            }
            cursor += icon_l;
        }
        if (wl->overflow > 0) {
            cursor += item_gap;
            char ns[32];
            snprintf(ns, sizeof(ns), "+%d", wl->overflow);
            int ow, oh;
            text_size(ns, more_px, PANGO_WEIGHT_NORMAL, &ow, &oh);
            draw_text(cr, ns, cursor, py + (ph - oh) / 2.0, more_px,
                      PANGO_WEIGHT_NORMAL,
                      wl->ws->active ? &g_cfg.color_text_active : &g_cfg.color_text);
        }
        x += pw + pill_gap;
    }
    free(pill_ws);
    free(layouts);
}

static void draw_osd_buffer(int w, int h) {
    int pw = w * RENDER_SCALE;
    int ph = h * RENDER_SCALE;
    size_t stride = (size_t)pw * 4;
    size_t size = stride * (size_t)ph;
    int fd = memfd_create("cosmic-meta-osd", MFD_CLOEXEC);
    if (fd < 0) return;
    if (ftruncate(fd, (off_t)size) < 0) { close(fd); return; }
    void *data = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (data == MAP_FAILED) { close(fd); return; }
    memset(data, 0, size);

    cairo_surface_t *surf = cairo_image_surface_create_for_data(
        data, CAIRO_FORMAT_ARGB32, pw, ph, (int)stride);
    cairo_t *cr = cairo_create(surf);
    cairo_scale(cr, RENDER_SCALE, RENDER_SCALE);
    cairo_set_antialias(cr, CAIRO_ANTIALIAS_BEST);
    draw_snapshot(cr, &g_snapshot);
    cairo_destroy(cr);
    cairo_surface_flush(surf);
    cairo_surface_destroy(surf);

    struct wl_shm_pool *pool = wl_shm_create_pool(g_wl.shm, fd, (int32_t)size);
    struct wl_buffer *buf = wl_shm_pool_create_buffer(
        pool, 0, pw, ph, (int32_t)stride, WL_SHM_FORMAT_ARGB8888);
    wl_shm_pool_destroy(pool);
    close(fd);

    struct shm_buffer *b = calloc(1, sizeof(*b));
    b->wl = buf;
    b->data = data;
    b->size = size;
    b->next = g_wl.buffers;
    g_wl.buffers = b;
    wl_buffer_add_listener(buf, &buffer_listener, b);

    wl_surface_attach(g_wl.surface, buf, 0, 0);
    wl_surface_damage_buffer(g_wl.surface, 0, 0, pw, ph);
    wl_surface_commit(g_wl.surface);
}

static void render_current(void) {
    if (!g_visible || !g_snapshot_valid) return;
    double wd, hd;
    measure_layout(&g_snapshot, &wd, &hd);
    int w = (int)ceil(wd);
    int h = (int)ceil(hd);
    if (w < 8) w = 8;
    if (h < 8) h = 8;
    if (!g_wl.surface || g_wl.req_w != w || g_wl.req_h != h) {
        create_osd_surface(w, h);
        return;
    }
    if (!g_wl.surface_ready) return;
    draw_osd_buffer(w, h);
    wl_display_flush(g_wl.display);
}

/* ------------------------------------------------------------------ */
/* State file parsing / inotify watcher                                  */
/* ------------------------------------------------------------------ */

static bool parse_state_json(const char *text, OsdSnapshot *out, bool *meta_held, int64_t *updated_ms) {
    json_object *root = json_tokener_parse(text);
    if (!root || !json_object_is_type(root, json_type_object)) {
        if (root) json_object_put(root);
        return false;
    }
    *meta_held = j_bool(root, "meta_held", false);
    *updated_ms = j_i64(root, "updated_ms", 0);
    osd_snapshot_init(out);
    json_object *wss = j_arr(root, "workspaces");
    if (wss) {
        size_t n = json_object_array_length(wss);
        for (size_t i = 0; i < n; i++) {
            json_object *wo = json_object_array_get_idx(wss, i);
            if (!wo) continue;
            OsdWorkspace *w = osd_snapshot_add_workspace(out);
            w->id = j_int(wo, "id", (int)i);
            const char *name = j_str(wo, "name");
            osd_workspace_set_name(w, name ? name : "");
            w->active = j_bool(wo, "active", false);
            w->urgent = j_bool(wo, "urgent", false);
            w->hidden = j_bool(wo, "hidden", false);
            json_object *wins = j_arr(wo, "windows");
            if (!wins) continue;
            size_t wn = json_object_array_length(wins);
            for (size_t j = 0; j < wn; j++) {
                json_object *ino = json_object_array_get_idx(wins, j);
                if (!ino) continue;
                OsdWindow *win = osd_workspace_add_window(w);
                const char *app_id = j_str(ino, "app_id");
                const char *title = j_str(ino, "title");
                osd_window_set(win, app_id ? app_id : "unknown", title ? title : "");
                win->minimized = j_bool(ino, "minimized", false);
                win->maximized = j_bool(ino, "maximized", false);
                win->activated = j_bool(ino, "activated", false);
                win->sticky = j_bool(ino, "sticky", false);
                win->urgent = false;
            }
        }
    }
    json_object_put(root);
    return true;
}

static void refresh_visibility(bool redraw) {
    int64_t now = now_ms();
    bool fresh = g_state_loaded && g_state_meta_held && g_state_updated_ms > 0;
    if (fresh && now >= g_state_updated_ms && now - g_state_updated_ms > STATE_STALE_MS) {
        fresh = false;
    }
    if (fresh != g_visible) {
        g_visible = fresh;
        if (fresh) {
            render_current();
        } else {
            destroy_osd_surface();
            if (g_wl.display) wl_display_flush(g_wl.display);
        }
    } else if (fresh && redraw) {
        render_current();
    }
}

static void reload_state_file(void) {
    char *text = read_file(g_state_path);
    if (!text) {
        if (g_state_loaded) {
            g_state_loaded = false;
            g_state_meta_held = false;
            g_state_updated_ms = 0;
            refresh_visibility(false);
        }
        return;
    }
    OsdSnapshot tmp;
    bool meta = false;
    int64_t updated = 0;
    if (!parse_state_json(text, &tmp, &meta, &updated)) {
        free(text);
        return;
    }
    free(text);
    bool changed = !g_snapshot_valid || !osd_snapshot_equal(&g_snapshot, &tmp);
    osd_snapshot_free(&g_snapshot);
    g_snapshot = tmp;
    g_snapshot_valid = true;
    g_state_loaded = true;
    g_state_meta_held = meta;
    g_state_updated_ms = updated;
    refresh_visibility(changed);
}

static void reload_icons_file(void) {
    char *text = read_file(g_icons_path);
    if (!text) {
        if (g_last_icons_raw) {
            free(g_last_icons_raw);
            g_last_icons_raw = NULL;
            clear_icon_cache();
            clear_icon_paths();
            if (g_visible) render_current();
        }
        return;
    }
    if (g_last_icons_raw && strcmp(g_last_icons_raw, text) == 0) {
        free(text);
        return;
    }
    free(g_last_icons_raw);
    g_last_icons_raw = text;
    clear_icon_cache();
    clear_icon_paths();

    json_object *root = json_tokener_parse(text);
    if (root && json_object_is_type(root, json_type_object)) {
        json_object *icons = j_obj(root, "icons");
        if (icons && json_object_is_type(icons, json_type_object)) {
            json_object_object_foreach(icons, key, val) {
                if (!json_object_is_type(val, json_type_string)) continue;
                const char *path = json_object_get_string(val);
                if (!path || !*path) continue;
                if (g_icon_paths_n == g_icon_paths_cap) {
                    g_icon_paths_cap = g_icon_paths_cap ? g_icon_paths_cap * 2 : 32;
                    g_icon_paths = realloc(g_icon_paths, g_icon_paths_cap * sizeof(*g_icon_paths));
                }
                g_icon_paths[g_icon_paths_n++] = (IconPathEntry){ strdup(key), strdup(path) };
            }
        }
    }
    if (root) json_object_put(root);
    if (g_visible) render_current();
}

static int g_inotify_fd = -1;
static int g_watch_wd = -1;

static void watch_runtime_dir(void) {
    if (g_watch_wd >= 0) return;
    struct stat st;
    if (stat(g_runtime_dir, &st) != 0 || !S_ISDIR(st.st_mode)) return;
    if (g_inotify_fd < 0) {
        g_inotify_fd = inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
        if (g_inotify_fd < 0) return;
    }
    g_watch_wd = inotify_add_watch(
        g_inotify_fd, g_runtime_dir,
        IN_MOVED_TO | IN_CLOSE_WRITE | IN_CREATE | IN_DELETE |
        IN_DELETE_SELF | IN_MOVE_SELF);
    if (g_watch_wd >= 0) {
        reload_state_file();
        reload_icons_file();
    }
}

static void process_inotify_events(void) {
    if (g_inotify_fd < 0) return;
    char buf[8192] __attribute__((aligned(__alignof__(struct inotify_event))));
    for (;;) {
        ssize_t n = read(g_inotify_fd, buf, sizeof(buf));
        if (n <= 0) break;
        const char *ptr = buf;
        while (ptr < buf + n) {
            const struct inotify_event *ev = (const struct inotify_event *)ptr;
            ptr += sizeof(struct inotify_event) + ev->len;
            if (ev->mask & IN_Q_OVERFLOW) {
                reload_state_file();
                reload_icons_file();
                continue;
            }
            if (ev->mask & (IN_DELETE_SELF | IN_MOVE_SELF | IN_IGNORED)) {
                if (ev->wd == g_watch_wd) g_watch_wd = -1;
                reload_state_file();
                continue;
            }
            if (!ev->len) continue;
            if (strcmp(ev->name, "state.json") == 0) reload_state_file();
            else if (strcmp(ev->name, "icons.json") == 0) reload_icons_file();
        }
    }
}

/* ------------------------------------------------------------------ */
/* Wayland core                                                          */
/* ------------------------------------------------------------------ */

static void core_registry_global(void *data, struct wl_registry *reg, uint32_t name,
                                 const char *iface, uint32_t version) {
    struct wayland_ctx *wl = data;
    if (strcmp(iface, wl_compositor_interface.name) == 0) {
        wl->compositor = wl_registry_bind(reg, name, &wl_compositor_interface, version < 4 ? version : 4);
    } else if (strcmp(iface, wl_shm_interface.name) == 0) {
        wl->shm = wl_registry_bind(reg, name, &wl_shm_interface, 1);
    } else if (strcmp(iface, zwlr_layer_shell_v1_interface.name) == 0) {
        wl->layer_shell = wl_registry_bind(reg, name, &zwlr_layer_shell_v1_interface, version < 4 ? version : 4);
    }
}
static void core_registry_remove(void *data, struct wl_registry *reg, uint32_t name) {
    (void)data; (void)reg; (void)name;
}
static const struct wl_registry_listener core_registry_listener = {
    .global = core_registry_global,
    .global_remove = core_registry_remove,
};

static int init_wayland(void) {
    memset(&g_wl, 0, sizeof(g_wl));
    g_wl.display = wl_display_connect(NULL);
    if (!g_wl.display) {
        log_err("cosmic-meta-osd: failed to connect to Wayland");
        return -1;
    }
    g_wl.registry = wl_display_get_registry(g_wl.display);
    wl_registry_add_listener(g_wl.registry, &core_registry_listener, &g_wl);
    wl_display_roundtrip(g_wl.display);
    if (!g_wl.compositor || !g_wl.shm || !g_wl.layer_shell) {
        log_err("cosmic-meta-osd: compositor lacks wl_compositor/wl_shm/wlr-layer-shell");
        return -1;
    }
    return 0;
}

static int main_loop(void) {
    watch_runtime_dir();
    g_config_check_at = now_ms() + 1000;
    if (g_verbose) log_err("cosmic-meta-osd: runtime=%s config=%s", g_runtime_dir, g_config_path);

    while (1) {
        if (g_watch_wd < 0) watch_runtime_dir();

        int64_t now = now_ms();
        if (now >= g_config_check_at) {
            if (reload_frontend_config(false)) {
                if (g_visible) {
                    destroy_osd_surface();
                    render_current();
                }
            }
            g_config_check_at = now + 1000;
        }
        int timeout = 1000;
        if (g_visible) {
            int64_t stale_in = (g_state_updated_ms + STATE_STALE_MS + 50) - now;
            if (stale_in < 50) stale_in = 50;
            timeout = (int)(stale_in < 250 ? stale_in : 250);
        } else if (g_watch_wd < 0) {
            timeout = 500;
        }
        int64_t cfg_in = g_config_check_at - now;
        if (cfg_in < 0) cfg_in = 0;
        if (cfg_in < timeout) timeout = (int)cfg_in;

        struct pollfd pfds[2];
        int nfds = 0;
        int wl_idx = nfds;
        pfds[nfds++] = (struct pollfd){ .fd = wl_display_get_fd(g_wl.display), .events = POLLIN };
        int ino_idx = -1;
        if (g_inotify_fd >= 0) {
            ino_idx = nfds;
            pfds[nfds++] = (struct pollfd){ .fd = g_inotify_fd, .events = POLLIN };
        }

        while (wl_display_prepare_read(g_wl.display) != 0) {
            if (wl_display_dispatch_pending(g_wl.display) < 0) return 0;
        }
        wl_display_flush(g_wl.display);

        int ret = poll(pfds, (nfds_t)nfds, timeout);
        if (ret < 0) {
            wl_display_cancel_read(g_wl.display);
            if (errno == EINTR) continue;
            return 0;
        }
        if (pfds[wl_idx].revents & POLLIN) {
            if (wl_display_read_events(g_wl.display) < 0) return 0;
        } else {
            wl_display_cancel_read(g_wl.display);
        }
        wl_display_dispatch_pending(g_wl.display);

        if (ino_idx >= 0 && (pfds[ino_idx].revents & POLLIN)) {
            process_inotify_events();
        }
        refresh_visibility(false);
    }
}

int main(int argc, char **argv) {
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "-v") == 0 || strcmp(argv[i], "--verbose") == 0) g_verbose = true;
        else if (strcmp(argv[i], "--print-state") == 0) {
            setup_runtime_paths();
            char *text = read_file(g_state_path);
            if (!text) return 1;
            fputs(text, stdout);
            free(text);
            return 0;
        } else {
            fprintf(stderr, "usage: cosmic-meta-osd [-v]\n");
            return 2;
        }
    }
    setup_runtime_paths();
    reload_frontend_config(true);
    if (init_wayland() != 0) return 1;
    osd_snapshot_init(&g_snapshot);
    return main_loop();
}
