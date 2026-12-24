// Answers like the kernel does for a security key. Programs write and read its packets themselves, and
// Fae gets them through a socket that keeps them apart.

#include "devices.h"
#include <linux/hidraw.h>
#include <linux/input.h>

#define NAME "Your security key"

// The numbers of nobody's: those that Linux gives to what it makes up itself.
enum { VENDOR = 0x1d6b, PRODUCT = 0xfae1 };

struct offered keys = {.name = "hidraw"};

// What the protocol for security keys wants every key to say about itself: 64 bytes in each
// direction.
static const uint8_t PACKETS[] = {
    0x06, 0xd0, 0xf1, 0x09, 0x01, 0xa1, 0x01, 0x09, 0x20, 0x15, 0x00, 0x26,
    0xff, 0x00, 0x75, 0x08, 0x95, 0x40, 0x81, 0x02, 0x09, 0x21, 0x15, 0x00,
    0x26, 0xff, 0x00, 0x75, 0x08, 0x95, 0x40, 0x91, 0x02, 0xc0,
};

static const char ABOUT[] = "DRIVER=hid-generic\n"
                            "HID_ID=0003:00001D6B:0000FAE1\n"
                            "HID_NAME=" NAME "\n"
                            "HID_PHYS=\n"
                            "HID_UNIQ=\n";

void prepare_keys(void) {
    prepare_offered(&keys, "FAE_KEYS");
}

struct about about_key(void) {
    return (struct about){VENDOR, PRODUCT, 0x0100, NAME};
}

int key_number(const char *path) {
    int number, end = 0;
    if (sscanf(path, "/dev/hidraw%d%n", &number, &end) != 1 || path[end])
        return -1;
    return is_offered(&keys, number) ? number : -1;
}

int open_key(int number, int flags) {
    int fd = open_offered(&keys, SOCK_SEQPACKET, flags);
    uint32_t which = number;
    if (fd >= 0)
        send(fd, &which, sizeof which, MSG_NOSIGNAL);
    return fd;
}

const char *key_property(const char *name) {
    return strcmp(name, "uevent") == 0 ? ABOUT : NULL;
}

int open_about_key(const char *path) {
    __asm__("" : "+r"(path));
    if (!keys.folder[0] || !path || strncmp(path, "/sys/", 5) != 0)
        return -1;
    int number, end = 0;
    char *name = strrchr(path, '/') + 1;
    if ((sscanf(path, "/sys/class/hidraw/hidraw%d/device/%n", &number, &end) != 1 || !end) &&
        (sscanf(path, "/sys/devices/fae/key%d/hid/%n", &number, &end) != 1 || !end))
        return -1;
    if (path + end != name || !is_offered(&keys, number))
        return -1;
    const void *data;
    size_t length;
    if (strcmp(name, "report_descriptor") == 0) {
        data = PACKETS;
        length = sizeof PACKETS;
    } else if ((data = key_property(name))) {
        length = strlen(data);
    } else {
        return -1;
    }
    int fd = syscall(SYS_memfd_create, name, 1 /* MFD_CLOEXEC */);
    if (fd >= 0 && (write(fd, data, length) < 0 || lseek(fd, 0, SEEK_SET) < 0)) {
        close(fd);
        return -1;
    }
    return fd;
}

static int control(uint32_t request, void *about) {
    unsigned size = _IOC_SIZE(request);
    if (_IOC_TYPE(request) != 'H')
        return fail(ENOTTY);
    if (!about)
        return fail(EFAULT);
    switch (request) {
    case HIDIOCGRDESCSIZE:
        *(int *)about = sizeof PACKETS;
        return 0;
    case HIDIOCGRDESC: {
        struct hidraw_report_descriptor *all = about;
        uint32_t length = all->size < sizeof PACKETS ? all->size : sizeof PACKETS;
        memcpy(all->value, PACKETS, length);
        return 0;
    }
    case HIDIOCGRAWINFO:
        *(struct hidraw_devinfo *)about =
            (struct hidraw_devinfo){BUS_USB, (int16_t)VENDOR, (int16_t)PRODUCT};
        return 0;
    }
    if (_IOC_NR(request) == _IOC_NR(HIDIOCGRAWNAME(0))) {
        size_t length = size < sizeof NAME ? size : sizeof NAME;
        memcpy(about, NAME, length);
        return length;
    }
    return fail(EINVAL);
}

bool control_key(int fd, uint32_t request, void *about, int *result) {
    if (!belongs_to(&keys, fd))
        return false;
    *result = control(request, about);
    return true;
}
