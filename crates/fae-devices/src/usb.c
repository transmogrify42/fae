// USB devices, for programs that talk to them themselves, mostly with libusb. This answers in place of
// the kernel's usbfs. Fae's folder has the files that the kernel would have about them.
#include "devices.h"
#include <linux/usbdevice_fs.h>
#include <poll.h>
#include <sys/eventfd.h>
#include <sys/ioctl.h>

struct offered usb_devices = {.name = "usb"};

// The bus that they are on. Computers don't have as many.
#define BUS "250"

#define SYSFS "/sys/bus/usb/devices"
#define USBFS "/dev/bus/usb"

void prepare_usb(void) {
    prepare_offered(&usb_devices, "FAE_USB");
}

int usb_address(int number) {
    return number - FIRST + 1;
}

// What follows if the path starts like this, or null.
static const char *after(const char *path, const char *start) {
    size_t length = strlen(start);
    return strncmp(path, start, length) == 0 ? path + length : NULL;
}

int usb_number(const char *path) {
    const char *rest = after(path, USBFS "/" BUS "/");
    int address, end = 0;
    if (!rest || sscanf(rest, "%d%n", &address, &end) != 1 || rest[end])
        return -1;
    int number = address + FIRST - 1;
    return is_offered(&usb_devices, number) ? number : -1;
}

dev_t usb_device(int number) {
    return makedev(189, (atoi(BUS) - 1) * 128 + usb_address(number) - 1);
}

const char *usb_name_in(const char *folder) {
    if (!folder || !usb_devices.folder[0])
        return NULL;
    const char *rest = after(folder, USBFS);
    if (rest && !rest[*rest == '/'])
        return BUS;
    rest = after(folder, SYSFS);
    return rest && !rest[*rest == '/'] ? BUS "-%d" : NULL;
}

const char *usb_place(const char *path) {
    if (!usb_devices.folder[0])
        return path;
    // Of `/sys/devices/fae/usb500/250-1`, the end counts.
    const char *rest = after(path, OWN_PLACE "usb");
    const char *kind = "devices", *name = rest ? strchr(rest, '/') : NULL;
    if (!name && (name = after(path, SYSFS)) == NULL) {
        kind = "bus";
        name = after(path, USBFS);
    }
    if (!name || (*name && *name != '/'))
        return path;
    bool is_all = !name[0] || !name[1];
    int before = errno;
    // Computers without USB have no such folder.
    bool is_ours = is_all ? NEXT(access, path, F_OK) < 0 : after(name + 1, BUS) != NULL;
    errno = before;
    if (!is_ours)
        return path;
    static _Thread_local char own[512];
    snprintf(own, sizeof own, "%s/%s%s", usb_devices.folder, kind, name);
    return own;
}

void usb_link(const char *path, char place[64]) {
    unsigned major, minor;
    int end = 0;
    const char *rest = after(path, "/sys/dev/char/");
    place[0] = '\0';
    if (!rest || sscanf(rest, "%u:%u%n", &major, &minor, &end) != 2 || rest[end])
        return;
    for (int number = FIRST; number < FIRST + MOST; number++)
        if (makedev(major, minor) == usb_device(number) && is_offered(&usb_devices, number))
            snprintf(place, 64, "../../devices/fae/usb%d/" BUS "-%d", number, usb_address(number));
}

dev_t usb_device_of(mode_t mode, dev_t disk, ino_t file) {
    // Fae marks them like this.
    if (!S_ISREG(mode) || !(mode & S_ISVTX) || !usb_devices.folder[0])
        return 0;
    dev_t found = 0;
    int before = errno;
    for (int number = FIRST; number < FIRST + MOST && !found; number++) {
        char path[512];
        struct statx one;
        snprintf(path, sizeof path, "%s/bus/" BUS "/%03d", usb_devices.folder,
                 usb_address(number));
        if (NEXT(statx, AT_FDCWD, path, 0, STATX_INO, &one) == 0 && one.stx_ino == file &&
            makedev(one.stx_dev_major, one.stx_dev_minor) == disk)
            found = usb_device(number);
    }
    errno = before;
    return found;
}

