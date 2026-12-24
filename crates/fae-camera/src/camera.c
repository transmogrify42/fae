// Programs in the desktop load this before the C library. For the one device that FAE_CAMERA
// names, it answers like the kernel's driver for cameras does, and the pictures come from Fae's
// socket. Everything else goes on to the C library.
//
// The device is really the socket, so programs can wait for a picture with `poll` or `select`.

#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/videodev2.h>
#include <poll.h>
#include <sched.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdbool.h>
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

// Calls the function with this name that would have been called without this library.
#define NEXT(name, ...)                                                                         \
    ({                                                                                          \
        static __typeof__(&name) next;                                                          \
        if (!next)                                                                              \
            next = (__typeof__(&name))dlsym(RTLD_NEXT, #name);                                  \
        next(__VA_ARGS__);                                                                      \
    })

// The kernel's number for cameras.
enum { VIDEO = 81, DEVICES = 16, BUFFERS = 32, RATE = 30 };

static const struct {
    uint16_t width, height;
} SIZES[] = {{1280, 720}, {640, 480}, {1920, 1080}, {960, 540}, {640, 360}, {320, 240}, {320, 180}};

static const struct {
    uint32_t format;
    const char *name;
} FORMATS[] = {{V4L2_PIX_FMT_YUYV, "YUYV 4:2:2"}, {V4L2_PIX_FMT_YUV420, "Planar YUV 4:2:0"}};

#define COUNT(list) (sizeof(list) / sizeof *(list))

enum state { FREE, QUEUED, FILLED, IDLE };

struct buffer {
    enum state state;
    // In the order in which the program gave them.
    uint64_t turn;
    // Where the picture goes: our own memory, or the program's.
    uint8_t *data;
    size_t length;
    uint32_t bytes, sequence;
    struct timeval time;
};

struct device {
    // Which socket this is. Zero if there is none. The number of a file could mean another by now.
    ino_t socket;
    uint32_t width, height, format, memory;
    bool is_filming;
    uint32_t count, sequence;
    uint64_t turns;
    struct buffer buffers[BUFFERS];
    // What programs map. Minus one if there is none.
    int file;
    uint8_t *mapped;
    size_t length;
    uint8_t *picture;
};

static struct device devices[DEVICES];
static atomic_int used;
static atomic_flag lock = ATOMIC_FLAG_INIT;

static void enter(void) {
    while (atomic_flag_test_and_set_explicit(&lock, memory_order_acquire))
        sched_yield();
}

static void leave(void) {
    atomic_flag_clear_explicit(&lock, memory_order_release);
}

// The device's path and the socket's, or empty if there is no camera.
static char own_path[32];
static int own_number;
static struct sockaddr_un address = {.sun_family = AF_UNIX};

__attribute__((constructor)) static void prepare(void) {
    const char *text = getenv("FAE_CAMERA");
    char *end = NULL;
    long number = text ? strtol(text, &end, 10) : 0;
    if (!end || *end != ':' || strlen(end + 1) >= sizeof address.sun_path)
        return;
    strcpy(address.sun_path, end + 1);
    own_number = number;
    snprintf(own_path, sizeof own_path, "/dev/video%ld", number);
}

static bool is_own(const char *path) {
    // The headers promise that paths are never null, but Rust programs try the C library with that.
    // This makes the compiler forget the promise.
    __asm__("" : "+r"(path));
    return path && path[0] == '/' && own_path[0] && strcmp(path, own_path) == 0;
}

static int fail(int reason) {
    errno = reason;
    return -1;
}

static int connect_socket(void) {
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd >= 0 && connect(fd, (struct sockaddr *)&address, sizeof address) < 0) {
        syscall(SYS_close, fd);
        return fail(ENODEV);
    }
    return fd;
}

static ino_t socket_of(int fd) {
    struct stat about;
    if (syscall(SYS_fstat, fd, &about) < 0 || !S_ISSOCK(about.st_mode))
        return 0;
    return about.st_ino;
}

