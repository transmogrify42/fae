// Lets GNOME on X11 draw with the pictures of its windows on NVIDIA GPUs, and show its own without delay.
// See README.md.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

// From the headers of EGL, XCB and Linux, which building Fae doesn't need otherwise.
#define EGL_EXTENSIONS 0x3055
#define EGL_HEIGHT 0x3056
#define EGL_WIDTH 0x3057
#define EGL_NONE 0x3038
#define EGL_NATIVE_PIXMAP_KHR 0x30B0
#define EGL_PLATFORM_X11_KHR 0x31D5
#define EGL_LINUX_DMA_BUF_EXT 0x3270
#define EGL_LINUX_DRM_FOURCC_EXT 0x3271
#define EGL_DMA_BUF_PLANE0_FD_EXT 0x3272
#define EGL_DMA_BUF_PLANE0_OFFSET_EXT 0x3273
#define EGL_DMA_BUF_PLANE0_PITCH_EXT 0x3274
#define EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT 0x3443
#define EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT 0x3444
#define DRM_FORMAT_XRGB8888 0x34325258
#define DRM_FORMAT_ARGB8888 0x34325241

typedef struct {
    unsigned sequence;
} cookie;

typedef struct {
    uint8_t kind, planes;
    uint16_t sequence;
    uint32_t length;
    uint16_t width, height;
    uint8_t unused[4];
    uint64_t modifier;
    uint8_t depth, bits;
    uint8_t unused_too[6];
} buffers;

typedef void *create_image(void *, void *, unsigned, void *, const int32_t *);
typedef void *get_display(unsigned, void *, const void *);

#define PRESENT_OPTION_ASYNC 1

#define NAME "EGL_KHR_image_pixmap"

static create_image *driver_creates;
static get_display *driver_gets;

// The connection of GNOME to the X server. None if it can't share the memory of pictures.
static void *connection;
static cookie (*ask)(void *, uint32_t);
static buffers *(*answer)(void *, cookie, void **);
static int *(*files)(void *, buffers *);
static uint32_t *(*strides)(const buffers *);
static uint32_t *(*offsets)(const buffers *);

static int is_gnome(void) {
    return strcmp(program_invocation_short_name, "gnome-shell") == 0;
}

static void connect_to(void *display) {
    void *xlib = dlopen("libX11-xcb.so.1", RTLD_NOW);
    void *xcb = dlopen("libxcb-dri3.so.0", RTLD_NOW);
    if (!xlib || !xcb)
        return;
    void *(*get)(void *) = dlsym(xlib, "XGetXCBConnection");
    cookie (*ask_version)(void *, uint32_t, uint32_t) = dlsym(xcb, "xcb_dri3_query_version");
    uint32_t *(*version)(void *, cookie, void **) = dlsym(xcb, "xcb_dri3_query_version_reply");
    ask = dlsym(xcb, "xcb_dri3_buffers_from_pixmap");
    answer = dlsym(xcb, "xcb_dri3_buffers_from_pixmap_reply");
    files = dlsym(xcb, "xcb_dri3_buffers_from_pixmap_reply_fds");
    strides = dlsym(xcb, "xcb_dri3_buffers_from_pixmap_strides");
    offsets = dlsym(xcb, "xcb_dri3_buffers_from_pixmap_offsets");
    if (!get || !ask_version || !version || !ask || !answer || !files || !strides || !offsets)
        return;
    void *own = get(display);
    uint32_t *found = version(own, ask_version(own, 1, 2), NULL);
    // The answer has the version after its header.
    if (found && (found[2] > 1 || found[3] >= 2))
        connection = own;
    free(found);
}

static void *import(void *display, buffers *all) {
    int *file = files(connection, all);
    void *image = NULL;
    if (all->planes == 1 && all->bits == 32) {
        const int32_t about[] = {
            EGL_WIDTH, all->width,
            EGL_HEIGHT, all->height,
            EGL_LINUX_DRM_FOURCC_EXT, all->depth == 32 ? DRM_FORMAT_ARGB8888 : DRM_FORMAT_XRGB8888,
            EGL_DMA_BUF_PLANE0_FD_EXT, file[0],
            EGL_DMA_BUF_PLANE0_OFFSET_EXT, (int32_t)offsets(all)[0],
            EGL_DMA_BUF_PLANE0_PITCH_EXT, (int32_t)strides(all)[0],
            EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT, (int32_t)all->modifier,
            EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT, (int32_t)(all->modifier >> 32),
            EGL_NONE,
        };
        image = driver_creates(display, NULL, EGL_LINUX_DMA_BUF_EXT, NULL, about);
    }
    for (int plane = 0; plane < all->planes; plane++)
        close(file[plane]);
    return image;
}