// Everything goes to Fae through a connection for each file that a program has opened. More of them
// are for requests that the program waits for. They start with this, and get a number for the file, and
// at first the file itself.
struct hello {
    uint32_t number, file;
};

enum { TRANSFER, CANCEL, CLAIM, RELEASE, CHOOSE, CONFIGURE, CLEAR, RESET };

// Then the data follows if it goes to the device.
struct request {
    uint32_t what, endpoint, value, length;
    uint64_t id;
    uint8_t setup[8];
};

// Then the data follows if it comes from there.
struct result {
    uint64_t id;
    int32_t status;
    uint32_t length;
};

// The most that can be in one transfer. The kernel allows this much for all.
enum { LARGEST = 16 << 20 };

// The file of the program is a counter, and always full, which means that it isn't ready for
// writing. When something is done, Fae empties it, because usbfs says the same in this way.
static const eventfd_t FULL = UINT64_MAX - 1;

static struct open {
    // One more than the program's file, or zero if this is free.
    atomic_int file;
    int connection, number;
    uint32_t id;
    atomic_flag reads, writes;
} all_open[64];

static atomic_int open_count;

static void lock(atomic_flag *flag) {
    while (atomic_flag_test_and_set(flag))
        sched_yield();
}

static struct open *find(int fd) {
    if (!atomic_load(&open_count) || fd < 0)
        return NULL;
    for (size_t i = 0; i < COUNT(all_open); i++)
        if (atomic_load(&all_open[i].file) == fd + 1)
            return &all_open[i];
    return NULL;
}

static bool send_all(int fd, const void *data, size_t length) {
    while (length) {
        ssize_t sent = send(fd, data, length, MSG_NOSIGNAL);
        if (sent < 0 && errno != EINTR)
            return false;
        data = (const char *)data + (sent > 0 ? sent : 0);
        length -= sent > 0 ? sent : 0;
    }
    return true;
}

static bool receive_all(int fd, void *data, size_t length) {
    while (length) {
        ssize_t got = recv(fd, data, length, 0);
        if (got == 0 || (got < 0 && errno != EINTR))
            return false;
        data = (char *)data + (got > 0 ? got : 0);
        length -= got > 0 ? got : 0;
    }
    return true;
}

// Returns the connection. Fae's answer is in `id`.
static int start(int number, uint32_t *id, int *file, int flags) {
    int fd = connect_to(&usb_devices.address, SOCK_STREAM, O_CLOEXEC);
    if (fd < 0)
        return fd;
    struct hello hello = {number, *id};
    int32_t answer = 0;
    ssize_t length = send_all(fd, &hello, sizeof hello)
                         ? receive_with_file(fd, &answer, sizeof answer, file, flags)
                         : -1;
    if (length == sizeof answer && answer > 0) {
        *id = answer;
        return fd;
    }
    syscall(SYS_close, fd);
    return fail(length == sizeof answer && answer < 0 ? -answer : ENODEV);
}

int open_usb(int number, int flags) {
    int file = -1;
    uint32_t id = 0;
    int connection = start(number, &id, &file, flags);
    if (connection < 0)
        return connection;
    int unused = 0;
    size_t i = 0;
    while (file >= 0 && i < COUNT(all_open) &&
           !atomic_compare_exchange_strong(&all_open[i].file, &unused, -1)) {
        unused = 0;
        i++;
    }
    if (file < 0 || i == COUNT(all_open)) {
        if (file >= 0)
            syscall(SYS_close, file);
        syscall(SYS_close, connection);
        return fail(EMFILE);
    }
    eventfd_write(file, FULL);
    struct open *one = &all_open[i];
    one->connection = connection;
    one->number = number;
    one->id = id;
    atomic_flag_clear(&one->reads);
    atomic_flag_clear(&one->writes);
    atomic_fetch_add(&open_count, 1);
    atomic_store(&one->file, file + 1);
    return file;
}