static void forget_buffers(struct device *device) {
    if (device->mapped)
        munmap(device->mapped, device->length * device->count);
    if (device->file >= 0)
        syscall(SYS_close, device->file);
    free(device->picture);
    device->mapped = device->picture = NULL;
    device->file = -1;
    device->count = 0;
    memset(device->buffers, 0, sizeof device->buffers);
}

// Whether the program still has this socket open. It can close files in many ways.
static bool is_open(ino_t socket) {
    DIR *files = NEXT(opendir, "/proc/self/fd");
    if (!files)
        return true;
    char wanted[64], name[64];
    int length = snprintf(wanted, sizeof wanted, "socket:[%llu]", (unsigned long long)socket);
    bool found = false;
    struct dirent *file;
    while (!found && (file = NEXT(readdir, files)))
        found = readlinkat(dirfd(files), file->d_name, name, sizeof name) == length &&
                memcmp(name, wanted, length) == 0;
    NEXT(closedir, files);
    return found;
}

static int open_device(int flags) {
    int fd = connect_socket();
    if (fd < 0)
        return fd;
    if (flags & O_NONBLOCK)
        fcntl(fd, F_SETFL, O_NONBLOCK);
    if (!(flags & O_CLOEXEC))
        fcntl(fd, F_SETFD, 0);
    enter();
    struct device *found = NULL;
    for (size_t i = 0; i < DEVICES; i++) {
        struct device *device = &devices[i];
        if (device->socket && !is_open(device->socket)) {
            forget_buffers(device);
            device->socket = 0;
            atomic_fetch_sub(&used, 1);
        }
        if (!device->socket && !found)
            found = device;
    }
    if (found) {
        *found = (struct device){
            .socket = socket_of(fd),
            .width = SIZES[0].width,
            .height = SIZES[0].height,
            .format = FORMATS[0].format,
            .file = -1,
        };
        atomic_fetch_add(&used, 1);
    }
    leave();
    if (!found) {
        syscall(SYS_close, fd);
        return fail(EBUSY);
    }
    return fd;
}

// Returns with the lock if this is ours.
static struct device *find(int fd) {
    if (fd < 0 || atomic_load(&used) == 0)
        return NULL;
    int before = errno;
    ino_t socket = socket_of(fd);
    errno = before;
    if (!socket)
        return NULL;
    enter();
    for (size_t i = 0; i < DEVICES; i++)
        if (devices[i].socket == socket)
            return &devices[i];
    leave();
    return NULL;
}

static uint32_t row_bytes(const struct device *device) {
    return device->format == V4L2_PIX_FMT_YUYV ? device->width * 2 : device->width;
}

static uint32_t picture_bytes(const struct device *device) {
    uint32_t pixels = device->width * device->height;
    return device->format == V4L2_PIX_FMT_YUYV ? pixels * 2 : pixels * 3 / 2;
}

static void tell_format(const struct device *device, struct v4l2_pix_format *format) {
    *format = (struct v4l2_pix_format){
        .width = device->width,
        .height = device->height,
        .pixelformat = device->format,
        .field = V4L2_FIELD_NONE,
        .bytesperline = row_bytes(device),
        .sizeimage = picture_bytes(device),
        .colorspace = V4L2_COLORSPACE_SRGB,
        .priv = V4L2_PIX_FMT_PRIV_MAGIC,
        .ycbcr_enc = V4L2_YCBCR_ENC_601,
        .quantization = V4L2_QUANTIZATION_LIM_RANGE,
    };
}

// Takes the size that is closest to what the program wants.
static void choose_format(struct device *device, const struct v4l2_pix_format *wanted) {
    long best = -1;
    for (size_t i = 0; i < COUNT(SIZES); i++) {
        long distance = labs((long)SIZES[i].width - (long)wanted->width) +
                        labs((long)SIZES[i].height - (long)wanted->height);
        if (best < 0 || distance < best) {
            best = distance;
            device->width = SIZES[i].width;
            device->height = SIZES[i].height;
        }
    }
    device->format = FORMATS[0].format;
    for (size_t i = 0; i < COUNT(FORMATS); i++)
        if (FORMATS[i].format == wanted->pixelformat)
            device->format = wanted->pixelformat;
}

