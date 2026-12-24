// Programs in the desktop load this before the C library. For the devices that Fae offers, it talks
// to Fae. Everything else goes on to the C library.

#include "devices.h"
#include <sys/inotify.h>

// The kernel's numbers for cameras, for keyboards, mice and the like, for what programs talk to in
// its own language, and for serial ports.
enum { VIDEO = 81, INPUT = 13, HIDRAW = 240, SERIAL = 188 };

__attribute__((constructor)) static void prepare(void) {
    prepare_camera();
    prepare_gamepads();
    prepare_keys();
    prepare_serial_ports();
    prepare_usb();
}

ssize_t receive_with_file(int fd, void *bytes, size_t length, int *file, int flags) {
    union {
        char bytes[CMSG_SPACE(sizeof(int))];
        struct cmsghdr header;
    } more;
    struct iovec text = {bytes, length};
    struct msghdr message = {.msg_iov = &text,
                             .msg_iovlen = 1,
                             .msg_control = more.bytes,
                             .msg_controllen = sizeof more.bytes};
    ssize_t result;
    do
        result = recvmsg(fd, &message, flags & O_CLOEXEC ? MSG_CMSG_CLOEXEC : 0);
    while (result < 0 && errno == EINTR);
    struct cmsghdr *header = result > 0 ? CMSG_FIRSTHDR(&message) : NULL;
    if (file && header && header->cmsg_type == SCM_RIGHTS)
        memcpy(file, CMSG_DATA(header), sizeof *file);
    return result;
}

