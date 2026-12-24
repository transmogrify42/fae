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
            next = (__typeof__(&name))function_in(library, #name);                              \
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
int connect_to(const struct sockaddr_un *address, int type, int flags);

// Gets some bytes, and the file that may come with them. `flags` is as for opening files.
ssize_t receive_with_file(int fd, void *bytes, size_t length, int *file, int flags);

// Where libudev says that Fae's devices are.
#define OWN_PLACE "/sys/devices/fae/"

// Devices that come and go. Fae keeps a file for each one in a folder, called like the device, and
// answers for all of them on one socket.
struct offered {
    // The name without its number.
    const char *name;
    // Empty if there are none.
    char folder[256];
    struct sockaddr_un address;
    // Whether this program has ever opened one.
    atomic_bool has_opened;
};

// The number that Fae gives the first one in its name, and the most at once.
enum { FIRST = 500, MOST = 16 };

// The environment says where they are.
void prepare_offered(struct offered *all, const char *variable);
bool is_offered(struct offered *all, int number);
// Returns how many there are.
int list_offered(struct offered *all, int numbers[MOST]);
int open_offered(struct offered *all, int type, int flags);
// Whether this file is an open one.
bool belongs_to(struct offered *all, int fd);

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

extern struct offered gamepads;
void prepare_gamepads(void);
// The number in the device's name, or minus one if this is none, or it isn't there.
int gamepad_number(const char *path);
int open_gamepad(int number, bool is_old, int flags);
struct about about_gamepad(void);
// The number that a gamepad has in the older kind of name, such as /dev/input/js0.
int js_number(int number);
bool control_gamepad(int fd, uint32_t request, void *about, int *result);
// Where the names of the gamepads are, if the program looks where devices are.
const char *gamepad_folder(const char *path);

extern struct offered serial_ports;
void prepare_serial_ports(void);
// The number in the device's name, or minus one if this is none, or it isn't there.
int serial_number(const char *path);
int open_serial_port(int number, int flags);
// The name is only there until the next call.
struct about about_serial_port(int number);
bool control_serial_port(int fd, uint32_t request, void *about, int *result,
                         int (*next)(int, unsigned long, ...));

extern struct offered usb_devices;
void prepare_usb(void);
// The number in the device's name, or minus one if this is none, or it isn't there.
int usb_number(const char *path);
// Its number on the bus.
int usb_address(int number);
dev_t usb_device(int number);
// What to add to this folder, which may have a place for the address, or null.
const char *usb_name_in(const char *folder);
// Where Fae has the file with this path if that is about one, and otherwise the same path. It is only
// there until the next call.
const char *usb_place(const char *path);
// Where the link leads that the system has for a device's numbers, or an empty text.
void usb_link(const char *path, char place[64]);
// The device whose file this is, or zero. Programs open it only to read what the device says about
// itself.
dev_t usb_device_of(mode_t mode, dev_t disk, ino_t file);
int open_usb(int number, int flags);
void close_usb(int fd);
bool control_usb(int fd, uint32_t request, void *about, int *result);

extern struct offered keys;
void prepare_keys(void);
// The number in the device's name, or minus one if this is none, or it isn't there.
int key_number(const char *path);
int open_key(int number, int flags);
struct about about_key(void);
bool control_key(int fd, uint32_t request, void *about, int *result);
// What the kernel would say about one in `/sys`, in a file of its own. Minus one if this is something
// else.
int open_about_key(const char *path);
// What is in the file with this name there, or null.
const char *key_property(const char *name);