static int request_buffers(struct device *device, struct v4l2_requestbuffers *wanted) {
    if (wanted->memory != V4L2_MEMORY_MMAP && wanted->memory != V4L2_MEMORY_USERPTR)
        return fail(EINVAL);
    if (device->is_filming)
        return fail(EBUSY);
    forget_buffers(device);
#ifdef V4L2_BUF_CAP_SUPPORTS_MMAP
    wanted->capabilities = V4L2_BUF_CAP_SUPPORTS_MMAP | V4L2_BUF_CAP_SUPPORTS_USERPTR;
#endif
    if (wanted->count == 0)
        return 0;
    if (wanted->count > BUFFERS)
        wanted->count = BUFFERS;
    if (wanted->count < 2)
        wanted->count = 2;
    size_t page = sysconf(_SC_PAGESIZE);
    device->memory = wanted->memory;
    device->count = wanted->count;
    device->length = (picture_bytes(device) + page - 1) / page * page;
    device->picture = malloc((size_t)device->width * device->height * 3 / 2);
    bool is_fine = device->picture != NULL;
    if (is_fine && wanted->memory == V4L2_MEMORY_MMAP) {
        size_t all = device->length * device->count;
        device->file = syscall(SYS_memfd_create, "camera", 1 /* closes on exec */);
        is_fine = device->file >= 0 && ftruncate(device->file, all) == 0;
        void *mapped = MAP_FAILED;
        if (is_fine)
            mapped = (void *)syscall(SYS_mmap, NULL, all, PROT_READ | PROT_WRITE, MAP_SHARED,
                                     device->file, 0);
        is_fine = mapped != MAP_FAILED;
        if (is_fine)
            device->mapped = mapped;
    }
    if (!is_fine) {
        forget_buffers(device);
        return fail(ENOMEM);
    }
    for (uint32_t i = 0; i < device->count; i++) {
        device->buffers[i].state = IDLE;
        device->buffers[i].length = device->length;
        if (device->mapped)
            device->buffers[i].data = device->mapped + i * device->length;
    }
    return 0;
}

static void tell_buffer(const struct device *device, uint32_t index, struct v4l2_buffer *told) {
    const struct buffer *buffer = &device->buffers[index];
    __typeof__(told->m) place = {0};
    if (device->memory == V4L2_MEMORY_MMAP)
        place.offset = index * device->length;
    else
        place.userptr = (unsigned long)buffer->data;
    uint32_t flags = V4L2_BUF_FLAG_TIMESTAMP_MONOTONIC;
    if (device->memory == V4L2_MEMORY_MMAP)
        flags |= V4L2_BUF_FLAG_MAPPED;
    if (buffer->state == QUEUED)
        flags |= V4L2_BUF_FLAG_QUEUED;
    *told = (struct v4l2_buffer){
        .index = index,
        .type = V4L2_BUF_TYPE_VIDEO_CAPTURE,
        .bytesused = buffer->bytes,
        .flags = flags,
        .field = V4L2_FIELD_NONE,
        .timestamp = buffer->time,
        .sequence = buffer->sequence,
        .memory = device->memory,
        .m = place,
        .length = buffer->length,
    };
}

static int queue_buffer(struct device *device, struct v4l2_buffer *given) {
    if (given->index >= device->count || given->memory != device->memory)
        return fail(EINVAL);
    struct buffer *buffer = &device->buffers[given->index];
    if (buffer->state != IDLE)
        return fail(EINVAL);
    if (device->memory == V4L2_MEMORY_USERPTR) {
        if (given->length < picture_bytes(device))
            return fail(EINVAL);
        buffer->data = (uint8_t *)given->m.userptr;
        buffer->length = given->length;
    }
    buffer->state = QUEUED;
    buffer->turn = ++device->turns;
    tell_buffer(device, given->index, given);
    return 0;
}

