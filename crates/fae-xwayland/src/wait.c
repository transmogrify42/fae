// Makes Xwayland wait until the GPU has drawn a picture before GNOME hears of it. See README.md.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdlib.h>
#include <string.h>

#define PRELOAD "LD_PRELOAD"

// Xwayland calls OpenGL through these. Other programs may not have them.
extern __attribute__((weak)) void (*epoxy_glFlush)(void);
extern __attribute__((weak)) void (*epoxy_glFinish)(void);

static char own_path[4096];

static void wait_for_gpu(void) {
    epoxy_glFinish();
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
