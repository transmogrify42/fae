// Programs in the desktop load this before the C library. For the devices that Fae offers, it talks
// to Fae. Everything else goes on to the C library.

#include "devices.h"
#include <sys/inotify.h>

// The kernel's numbers for cameras and for keyboards, mice and the like.
enum { VIDEO = 81, INPUT = 13 };

__attribute__((constructor)) static void prepare(void) {
    prepare_camera();
    prepare_gamepads();
}

int connect_to(const struct sockaddr_un *address, int flags) {
    int how = SOCK_STREAM | (flags & O_CLOEXEC ? SOCK_CLOEXEC : 0);
    int fd = socket(AF_UNIX, how, 0);
    if (fd < 0)
        return fd;
    if (connect(fd, (const struct sockaddr *)address, sizeof *address) < 0) {
        syscall(SYS_close, fd);
        return fail(ENODEV);
    }
    if (flags & O_NONBLOCK)
        fcntl(fd, F_SETFL, O_NONBLOCK);
    return fd;
}

void *function_in(const char *library, const char *name) {
    void *loaded = NEXT(dlopen, library, RTLD_LAZY);
    return loaded ? dlsym(loaded, name) : NULL;
}

// The headers promise that paths are never null, but Rust programs try the C library with that.
// This makes the compiler forget the promise.
static bool is_device_path(const char *path) {
    __asm__("" : "+r"(path));
    return path && strncmp(path, "/dev/", 5) == 0;
}

dev_t device_of(const char *path) {
    if (!is_device_path(path))
        return 0;
    if (is_camera(path))
        return makedev(VIDEO, camera_number());
    int number = gamepad_number(path);
    if (number < 0)
        return 0;
    // The older kind has numbers of its own.
    bool is_old = strncmp(path, "/dev/input/js", 13) == 0;
    return makedev(INPUT, is_old ? js_number(number) : 64 + number);
}

static bool open_own(const char *path, int flags, int *fd) {
    if (!is_device_path(path))
        return false;
    int number = -1;
    if (!is_camera(path) && (number = gamepad_number(path)) < 0)
        return false;
    bool is_old = strncmp(path, "/dev/input/js", 13) == 0;
    *fd = number < 0 ? open_camera(flags) : open_gamepad(number, is_old, flags);
    return true;
}

// Some programs keep the request in a number with a sign.
static bool control(int fd, unsigned long request, void *about, int *result) {
    return control_camera(fd, (uint32_t)request, about, result) ||
           control_gamepad(fd, (uint32_t)request, about, result);
}

PUBLIC int ioctl(int fd, unsigned long request, ...) {
    va_list rest;
    va_start(rest, request);
    void *about = va_arg(rest, void *);
    va_end(rest);
    int result;
    return control(fd, request, about, &result) ? result : NEXT(ioctl, fd, request, about);
}

// Programs that load libudev themselves get this library instead, which passes on what isn't about
// Fae's devices.
__attribute__((noinline)) static void *open_udev(const char *name, int how) {
    Dl_info about;
    // Only if the real one is there.
    if (!NEXT(dlopen, name, how) || !dladdr(open_udev, &about))
        return NULL;
    return NEXT(dlopen, about.dli_fname, how);
}

// The C library looks at who has called this, so the compiler has to make the last call a jump.
PUBLIC void *dlopen(const char *name, int how) {
    if (name && strncmp(name, "libudev.so", 10) == 0)
        return open_udev(name, how);
    return NEXT(dlopen, name, how);
}

// Memory allocators call this before anything else works, so it can't look for the next one.
static void *map(void *place, size_t length, int access, int flags, int fd, off64_t offset) {
    if (!(flags & MAP_ANONYMOUS))
        map_camera(fd, &fd);
    return (void *)syscall(SYS_mmap, place, length, access, flags, fd, offset);
}

PUBLIC void *mmap(void *place, size_t length, int access, int flags, int fd, off_t offset) {
    return map(place, length, access, flags, fd, offset);
}

PUBLIC void *mmap64(void *place, size_t length, int access, int flags, int fd, off64_t offset) {
    return map(place, length, access, flags, fd, offset);
}

#define OPEN(CALL, name, ...)                                                                   \
    mode_t mode = 0;                                                                            \
    if (flags & O_CREAT || (flags & O_TMPFILE) == O_TMPFILE) {                                  \
        va_list rest;                                                                           \
        va_start(rest, flags);                                                                  \
        mode = va_arg(rest, mode_t);                                                            \
        va_end(rest);                                                                           \
    }                                                                                           \
    int fd;                                                                                     \
    return open_own(path, flags, &fd) ? fd : CALL(name, __VA_ARGS__, mode)