// The program can have made reading not wait, but the rest of a picture is always near.
static bool read_all(int fd, uint8_t *to, size_t bytes) {
    while (bytes > 0) {
        ssize_t got = recv(fd, to, bytes, 0);
        if (got > 0) {
            to += got;
            bytes -= got;
        } else if (got == 0) {
            return false;
        } else if (errno == EAGAIN) {
            struct pollfd wait = {.fd = fd, .events = POLLIN};
            poll(&wait, 1, 1000);
        } else if (errno != EINTR) {
            return false;
        }
    }
    return true;
}

static void to_yuyv(const struct device *device, uint8_t *to) {
    size_t width = device->width, height = device->height;
    const uint8_t *y = device->picture, *u = y + width * height, *v = u + width * height / 4;
    for (size_t row = 0; row < height; row++) {
        const uint8_t *us = u + row / 2 * (width / 2), *vs = v + row / 2 * (width / 2);
        for (size_t x = 0; x < width / 2; x++) {
            to[4 * x] = y[2 * x];
            to[4 * x + 1] = us[x];
            to[4 * x + 2] = y[2 * x + 1];
            to[4 * x + 3] = vs[x];
        }
        y += width;
        to += 2 * width;
    }
}

// Leaves the lock while it waits, and returns with it.
static int take_buffer(int fd, struct device *device, struct v4l2_buffer *told) {
    ino_t socket = device->socket;
    bool waits = !(fcntl(fd, F_GETFL) & O_NONBLOCK);
    struct buffer *next;
    while (true) {
        if (device->socket != socket || !device->is_filming || device->count == 0)
            return fail(EINVAL);
        next = NULL;
        for (uint32_t i = 0; i < device->count; i++) {
            struct buffer *buffer = &device->buffers[i];
            if (buffer->state == QUEUED && (!next || buffer->turn < next->turn))
                next = buffer;
        }
        struct pollfd wait = {.fd = fd, .events = POLLIN};
        if (next && poll(&wait, 1, 0) == 1)
            break;
        if (!waits)
            return fail(EAGAIN);
        leave();
        // Without a buffer, another thread has to give one first.
        if (next)
            poll(&wait, 1, 100);
        else
            nanosleep(&(struct timespec){.tv_nsec = 5000000}, NULL);
        enter();
    }
    if (!read_all(fd, device->picture, (size_t)device->width * device->height * 3 / 2))
        return fail(ENODEV);
    if (device->format == V4L2_PIX_FMT_YUYV)
        to_yuyv(device, next->data);
    else
        memcpy(next->data, device->picture, picture_bytes(device));
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    next->time = (struct timeval){.tv_sec = now.tv_sec, .tv_usec = now.tv_nsec / 1000};
    next->bytes = picture_bytes(device);
    next->sequence = device->sequence++;
    next->state = IDLE;
    tell_buffer(device, next - device->buffers, told);
    return 0;
}

static int start(int fd, struct device *device) {
    if (device->is_filming)
        return 0;
    if (device->count == 0)
        return fail(EINVAL);
    uint16_t wish[] = {device->width, device->height};
    if (send(fd, wish, sizeof wish, MSG_NOSIGNAL) != sizeof wish)
        return fail(ENODEV);
    device->is_filming = true;
    device->sequence = 0;
    return 0;
}

// A new connection has no old pictures on the way.
static int stop(int fd, struct device *device) {
    for (uint32_t i = 0; i < device->count; i++)
        device->buffers[i].state = IDLE;
    if (!device->is_filming)
        return 0;
    device->is_filming = false;
    int fresh = connect_socket();
    if (fresh < 0)
        return fresh;
    fcntl(fresh, F_SETFL, fcntl(fd, F_GETFL) & O_NONBLOCK);
    int result = dup3(fresh, fd, fcntl(fd, F_GETFD) & FD_CLOEXEC ? O_CLOEXEC : 0);
    device->socket = socket_of(fresh);
    syscall(SYS_close, fresh);
    return result < 0 ? -1 : 0;
}