void close_usb(int fd) {
    struct open *one = find(fd);
    if (!one)
        return;
    int before = errno;
    // Fae takes back all that this file has.
    syscall(SYS_close, one->connection);
    atomic_fetch_sub(&open_count, 1);
    atomic_store(&one->file, 0);
    errno = before;
}

static bool comes_in(const struct request *request) {
    return (request->endpoint & 0x7f ? request->endpoint : request->setup[0]) & 0x80;
}

static bool send_request(int fd, const struct request *request, const void *data) {
    return send_all(fd, request, sizeof *request) &&
           (request->what != TRANSFER || comes_in(request) ||
            send_all(fd, data, request->length));
}

// Waits for the answer. Zero is for ever.
static int ask(const struct open *one, const struct request *request, void *data, int millis) {
    uint32_t id = one->id;
    int fd = start(one->number, &id, NULL, 0);
    if (fd < 0)
        return fd;
    struct result result = {0};
    int answer = -1, error = ENODEV;
    if (send_request(fd, request, data)) {
        struct pollfd wait = {fd, POLLIN, 0};
        // When the connection closes, Fae cancels the request.
        if (poll(&wait, 1, millis > 0 ? millis : -1) == 0)
            error = ETIMEDOUT;
        else if (receive_all(fd, &result, sizeof result)) {
            bool has_data = request->what == TRANSFER && comes_in(request);
            if (has_data && !receive_all(fd, data, result.length))
                error = ENODEV;
            else if (result.status < 0)
                error = -result.status;
            else
                answer = result.length;
        }
    }
    syscall(SYS_close, fd);
    return answer < 0 ? fail(error) : answer;
}

static int ask_simply(const struct open *one, uint32_t what, uint32_t endpoint, uint32_t value) {
    struct request request = {.what = what, .endpoint = endpoint, .value = value};
    return ask(one, &request, NULL, 0) < 0 ? -1 : 0;
}

static int submit(struct open *one, struct usbdevfs_urb *urb) {
    struct request request = {
        .what = TRANSFER,
        .endpoint = urb->endpoint,
        .length = urb->buffer_length,
        .id = (uintptr_t)urb,
    };
    const char *data = urb->buffer;
    if (urb->type == USBDEVFS_URB_TYPE_ISO || urb->buffer_length < 0 ||
        urb->buffer_length > LARGEST)
        return fail(EINVAL);
    if (urb->type == USBDEVFS_URB_TYPE_CONTROL) {
        if (request.length < sizeof request.setup)
            return fail(EINVAL);
        memcpy(request.setup, data, sizeof request.setup);
        data += sizeof request.setup;
        request.length -= sizeof request.setup;
        request.endpoint = 0;
    }
    lock(&one->writes);
    bool is_sent = send_request(one->connection, &request, data);
    atomic_flag_clear(&one->writes);
    return is_sent ? 0 : fail(ENODEV);
}

// The next that is done, if there is one.
static int reap(struct open *one, struct usbdevfs_urb **done) {
    int fd = one->connection, file = atomic_load(&one->file) - 1;
    struct result result;
    ssize_t length = recv(fd, &result, sizeof result, MSG_DONTWAIT);
    if (length < 0 && errno == EAGAIN) {
        eventfd_write(file, FULL);
        // Something may have come in between, and then more could follow.
        length = recv(fd, &result, sizeof result, MSG_DONTWAIT);
        if (length > 0)
            eventfd_read(file, &(eventfd_t){0});
        else if (length < 0 && errno == EAGAIN)
            return fail(EAGAIN);
    }
    if (length <= 0 ||
        !receive_all(fd, (char *)&result + length, sizeof result - length)) {
        eventfd_write(file, FULL);
        return fail(ENODEV);
    }
    struct usbdevfs_urb *urb = (struct usbdevfs_urb *)(uintptr_t)result.id;
    char *data = urb->buffer;
    bool is_control = urb->type == USBDEVFS_URB_TYPE_CONTROL;
    if ((is_control ? data[0] : urb->endpoint) & 0x80 &&
        !receive_all(fd, data + (is_control ? 8 : 0), result.length))
        return fail(ENODEV);
    urb->status = result.status;
    urb->actual_length = result.length;
    urb->error_count = 0;
    *done = urb;
    return 0;
}