int connect_to(const struct sockaddr_un *address, int type, int flags) {
    int how = type | (flags & O_CLOEXEC ? SOCK_CLOEXEC : 0);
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

void prepare_offered(struct offered *all, const char *variable) {
    const char *text = getenv(variable);
    const char *socket = text ? strrchr(text, ':') : NULL;
    if (!socket || strlen(socket + 1) >= sizeof all->address.sun_path ||
        (size_t)(socket - text) >= sizeof all->folder)
        return;
    all->address.sun_family = AF_UNIX;
    strcpy(all->address.sun_path, socket + 1);
    memcpy(all->folder, text, socket - text);
}

bool is_offered(struct offered *all, int number) {
    if (!all->folder[0])
        return false;
    char file[sizeof all->folder + 32];
    snprintf(file, sizeof file, "%s/%s%d", all->folder, all->name, number);
    int before = errno;
    int result = NEXT(access, file, F_OK);
    errno = before;
    return result == 0;
}

int list_offered(struct offered *all, int numbers[MOST]) {
    int count = 0;
    for (int number = FIRST; number < FIRST + MOST; number++)
        if (is_offered(all, number))
            numbers[count++] = number;
    return count;
}

int open_offered(struct offered *all, int type, int flags) {
    int fd = connect_to(&all->address, type, flags);
    if (fd >= 0)
        atomic_store(&all->has_opened, true);
    return fd;
}

bool belongs_to(struct offered *all, int fd) {
    if (!atomic_load(&all->has_opened))
        return false;
    struct sockaddr_un other;
    socklen_t length = sizeof other;
    int before = errno;
    int result = getpeername(fd, (struct sockaddr *)&other, &length);
    errno = before;
    size_t start = offsetof(struct sockaddr_un, sun_path);
    return result == 0 && length > start && other.sun_family == AF_UNIX &&
           strncmp(other.sun_path, all->address.sun_path, length - start) == 0;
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
    int number = key_number(path);
    if (number >= 0)
        return makedev(HIDRAW, number);
    if ((number = serial_number(path)) >= 0)
        return makedev(SERIAL, number);
    if ((number = usb_number(path)) >= 0)
        return usb_device(number);
    if ((number = gamepad_number(path)) < 0)
        return 0;
    // The older kind has numbers of its own.
    bool is_old = strncmp(path, "/dev/input/js", 13) == 0;
    return makedev(INPUT, is_old ? js_number(number) : 64 + number);
}

// Where the file really is.
static const char *place_of(const char *path) {
    __asm__("" : "+r"(path));
    return path ? usb_place(path) : path;
}

static bool open_own(const char *path, int flags, int *fd) {
    if (!is_device_path(path))
        return (*fd = open_about_key(path)) >= 0;
    int number;
    if (is_camera(path))
        *fd = open_camera(flags);
    else if ((number = key_number(path)) >= 0)
        *fd = open_key(number, flags);
    else if ((number = serial_number(path)) >= 0)
        *fd = open_serial_port(number, flags);
    else if ((flags & O_ACCMODE) != O_RDONLY && (number = usb_number(path)) >= 0)
        *fd = open_usb(number, flags);
    else if ((number = gamepad_number(path)) >= 0)
        *fd = open_gamepad(number, strncmp(path, "/dev/input/js", 13) == 0, flags);
    else
        return false;
    return true;
}

// Some programs keep the request in a number with a sign.
static bool control(int fd, unsigned long request, void *about, int *result,
                    int (*next)(int, unsigned long, ...)) {
    return control_camera(fd, (uint32_t)request, about, result) ||
           control_gamepad(fd, (uint32_t)request, about, result) ||
           control_key(fd, (uint32_t)request, about, result) ||
           control_usb(fd, (uint32_t)request, about, result) ||
           control_serial_port(fd, (uint32_t)request, about, result, next);
}

PUBLIC int ioctl(int fd, unsigned long request, ...) {
    va_list rest;
    va_start(rest, request);
    void *about = va_arg(rest, void *);
    va_end(rest);
    static int (*next)(int, unsigned long, ...);
    if (!next)
        next = dlsym(RTLD_NEXT, "ioctl");
    int result;
    return control(fd, request, about, &result, next) ? result : next(fd, request, about);
}

// The C library doesn't call `open` for these.
#define OPEN_STREAM(name)                                                                       \
    int fd = open_about_key(path);                                                              \
    return fd < 0 ? NEXT(name, place_of(path), how) : fdopen(fd, "r")

PUBLIC FILE *fopen(const char *path, const char *how) {
    OPEN_STREAM(fopen);
}

PUBLIC FILE *fopen64(const char *path, const char *how) {
    OPEN_STREAM(fopen64);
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
    if (open_own(path, flags, &fd))                                                             \
        return fd;                                                                              \
    path = place_of(path);                                                                      \
    return CALL(name, __VA_ARGS__, mode)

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
    return open_own(path, flags, &fd) ? fd : NEXT(__open_2, place_of(path), flags);
}

PUBLIC int __open64_2(const char *path, int flags) {
    int fd;
    return open_own(path, flags, &fd) ? fd : NEXT(__open64_2, place_of(path), flags);
}

// A device that is always there stands in for them.
static const char *stand_in(const char *path) {
    return device_of(path) ? "/dev/null" : place_of(path);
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

// Some programs make sure that what they have opened is a device.
#define STAT_OPEN(name, ...)                                                                    \
    int result = NEXT(name, __VA_ARGS__);                                                       \
    dev_t usb = result ? 0 : usb_device_of(about->st_mode, about->st_dev, about->st_ino);       \
    if (usb)                                                                                    \
        about->st_rdev = usb;                                                                   \
    if (usb || (result == 0 && belongs_to(&keys, fd)))                                          \
        about->st_mode = (about->st_mode & ~S_IFMT) | S_IFCHR;                                  \
    return result

PUBLIC int fstat(int fd, struct stat *about) {
    STAT_OPEN(fstat, fd, about);
}

PUBLIC int fstat64(int fd, struct stat64 *about) {
    STAT_OPEN(fstat64, fd, about);
}

int __fxstat(int version, int fd, struct stat *about);
int __fxstat64(int version, int fd, struct stat64 *about);

PUBLIC int __fxstat(int version, int fd, struct stat *about) {
    STAT_OPEN(__fxstat, version, fd, about);
}

PUBLIC int __fxstat64(int version, int fd, struct stat64 *about) {
    STAT_OPEN(__fxstat64, version, fd, about);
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

// What Fae adds to this folder, one after the other. False if there is no more.
static bool name_in(const char *folder, int index, char name[32]) {
    int numbers[MOST];
    const char *camera = camera_name_in(folder);
    if (camera && index-- == 0) {
        snprintf(name, 32, "%s", camera);
        return true;
    }
    const char *usb = usb_name_in(folder);
    if (usb) {
        int count = list_offered(&usb_devices, numbers);
        // The bus is only once in its folder.
        if (index >= count || (index > 0 && !strchr(usb, '%')))
            return false;
        snprintf(name, 32, usb, usb_address(numbers[index]));
        return true;
    }
    bool is_all = folder && strncmp(folder, "/dev", 4) == 0 && !folder[4 + (folder[4] == '/')];
    if (!is_all || index >= list_offered(&serial_ports, numbers))
        return false;
    snprintf(name, 32, "%s%d", serial_ports.name, numbers[index]);
    return true;
}

// Lists them at the end of the folder, for one reader at a time.
static _Atomic(DIR *) listed;
static char listed_folder[32];
static atomic_int listed_count;
// The computer has no cameras itself, so another folder is open, and nothing in it counts.
static atomic_bool is_alone;

PUBLIC DIR *opendir(const char *path) {
    const char *place = place_of(path);
    DIR *folder = NEXT(opendir, place == path ? gamepad_folder(path) : place);
    char name[32];
    if (place != path || !name_in(path, 0, name))
        return folder;
    bool has_none = !folder && errno == ENOENT;
    if (has_none)
        folder = NEXT(opendir, "/");
    if (folder) {
        snprintf(listed_folder, sizeof listed_folder, "%s", path);
        atomic_store(&listed_count, 0);
        atomic_store(&is_alone, has_none);
        atomic_store(&listed, folder);
    }
    return folder;
}

// Programs with an older library, or their own copy of it, don't look at the variable with the socket
// of what they have 3D mice from.
PUBLIC int connect(int fd, const struct sockaddr *to, socklen_t length) {
    static const char USUAL[] = "/var/run/spnav.sock";
    const struct sockaddr_un *local = (const struct sockaddr_un *)to;
    const char *own;
    struct sockaddr_un address = {.sun_family = AF_UNIX};
    if (!to || to->sa_family != AF_UNIX ||
        length < offsetof(struct sockaddr_un, sun_path) + sizeof USUAL ||
        strncmp(local->sun_path, USUAL, sizeof USUAL) != 0 || !(own = getenv("SPNAV_SOCKET")) ||
        strlen(own) >= sizeof address.sun_path)
        return NEXT(connect, fd, to, length);
    strcpy(address.sun_path, own);
    return NEXT(connect, fd, (struct sockaddr *)&address, sizeof address);
}

// Programs find a USB device's name by its numbers.
static bool read_own_link(const char *path, char *to, size_t size, ssize_t *result) {
    char place[64];
    usb_link(path, place);
    *result = strnlen(place, size);
    memcpy(to, place, *result);
    return place[0];
}

PUBLIC ssize_t readlink(const char *path, char *to, size_t size) {
    ssize_t result;
    return read_own_link(path, to, size, &result) ? result : NEXT(readlink, path, to, size);
}

PUBLIC ssize_t __readlink_chk(const char *path, char *to, size_t size, size_t all) {
    ssize_t result;
    return read_own_link(path, to, size, &result) ? result
                                                  : NEXT(__readlink_chk, path, to, size, all);
}

// USB devices have a connection next to the program's file.
PUBLIC int close(int fd) {
    close_usb(fd);
    return NEXT(close, fd);
}

PUBLIC int closedir(DIR *folder) {
    atomic_compare_exchange_strong(&listed, &(DIR *){folder}, NULL);
    return NEXT(closedir, folder);
}

PUBLIC void rewinddir(DIR *folder) {
    if (folder == atomic_load(&listed))
        atomic_store(&listed_count, 0);
    NEXT(rewinddir, folder);
}

#define READ(name, type)                                                                        \
    int before = errno;                                                                         \
    struct type *entry = NEXT(name, folder);                                                    \
    while (entry && folder == atomic_load(&listed) && atomic_load(&is_alone))                   \
        entry = NEXT(name, folder);                                                             \
    static struct type own = {.d_ino = 1, .d_reclen = sizeof own, .d_type = DT_UNKNOWN};        \
    if (entry || errno != before || folder != atomic_load(&listed) ||                           \
        !name_in(listed_folder, atomic_fetch_add(&listed_count, 1), own.d_name))                \
        return entry;                                                                           \
    return &own

PUBLIC struct dirent *readdir(DIR *folder) {
    READ(readdir, dirent);
}

PUBLIC struct dirent64 *readdir64(DIR *folder) {
    READ(readdir64, dirent64);
}

// The C library doesn't call `opendir` for these.
#define SCAN(name, type, read)                                                                  \
    const char *place = place_of(path);                                                         \
    if (place != path || !name_in(path, 0, (char[32]){0}))                                      \
        return NEXT(name, place == path ? gamepad_folder(path) : place, entries, is_wanted,     \
                    compare);                                                                   \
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
    return control(fd, request, about, &result, ioctl)
               ? result
               : REAL(v4l2_ioctl, fd, request, about);
}

PUBLIC void *v4l2_mmap(void *place, size_t length, int access, int flags, int fd, int64_t offset) {
    return is_open_camera(fd) ? map(place, length, access, flags, fd, offset)
                              : REAL(v4l2_mmap, place, length, access, flags, fd, offset);
}