static bool is_capture(uint32_t type) {
    return type == V4L2_BUF_TYPE_VIDEO_CAPTURE;
}

static bool is_size(uint32_t width, uint32_t height) {
    for (size_t i = 0; i < COUNT(SIZES); i++)
        if (SIZES[i].width == width && SIZES[i].height == height)
            return true;
    return false;
}

static bool is_format(uint32_t format) {
    for (size_t i = 0; i < COUNT(FORMATS); i++)
        if (FORMATS[i].format == format)
            return true;
    return false;
}

// What the kernel would do with the device.
static int control(int fd, struct device *device, uint32_t request, void *about) {
    if (!about)
        return fail(EFAULT);
    switch (request) {
    case VIDIOC_QUERYCAP: {
        struct v4l2_capability *can = about;
        *can = (struct v4l2_capability){
            .driver = "fae",
            .card = "Your camera",
            .bus_info = "platform:fae",
            .version = 5 << 16,
            .device_caps = V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING | V4L2_CAP_EXT_PIX_FORMAT,
        };
        can->capabilities = can->device_caps | V4L2_CAP_DEVICE_CAPS;
        return 0;
    }
    case VIDIOC_ENUM_FMT: {
        struct v4l2_fmtdesc *format = about;
        uint32_t index = format->index;
        if (!is_capture(format->type) || index >= COUNT(FORMATS))
            return fail(EINVAL);
        *format = (struct v4l2_fmtdesc){
            .index = index, .type = format->type, .pixelformat = FORMATS[index].format};
        strcpy((char *)format->description, FORMATS[index].name);
        return 0;
    }
    case VIDIOC_ENUM_FRAMESIZES: {
        struct v4l2_frmsizeenum *size = about;
        if (!is_format(size->pixel_format) || size->index >= COUNT(SIZES))
            return fail(EINVAL);
        size->type = V4L2_FRMSIZE_TYPE_DISCRETE;
        size->discrete.width = SIZES[size->index].width;
        size->discrete.height = SIZES[size->index].height;
        return 0;
    }
    case VIDIOC_ENUM_FRAMEINTERVALS: {
        struct v4l2_frmivalenum *interval = about;
        if (!is_format(interval->pixel_format) || interval->index > 0 ||
            !is_size(interval->width, interval->height))
            return fail(EINVAL);
        interval->type = V4L2_FRMIVAL_TYPE_DISCRETE;
        interval->discrete = (struct v4l2_fract){1, RATE};
        return 0;
    }
    case VIDIOC_G_FMT:
    case VIDIOC_S_FMT:
    case VIDIOC_TRY_FMT: {
        struct v4l2_format *format = about;
        if (!is_capture(format->type))
            return fail(EINVAL);
        struct device chosen = *device;
        if (request != VIDIOC_G_FMT)
            choose_format(&chosen, &format->fmt.pix);
        if (request == VIDIOC_S_FMT) {
            if (device->count > 0)
                return fail(EBUSY);
            choose_format(device, &format->fmt.pix);
        }
        tell_format(&chosen, &format->fmt.pix);
        return 0;
    }
    case VIDIOC_G_PARM:
    case VIDIOC_S_PARM: {
        struct v4l2_streamparm *settings = about;
        if (!is_capture(settings->type))
            return fail(EINVAL);
        memset(&settings->parm, 0, sizeof settings->parm);
        settings->parm.capture.capability = V4L2_CAP_TIMEPERFRAME;
        settings->parm.capture.timeperframe = (struct v4l2_fract){1, RATE};
        settings->parm.capture.readbuffers = 2;
        return 0;
    }
    case VIDIOC_ENUMINPUT: {
        struct v4l2_input *input = about;
        if (input->index > 0)
            return fail(EINVAL);
        *input = (struct v4l2_input){.name = "Camera", .type = V4L2_INPUT_TYPE_CAMERA};
        return 0;
    }
    case VIDIOC_G_INPUT:
        *(int *)about = 0;
        return 0;
    case VIDIOC_S_INPUT:
        return *(int *)about == 0 ? 0 : fail(EINVAL);
    case VIDIOC_G_PRIORITY:
        *(uint32_t *)about = V4L2_PRIORITY_DEFAULT;
        return 0;
    case VIDIOC_S_PRIORITY:
        return 0;
    case VIDIOC_REQBUFS: {
        struct v4l2_requestbuffers *wanted = about;
        return is_capture(wanted->type) ? request_buffers(device, wanted) : fail(EINVAL);
    }
    case VIDIOC_QUERYBUF: {
        struct v4l2_buffer *buffer = about;
        if (!is_capture(buffer->type) || buffer->index >= device->count)
            return fail(EINVAL);
        tell_buffer(device, buffer->index, buffer);
        return 0;
    }
    case VIDIOC_QBUF: {
        struct v4l2_buffer *buffer = about;
        return is_capture(buffer->type) ? queue_buffer(device, buffer) : fail(EINVAL);
    }
    case VIDIOC_DQBUF: {
        struct v4l2_buffer *buffer = about;
        return is_capture(buffer->type) ? take_buffer(fd, device, buffer) : fail(EINVAL);
    }
    case VIDIOC_STREAMON:
        return is_capture(*(uint32_t *)about) ? start(fd, device) : fail(EINVAL);
    case VIDIOC_STREAMOFF:
        return is_capture(*(uint32_t *)about) ? stop(fd, device) : fail(EINVAL);
    // There is nothing to adjust.
    case VIDIOC_QUERYCTRL:
    case VIDIOC_G_CTRL:
    case VIDIOC_S_CTRL:
    case VIDIOC_QUERYMENU:
        return fail(EINVAL);
    default:
        return fail(ENOTTY);
    }
}