// Without a picture from here, GNOME copies the window through the main memory.
static void *create(void *display, void *context, unsigned from, void *what, const int32_t *about) {
    if (from != EGL_NATIVE_PIXMAP_KHR || !connection)
        return driver_creates(display, context, from, what, about);
    void *mistake = NULL;
    buffers *all = answer(connection, ask(connection, (uint32_t)(uintptr_t)what), &mistake);
    void *image = all ? import(display, all) : NULL;
    free(mistake);
    free(all);
    return image;
}

static void *get(unsigned platform, void *display, const void *about) {
    // GNOME has read it by now, and the programs that it starts don't need it.
    unsetenv("COGL_DRIVER");
    if (platform == EGL_PLATFORM_X11_KHR && display && !connection)
        connect_to(display);
    return driver_gets(platform, display, about);
}

__attribute__((constructor)) static void start(void) {
    // Only then GNOME uses EGL on X11. With GLX, the driver can't do any of this.
    if (is_gnome())
        setenv("COGL_DRIVER", "gles2", 0);
}

__attribute__((visibility("default"))) const char *eglQueryString(void *display, int32_t what) {
    static char *all;
    const char *(*query)(void *, int32_t) = dlsym(RTLD_NEXT, "eglQueryString");
    const char *known = query ? query(display, what) : NULL;
    if (!connection || !display || what != EGL_EXTENSIONS || !known || strstr(known, NAME))
        return known;
    if (!all && asprintf(&all, "%s " NAME, known) < 0)
        all = NULL;
    return all ? all : known;
}

__attribute__((visibility("default"))) void *eglGetProcAddress(const char *name) {
    void *(*find)(const char *) = dlsym(RTLD_NEXT, "eglGetProcAddress");
    void *found = find ? find(name) : NULL;
    if (!found || !is_gnome())
        return found;
    if (strcmp(name, "eglCreateImageKHR") == 0) {
        driver_creates = found;
        return create;
    }
    if (strcmp(name, "eglGetPlatformDisplay") == 0 || strcmp(name, "eglGetPlatformDisplayEXT") == 0) {
        driver_gets = found;
        return get;
    }
    return found;
}

// GNOME 3.32, as in Rocky Linux 8, looks for a name that only packages for developers have, and doesn't
// start without it. Any program may call this, also one that has GLib only for itself.
__attribute__((visibility("default"))) void *g_module_open(const char *name, int how) {
    static void *(*open)(const char *, int);
    if (!open)
        open = dlsym(RTLD_NEXT, "g_module_open");
    if (!open) {
        void *library = dlopen("libgmodule-2.0.so.0", RTLD_LAZY | RTLD_NOLOAD);
        open = library ? dlsym(library, "g_module_open") : NULL;
    }
    void *found = open ? open(name, how) : NULL;
    if (!found && open && name && is_gnome() && strcmp(name, "libGLESv2.so") == 0)
        found = open("libGLESv2.so.2", how);
    return found;
}

// The driver's library shows what GNOME has drawn with this. Xwayland would keep it until the next beat of
// a screen that isn't there, for up to a 60th of a second. Fae has its own rhythm.
__attribute__((visibility("default"))) cookie
xcb_present_pixmap(void *to, uint32_t window, uint32_t pixmap, uint32_t serial, uint32_t valid,
                   uint32_t update, int16_t x, int16_t y, uint32_t crtc, uint32_t wait, uint32_t idle,
                   uint32_t options, uint64_t target, uint64_t divisor, uint64_t remainder,
                   uint32_t count, const void *notifies) {
    static cookie (*present)(void *, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t, int16_t, int16_t,
                             uint32_t, uint32_t, uint32_t, uint32_t, uint64_t, uint64_t, uint64_t,
                             uint32_t, const void *);
    if (!present)
        present = dlsym(dlopen("libxcb-present.so.0", RTLD_NOW), "xcb_present_pixmap");
    if (is_gnome()) {
        options |= PRESENT_OPTION_ASYNC;
        target = divisor = remainder = 0;
    }
    return present(to, window, pixmap, serial, valid, update, x, y, crtc, wait, idle, options, target,
                   divisor, remainder, count, notifies);
}
