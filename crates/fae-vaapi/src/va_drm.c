// The way into libva for programs that name a render device, like Chrome. libva's own needs
// libdrm and chooses between drivers. This one always takes the one that Fae brings.

#include "sysdeps.h"
#include "va_backend.h"
#include "va_drmcommon.h"
#include "va_internal.h"

#include <sys/stat.h>
#include <sys/sysmacros.h>

static void destroy(VADisplayContextP display) {
    if (!display)
        return;
    free(display->pDriverContext->drm_state);
    free(display->pDriverContext);
    free(display);
}

static VAStatus driver_names(VADisplayContextP display, char **names, unsigned *count) {
    struct drm_state *state = display->pDriverContext->drm_state;
    state->auth_type = VA_DRM_AUTH_CUSTOM;
    if (*count == 0 || !(names[0] = strdup("nvidia")))
        return VA_STATUS_ERROR_ALLOCATION_FAILED;
    *count = 1;
    return VA_STATUS_SUCCESS;
}

__attribute__((visibility("default"))) VADisplay vaGetDisplayDRM(int fd) {
    // Linux numbers graphics devices with major 226, and render devices from minor 128.
    struct stat file;
    if (fstat(fd, &file) || !S_ISCHR(file.st_mode) || major(file.st_rdev) != 226 ||
        minor(file.st_rdev) < 128)
        return NULL;
    struct drm_state *state = calloc(1, sizeof *state);
    VADisplayContextP display = va_newDisplayContext();
    VADriverContextP driver = display ? va_newDriverContext(display) : NULL;
    if (!state || !driver) {
        free(state);
        free(display);
        free(driver);
        return NULL;
    }
    state->fd = fd;
    driver->display_type = VA_DISPLAY_DRM_RENDERNODES;
    driver->drm_state = state;
    display->vaDestroy = destroy;
    display->vaGetDriverNames = driver_names;
    return display;
}
