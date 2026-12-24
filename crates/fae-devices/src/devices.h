// What the parts of the library share.

#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/sysmacros.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#define PUBLIC __attribute__((visibility("default")))

#define COUNT(list) (sizeof(list) / sizeof *(list))

// Calls the function with this name that would have been called without this library.
#define NEXT(name, ...)                                                                         \
    ({                                                                                          \
        static __typeof__(&name) next;                                                          \
        if (!next)                                                                              \
            next = (__typeof__(&name))dlsym(RTLD_NEXT, #name);                                  \
        next(__VA_ARGS__);                                                                      \
    })

// The function with this name in a library that the program uses. Programs can load it from a part of
// theirs, and then nothing else finds it by the name alone.
void *function_in(const char *library, const char *name);

#define FROM(library, name, ...)                                                                \
    ({                                                                                          \
        static __typeof__(&name) next;                                                          \
        if (!next)                                                                              \
            next = (__typeof__(&name))function_in(library, #name);                                     \
        next(__VA_ARGS__);                                                                      \
    })

static inline int fail(int reason) {
    errno = reason;
    return -1;
}

// How a device calls itself.
struct about {
    uint16_t vendor, product, version;
    const char *name;
};

// The numbers that the kernel would give it, or zero if it is none of Fae's.
dev_t device_of(const char *path);

// Opens a device: a connection to Fae with the flags of a file.
int connect_to(const struct sockaddr_un *address, int flags);

void prepare_camera(void);
bool is_camera(const char *path);
// How this folder calls it, or null if it isn't one that has cameras.
const char *camera_name_in(const char *folder);
// The number in the device's name.
int camera_number(void);
int open_camera(int flags);
bool is_open_camera(int fd);
// Return whether this is a camera, and if so, what the program gets for the call.
bool control_camera(int fd, uint32_t request, void *about, int *result);
bool map_camera(int fd, int *file);

struct about about_camera(void);

// The most at once.
enum { GAMEPADS = 16 };

void prepare_gamepads(void);
// The number in the device's name, or minus one if this is none, or it isn't there.
int gamepad_number(const char *path);
int open_gamepad(int number, bool is_old, int flags);
struct about about_gamepad(void);
// Which ones there are. Returns how many.
int list_gamepads(int numbers[GAMEPADS]);
// The number that a gamepad has in the older kind of name, such as /dev/input/js0.
int js_number(int number);
// Wakes whoever waits for the file when there are others.
void watch_gamepads(int inotify);
bool control_gamepad(int fd, uint32_t request, void *about, int *result);
// Where the names of the gamepads are, if the program looks where devices are.
const char *gamepad_folder(const char *path);