PUBLIC int open(const char *path, int flags, ...) {
    OPEN(NEXT, open, path, flags);
}

PUBLIC int open64(const char *path, int flags, ...) {
    OPEN(NEXT, open64, path, flags);
}

PUBLIC int openat(int folder, const char *path, int flags, ...) {
    OPEN(NEXT, openat, folder, path, flags);
}

PUBLIC int openat64(int folder, const char *path, int flags, ...) {
    OPEN(NEXT, openat64, folder, path, flags);
}

// Programs call these when they were built with extra checks.
int __open_2(const char *path, int flags);
int __open64_2(const char *path, int flags);

PUBLIC int __open_2(const char *path, int flags) {
    int fd;
    return open_own(path, flags, &fd) ? fd : NEXT(__open_2, path, flags);
}

PUBLIC int __open64_2(const char *path, int flags) {
    int fd;
    return open_own(path, flags, &fd) ? fd : NEXT(__open64_2, path, flags);
}

// A device that is always there stands in for them.
static const char *stand_in(const char *path) {
    return device_of(path) ? "/dev/null" : path;
}

PUBLIC int access(const char *path, int how) {
    return NEXT(access, stand_in(path), how);
}

PUBLIC int faccessat(int folder, const char *path, int how, int flags) {
    return NEXT(faccessat, folder, stand_in(path), how, flags);
}

#define STAT(name, ...)                                                                         \
    int result = NEXT(name, __VA_ARGS__);                                                       \
    dev_t device = result == 0 ? device_of(path) : 0;                                           \
    if (device)                                                                                 \
        about->st_rdev = device;                                                                \
    return result

PUBLIC int stat(const char *path, struct stat *about) {
    STAT(stat, stand_in(path), about);
}

PUBLIC int stat64(const char *path, struct stat64 *about) {
    STAT(stat64, stand_in(path), about);
}

PUBLIC int lstat(const char *path, struct stat *about) {
    STAT(lstat, stand_in(path), about);
}

PUBLIC int lstat64(const char *path, struct stat64 *about) {
    STAT(lstat64, stand_in(path), about);
}

PUBLIC int fstatat(int folder, const char *path, struct stat *about, int flags) {
    STAT(fstatat, folder, stand_in(path), about, flags);
}

PUBLIC int fstatat64(int folder, const char *path, struct stat64 *about, int flags) {
    STAT(fstatat64, folder, stand_in(path), about, flags);
}

PUBLIC int statx(int folder, const char *restrict path, int flags, unsigned int mask,
                 struct statx *restrict about) {
    int result = NEXT(statx, folder, stand_in(path), flags, mask, about);
    dev_t device = result == 0 ? device_of(path) : 0;
    if (device) {
        about->stx_rdev_major = major(device);
        about->stx_rdev_minor = minor(device);
    }
    return result;
}

// The names that these had in the C library before 2.33.
int __xstat(int version, const char *path, struct stat *about);
int __xstat64(int version, const char *path, struct stat64 *about);
int __lxstat(int version, const char *path, struct stat *about);
int __lxstat64(int version, const char *path, struct stat64 *about);
int __fxstatat(int version, int folder, const char *path, struct stat *about, int flags);
int __fxstatat64(int version, int folder, const char *path, struct stat64 *about, int flags);

PUBLIC int __xstat(int version, const char *path, struct stat *about) {
    STAT(__xstat, version, stand_in(path), about);
}

PUBLIC int __xstat64(int version, const char *path, struct stat64 *about) {
    STAT(__xstat64, version, stand_in(path), about);
}

PUBLIC int __lxstat(int version, const char *path, struct stat *about) {
    STAT(__lxstat, version, stand_in(path), about);
}

PUBLIC int __lxstat64(int version, const char *path, struct stat64 *about) {
    STAT(__lxstat64, version, stand_in(path), about);
}

PUBLIC int __fxstatat(int version, int folder, const char *path, struct stat *about, int flags) {
    STAT(__fxstatat, version, folder, stand_in(path), about, flags);
}

PUBLIC int __fxstatat64(int version, int folder, const char *path, struct stat64 *about, int flags) {
    STAT(__fxstatat64, version, folder, stand_in(path), about, flags);
}

// Lists the camera at the end of its folders, for one reader at a time.
static _Atomic(DIR *) listed;
static const char *_Atomic listed_name;
static atomic_bool is_listed;
// The computer has no cameras itself, so another folder is open, and nothing in it counts.
static atomic_bool is_alone;

