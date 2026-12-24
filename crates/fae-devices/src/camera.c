// Answers like the kernel's driver for cameras does, for the one device that FAE_CAMERA names. The
// pictures come from Fae's socket. The device is really that socket, so programs can wait for a
// picture with `poll` or `select`.

#include "devices.h"
#include <linux/videodev2.h>
#include <poll.h>

#define NAME "Your camera"

enum { DEVICES = 16, BUFFERS = 32, RATE = 30 };

static const struct {
    uint16_t width, height;
} SIZES[] = {{1280, 720}, {640, 480}, {1920, 1080}, {960, 540}, {640, 360}, {320, 240}, {320, 180}};

static const struct {
    uint32_t format;
    const char *name;
} FORMATS[] = {{V4L2_PIX_FMT_YUYV, "YUYV 4:2:2"}, {V4L2_PIX_FMT_YUV420, "Planar YUV 4:2:0"}};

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

// The folders with cameras, and how each calls this one.
static struct {
    const char *folder;
    char name[48];
} places[] = {
    {"/dev", ""},
    {"/sys/class/video4linux", ""},
    {"/dev/v4l/by-id", "usb-Fae_Your_camera-video-index0"},
    {"/dev/v4l/by-path", "platform-fae-video-index0"},
};

// Minus one if there is no camera.
static int own_number = -1;
static struct sockaddr_un address = {.sun_family = AF_UNIX};

struct about about_camera(void) {
    return (struct about){.name = NAME};
}

void prepare_camera(void) {
    const char *text = getenv("FAE_CAMERA");
    char *end = NULL;
    long number = text ? strtol(text, &end, 10) : 0;
    if (!end || *end != ':' || strlen(end + 1) >= sizeof address.sun_path)
        return;
    strcpy(address.sun_path, end + 1);
    own_number = number;
    for (size_t i = 0; i < COUNT(places); i++)
        if (!places[i].name[0])
            snprintf(places[i].name, sizeof places[i].name, "video%d", own_number);
}

bool is_camera(const char *path) {
    const char *name = strrchr(path, '/');
    if (own_number < 0 || !name)
        return false;
    for (size_t i = 0; i < COUNT(places); i++)
        if (strlen(places[i].folder) == (size_t)(name - path) &&
            strncmp(path, places[i].folder, name - path) == 0 &&
            strcmp(name + 1, places[i].name) == 0)
            return true;
    return false;
}

const char *camera_name_in(const char *folder) {
    __asm__("" : "+r"(folder));
    if (own_number < 0 || !folder)
        return NULL;
    size_t length = strlen(folder);
    if (length > 1 && folder[length - 1] == '/')
        length--;
    for (size_t i = 0; i < COUNT(places); i++)
        if (strlen(places[i].folder) == length && strncmp(folder, places[i].folder, length) == 0)
            return places[i].name;
    return NULL;
}

int camera_number(void) {
    return own_number;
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

int open_camera(int flags) {
    int fd = connect_to(&address, SOCK_STREAM, flags);
    if (fd < 0)
        return fd;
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
    int fresh = connect_to(&address, SOCK_STREAM, O_CLOEXEC);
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
            .card = NAME,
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

bool control_camera(int fd, uint32_t request, void *about, int *result) {
    struct device *device = find(fd);
    if (!device)
        return false;
    *result = control(fd, device, request, about);
    leave();
    return true;
}

bool map_camera(int fd, int *file) {
    struct device *device = find(fd);
    if (!device)
        return false;
    *file = device->file;
    leave();
    return true;
}

bool is_open_camera(int fd) {
    int file;
    return map_camera(fd, &file);
}
