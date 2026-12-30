// Lets GNOME know when the GPU has drawn a picture of Xwayland, or makes Xwayland wait for that. See README.md.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/dma-buf.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#define PRELOAD "LD_PRELOAD"
// Fae sets it if the desktop waits for the fences of pictures.
#define FENCES "FAE_XWAYLAND_FENCES"

// Xwayland calls OpenGL through these. Other programs may not have them.
extern __attribute__((weak)) void (*epoxy_glFlush)(void);
extern __attribute__((weak)) void (*epoxy_glFinish)(void);

extern __attribute__((weak)) void *epoxy_eglGetProcAddress;

static char own_path[4096];
static int uses_fences;

static void wait_for_gpu(void) {
    epoxy_glFinish();
}

// What the GPU still has to do, as a file. -1 if the driver can't say.
static int fence_of_gpu(void) {
    enum { NATIVE_FENCE = 0x3144 };
    static void *(*display)(void), *(*create)(void *, unsigned, const int *);
    static int (*duplicate)(void *, void *);
    static unsigned (*destroy)(void *, void *);
    static int looked;
    if (!looked) {
        looked = 1;
        void *(*find)(const char *) = &epoxy_eglGetProcAddress ? epoxy_eglGetProcAddress : NULL;
        if (find) {
            display = find("eglGetCurrentDisplay");
            create = find("eglCreateSyncKHR");
            duplicate = find("eglDupNativeFenceFDANDROID");
            destroy = find("eglDestroySyncKHR");
        }
    }
    if (!display || !create || !duplicate || !destroy || !display())
        return -1;
    void *sync = create(display(), NATIVE_FENCE, NULL);
    if (!sync)
        return -1;
    // The fence is only there once its commands are on their way.
    epoxy_glFlush();
    int fence = duplicate(display(), sync);
    destroy(display(), sync);
    return fence;
}

// The memory of Xwayland's pictures, by the object that GNOME knows them by.
struct picture {
    void *object;
    int memory;
    struct picture *next;
};
static struct picture *pictures;

static struct picture **find_picture(void *object) {
    struct picture **at = &pictures;
    while (*at && (*at)->object != object)
        at = &(*at)->next;
    return at;
}

static void remember(void *object, int memory) {
    struct picture *one = malloc(sizeof *one);
    if (!one || memory < 0) {
        free(one);
        return;
    }
    *one = (struct picture){object, memory, pictures};
    pictures = one;
}

static void forget(void *object) {
    struct picture **at = find_picture(object), *one = *at;
    if (!one)
        return;
    *at = one->next;
    close(one->memory);
    free(one);
}

static void hand_over(void *buffer) {
    struct picture *one = *find_picture(buffer);
    if (!one)
        return;
    struct dma_buf_import_sync_file fence = {.flags = DMA_BUF_SYNC_WRITE, .fd = fence_of_gpu()};
    int is_done = fence.fd >= 0 && ioctl(one->memory, DMA_BUF_IOCTL_IMPORT_SYNC_FILE, &fence) == 0;
    static int has_said;
    if (!has_said) {
        has_said = 1;
        fprintf(stderr, "Fae: pictures of Xwayland %s\n", is_done ? "have fences" : "have no fences, so it waits");
    }
    if (fence.fd >= 0)
        close(fence.fd);
    if (!is_done)
        wait_for_gpu();
}

struct wl_proxy;
struct wl_interface;
extern __attribute__((weak)) const char *wl_proxy_get_class(struct wl_proxy *);

// Everything that Xwayland tells GNOME goes through this function of libwayland.
__attribute__((visibility("default"))) struct wl_proxy *
wl_proxy_marshal_flags(struct wl_proxy *proxy, uint32_t request, const struct wl_interface *interface,
                       uint32_t version, uint32_t flags, ...) {
    typedef struct wl_proxy *marshal(struct wl_proxy *, uint32_t, const struct wl_interface *, uint32_t, uint32_t, ...);
    static marshal *real;
    if (!real)
        real = (marshal *)dlsym(RTLD_NEXT, "wl_proxy_marshal_flags");
    // Requests have only whole numbers and pointers, and each takes one place. No request has more than these.
    enum { MOST = 20 };
    void *a[MOST];
    va_list all;
    va_start(all, flags);
    for (int i = 0; i < MOST; i++)
        a[i] = va_arg(all, void *);
    va_end(all);

    const char *kind = uses_fences ? wl_proxy_get_class(proxy) : "";
    int is_params = strcmp(kind, "zwp_linux_buffer_params_v1") == 0;
    enum { DESTROY = 0, ADD = 1, CREATE_IMMED = 3, ATTACH = 1 };
    // The parts of a picture share their memory with NVIDIA's driver, so the first is enough.
    if (is_params && request == ADD && (uint32_t)(uintptr_t)a[1] == 0)
        remember(proxy, fcntl((int)(intptr_t)a[0], F_DUPFD_CLOEXEC, 0));
    else if (strcmp(kind, "wl_surface") == 0 && request == ATTACH && a[0])
        hand_over(a[0]);
    else if (request == DESTROY && (is_params || strcmp(kind, "wl_buffer") == 0))
        forget(proxy);
    struct picture *made = is_params && request == CREATE_IMMED ? *find_picture(proxy) : NULL;

    struct wl_proxy *new = real(proxy, request, interface, version, flags, a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7],
                                a[8], a[9], a[10], a[11], a[12], a[13], a[14], a[15], a[16], a[17], a[18], a[19]);
    if (made)
        made->object = new;
    return new;
}

static int is_xwayland(const char *path) {
    const char *name = strrchr(path, '/');
    return strcmp(name ? name + 1 : path, "Xwayland") == 0;
}

// Fae puts this library first, before what someone else may have there.
static void leave_environment(void) {
    const char *all = getenv(PRELOAD);
    size_t length = strlen(own_path);
    if (!all || strncmp(all, own_path, length) != 0)
        return;
    if (all[length] == ':') {
        char *others = strdup(all + length + 1);
        if (others)
            setenv(PRELOAD, others, 1);
        free(others);
    } else if (all[length] == '\0') {
        unsetenv(PRELOAD);
    }
}

__attribute__((constructor)) static void start(void) {
    Dl_info info;
    if (!dladdr((void *)start, &info) || strlen(info.dli_fname) >= sizeof own_path)
        return;
    strcpy(own_path, info.dli_fname);
    leave_environment();
    if (is_xwayland(program_invocation_name) && &epoxy_glFlush && &epoxy_glFinish) {
        // The driver sleeps while it waits. Otherwise it keeps a CPU core busy.
        setenv("__GL_YIELD", "USLEEP", 0);
        uses_fences = getenv(FENCES) && &wl_proxy_get_class;
        if (!uses_fences)
            epoxy_glFlush = wait_for_gpu;
    }
}

// GNOME starts Xwayland with this function of GLib.
__attribute__((visibility("default"))) void *
g_subprocess_launcher_spawnv(void *launcher, const char *const *command, void **error) {
    void *(*spawn)(void *, const char *const *, void **) = dlsym(RTLD_NEXT, "g_subprocess_launcher_spawnv");
    void (*set)(void *, const char *, const char *, int) = dlsym(RTLD_NEXT, "g_subprocess_launcher_setenv");
    if (set && own_path[0] && command && command[0] && is_xwayland(command[0])) {
        set(launcher, PRELOAD, own_path, 1);
    }
    return spawn(launcher, command, error);
}