static int reap_next(struct open *one, struct usbdevfs_urb **done, bool waits) {
    for (;;) {
        lock(&one->reads);
        int result = reap(one, done);
        int error = errno;
        atomic_flag_clear(&one->reads);
        if (result == 0 || error != EAGAIN || !waits)
            return result ? fail(error) : 0;
        if (poll(&(struct pollfd){one->connection, POLLIN, 0}, 1, -1) < 0)
            return -1;
    }
}

static int control(struct open *one, uint32_t request, void *about) {
    switch (request) {
    case USBDEVFS_SUBMITURB:
        return submit(one, about);
    case USBDEVFS_REAPURB:
        return reap_next(one, about, true);
    case USBDEVFS_REAPURBNDELAY:
        return reap_next(one, about, false);
    case USBDEVFS_DISCARDURB: {
        struct request cancel = {.what = CANCEL, .id = (uintptr_t)about};
        lock(&one->writes);
        bool is_sent = send_request(one->connection, &cancel, NULL);
        atomic_flag_clear(&one->writes);
        return is_sent ? 0 : fail(ENODEV);
    }
    case USBDEVFS_GET_CAPABILITIES:
        *(uint32_t *)about = USBDEVFS_CAP_NO_PACKET_SIZE_LIM | USBDEVFS_CAP_REAP_AFTER_DISCONNECT;
        return 0;
    case USBDEVFS_CLAIMINTERFACE:
        return ask_simply(one, CLAIM, 0, *(unsigned *)about);
    case USBDEVFS_DISCONNECT_CLAIM:
        return ask_simply(one, CLAIM, 0, ((struct usbdevfs_disconnect_claim *)about)->interface);
    case USBDEVFS_RELEASEINTERFACE:
        return ask_simply(one, RELEASE, 0, *(unsigned *)about);
    case USBDEVFS_SETINTERFACE: {
        struct usbdevfs_setinterface *choice = about;
        return ask_simply(one, CHOOSE, choice->interface, choice->altsetting);
    }
    case USBDEVFS_SETCONFIGURATION:
        return ask_simply(one, CONFIGURE, 0, *(unsigned *)about);
    case USBDEVFS_CLEAR_HALT:
    case USBDEVFS_RESETEP:
        return ask_simply(one, CLEAR, *(unsigned *)about, 0);
    case USBDEVFS_RESET:
        return ask_simply(one, RESET, 0, 0);
    case USBDEVFS_CONTROL: {
        struct usbdevfs_ctrltransfer *all = about;
        struct request transfer = {.what = TRANSFER, .length = all->wLength};
        memcpy(transfer.setup, all, sizeof transfer.setup);
        return ask(one, &transfer, all->data, all->timeout);
    }
    case USBDEVFS_BULK: {
        struct usbdevfs_bulktransfer *all = about;
        if (all->len > LARGEST)
            return fail(EINVAL);
        struct request transfer = {.what = TRANSFER, .endpoint = all->ep, .length = all->len};
        return ask(one, &transfer, all->data, all->timeout);
    }
    case USBDEVFS_CONNECTINFO:
        *(struct usbdevfs_connectinfo *)about =
            (struct usbdevfs_connectinfo){.devnum = usb_address(one->number)};
        return 0;
    // No driver of the kernel has it.
    case USBDEVFS_GETDRIVER:
    case USBDEVFS_IOCTL:
        return fail(ENODATA);
    }
    return fail(ENOTTY);
}

bool control_usb(int fd, uint32_t request, void *about, int *result) {
    struct open *one = find(fd);
    if (!one)
        return false;
    *result = control(one, request, about);
    return true;
}