PUBLIC int ioctl(int fd, unsigned long request, ...) {
    va_list rest;
    va_start(rest, request);
    void *about = va_arg(rest, void *);
    va_end(rest);
    struct device *device = find(fd);
    if (!device)
        return NEXT(ioctl, fd, request, about);
    // Some programs keep it in a number with a sign.
    int result = control(fd, device, (uint32_t)request, about);
    leave();
    return result;
}

// Memory allocators call this before anything else works, so it can't look for the next one.
static void *map(void *place, size_t length, int access, int flags, int fd, off64_t offset) {
    struct device *device = flags & MAP_ANONYMOUS ? NULL : find(fd);
    if (device) {
        fd = device->file;
        leave();
    }
    return (void *)syscall(SYS_mmap, place, length, access, flags, fd, offset);
}

PUBLIC void *mmap(void *place, size_t length, int access, int flags, int fd, off_t offset) {
    return map(place, length, access, flags, fd, offset);
}

PUBLIC void *mmap64(void *place, size_t length, int access, int flags, int fd, off64_t offset) {
    return map(place, length, access, flags, fd, offset);
}

#define OPEN(name, ...)                                                                         \
    mode_t mode = 0;                                                                            \
    if (flags & O_CREAT || (flags & O_TMPFILE) == O_TMPFILE) {                                  \
        va_list rest;                                                                           \
        va_start(rest, flags);                                                                  \
        mode = va_arg(rest, mode_t);                                                            \
        va_end(rest);                                                                           \
    }                                                                                           \
    return is_own(path) ? open_device(flags) : NEXT(name, __VA_ARGS__, mode)

PUBLIC int open(const char *path, int flags, ...) {
    OPEN(open, path, flags);
}