PUBLIC DIR *opendir(const char *path) {
    DIR *folder = NEXT(opendir, gamepad_folder(path));
    const char *name = camera_name_in(path);
    if (!name)
        return folder;
    bool has_none = !folder && errno == ENOENT;
    if (has_none)
        folder = NEXT(opendir, "/");
    if (folder) {
        atomic_store(&listed_name, name);
        atomic_store(&is_listed, false);
        atomic_store(&is_alone, has_none);
        atomic_store(&listed, folder);
    }
    return folder;
}

PUBLIC int closedir(DIR *folder) {
    atomic_compare_exchange_strong(&listed, &(DIR *){folder}, NULL);
    return NEXT(closedir, folder);
}

PUBLIC void rewinddir(DIR *folder) {
    if (folder == atomic_load(&listed))
        atomic_store(&is_listed, false);
    NEXT(rewinddir, folder);
}

#define READ(name, type)                                                                        \
    int before = errno;                                                                         \
    struct type *entry = NEXT(name, folder);                                                    \
    while (entry && folder == atomic_load(&listed) && atomic_load(&is_alone))                   \
        entry = NEXT(name, folder);                                                             \
    if (entry || errno != before || folder != atomic_load(&listed) ||                           \
        atomic_exchange(&is_listed, true))                                                      \
        return entry;                                                                           \
    static struct type own = {.d_ino = 1, .d_reclen = sizeof own, .d_type = DT_CHR};            \
    snprintf(own.d_name, sizeof own.d_name, "%s", atomic_load(&listed_name));                   \
    return &own

PUBLIC struct dirent *readdir(DIR *folder) {
    READ(readdir, dirent);
}

PUBLIC struct dirent64 *readdir64(DIR *folder) {
    READ(readdir64, dirent64);
}

// The C library doesn't call `opendir` for these.
#define SCAN(name, type, read)                                                                  \
    if (!camera_name_in(path))                                                                  \
        return NEXT(name, gamepad_folder(path), entries, is_wanted, compare);                   \
    DIR *folder = opendir(path);                                                                \
    if (!folder)                                                                                \
        return -1;                                                                              \
    struct type **list = NULL, *entry;                                                          \
    int count = 0;                                                                              \
    while ((entry = read(folder))) {                                                            \
        if (is_wanted && !is_wanted(entry))                                                     \
            continue;                                                                           \
        list = realloc(list, (count + 1) * sizeof *list);                                       \
        list[count] = malloc(entry->d_reclen);                                                  \
        memcpy(list[count++], entry, entry->d_reclen);                                          \
    }                                                                                           \
    closedir(folder);                                                                           \
    if (compare && count)                                                                       \
        qsort(list, count, sizeof *list, (int (*)(const void *, const void *))compare);         \
    *entries = list;                                                                            \
    return count

PUBLIC int scandir(const char *path, struct dirent ***entries,
                   int (*is_wanted)(const struct dirent *),
                   int (*compare)(const struct dirent **, const struct dirent **)) {
    SCAN(scandir, dirent, readdir);
}

PUBLIC int scandir64(const char *path, struct dirent64 ***entries,
                     int (*is_wanted)(const struct dirent64 *),
                     int (*compare)(const struct dirent64 **, const struct dirent64 **)) {
    SCAN(scandir64, dirent64, readdir64);
}

// Programs wait there for new gamepads.
PUBLIC int inotify_add_watch(int fd, const char *path, uint32_t what) {
    return NEXT(inotify_add_watch, fd, gamepad_folder(path), what);
}

// Many programs use cameras through libv4l2, which asks the kernel without the C library.
#define REAL(name, ...) FROM("libv4l2.so.0", name, __VA_ARGS__)

int v4l2_open(const char *path, int flags, ...);
int v4l2_fd_open(int fd, int flags);
int v4l2_ioctl(int fd, unsigned long request, ...);
void *v4l2_mmap(void *place, size_t length, int access, int flags, int fd, int64_t offset);

PUBLIC int v4l2_open(const char *path, int flags, ...) {
    OPEN(REAL, v4l2_open, path, flags);
}

PUBLIC int v4l2_fd_open(int fd, int flags) {
    return is_open_camera(fd) ? fd : REAL(v4l2_fd_open, fd, flags);
}

PUBLIC int v4l2_ioctl(int fd, unsigned long request, ...) {
    va_list rest;
    va_start(rest, request);
    void *about = va_arg(rest, void *);
    va_end(rest);
    int result;
    return control(fd, request, about, &result) ? result : REAL(v4l2_ioctl, fd, request, about);
}

PUBLIC void *v4l2_mmap(void *place, size_t length, int access, int flags, int fd, int64_t offset) {
    return is_open_camera(fd) ? map(place, length, access, flags, fd, offset)
                              : REAL(v4l2_mmap, place, length, access, flags, fd, offset);
}