PUBLIC int open64(const char *path, int flags, ...) {
    OPEN(open64, path, flags);
}

PUBLIC int openat(int folder, const char *path, int flags, ...) {
    OPEN(openat, folder, path, flags);
}

PUBLIC int openat64(int folder, const char *path, int flags, ...) {
    OPEN(openat64, folder, path, flags);
}

// Programs call these when they were built with extra checks.
int __open_2(const char *path, int flags);
int __open64_2(const char *path, int flags);

PUBLIC int __open_2(const char *path, int flags) {
    return is_own(path) ? open_device(flags) : NEXT(__open_2, path, flags);
}

PUBLIC int __open64_2(const char *path, int flags) {
    return is_own(path) ? open_device(flags) : NEXT(__open64_2, path, flags);
}

// A device that is always there stands in for the camera.
static const char *stand_in(const char *path) {
    return is_own(path) ? "/dev/null" : path;
}

PUBLIC int access(const char *path, int how) {
    return NEXT(access, stand_in(path), how);
}

PUBLIC int faccessat(int folder, const char *path, int how, int flags) {
    return NEXT(faccessat, folder, stand_in(path), how, flags);
}

#define STAT(name, ...)                                                                         \
    int result = NEXT(name, __VA_ARGS__);                                                       \
    if (result == 0 && is_own(path))                                                            \
        about->st_rdev = makedev(VIDEO, own_number);                                            \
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
    if (result == 0 && is_own(path)) {
        about->stx_rdev_major = VIDEO;
        about->stx_rdev_minor = own_number;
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

// Lists the camera at the end of /dev, for one reader at a time.
static _Atomic(DIR *) listed;
static atomic_bool is_listed;

PUBLIC DIR *opendir(const char *path) {
    DIR *folder = NEXT(opendir, path);
    if (folder && own_path[0] && (strcmp(path, "/dev") == 0 || strcmp(path, "/dev/") == 0)) {
        atomic_store(&listed, folder);
        atomic_store(&is_listed, false);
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
    if (entry || errno != before || folder != atomic_load(&listed) ||                           \
        atomic_exchange(&is_listed, true))                                                      \
        return entry;                                                                           \
    static struct type own = {.d_ino = 1, .d_reclen = sizeof own, .d_type = DT_CHR};            \
    snprintf(own.d_name, sizeof own.d_name, "video%d", own_number);                             \
    return &own

PUBLIC struct dirent *readdir(DIR *folder) {
    READ(readdir, dirent);
}

PUBLIC struct dirent64 *readdir64(DIR *folder) {
    READ(readdir64, dirent64);
}

// Many programs use cameras through libv4l2, which asks the kernel without the C library.
int v4l2_open(const char *path, int flags, ...);
int v4l2_fd_open(int fd, int flags);
int v4l2_ioctl(int fd, unsigned long request, ...);
void *v4l2_mmap(void *place, size_t length, int access, int flags, int fd, int64_t offset);

PUBLIC int v4l2_open(const char *path, int flags, ...) {
    OPEN(v4l2_open, path, flags);
}

PUBLIC int v4l2_fd_open(int fd, int flags) {
    if (find(fd)) {
        leave();
        return fd;
    }
    return NEXT(v4l2_fd_open, fd, flags);
}

PUBLIC int v4l2_ioctl(int fd, unsigned long request, ...) {
    va_list rest;
    va_start(rest, request);
    void *about = va_arg(rest, void *);
    va_end(rest);
    struct device *device = find(fd);
    if (!device)
        return NEXT(v4l2_ioctl, fd, request, about);
    int result = control(fd, device, (uint32_t)request, about);
    leave();
    return result;
}

PUBLIC void *v4l2_mmap(void *place, size_t length, int access, int flags, int fd, int64_t offset) {
    struct device *device = find(fd);
    if (!device)
        return NEXT(v4l2_mmap, place, length, access, flags, fd, offset);
    leave();
    return map(place, length, access, flags, fd, offset);
}
