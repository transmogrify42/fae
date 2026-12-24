// Adds Fae's devices to those that libudev finds. Programs that look for devices with it, such as
// browsers, would miss them otherwise. Everything else goes on to the real library.

#include "devices.h"
#include <fnmatch.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/inotify.h>

enum { PATH = 96, TEXT = 256 };

struct udev;
struct udev_enumerate;
struct udev_monitor;

struct udev_list_entry *udev_enumerate_get_list_entry(struct udev_enumerate *search);
int udev_monitor_get_fd(struct udev_monitor *monitor);

// What programs only have pointers to starts with one of these, so that Fae's can be told from
// those of the real library.
enum { OWN_DEVICE = 0x46616544, OWN_ENTRY, OWN_MONITOR };

struct udev_list_entry {
    uint64_t mark;
    struct udev_list_entry *next;
    char *name, *value;
};

struct list {
    struct udev_list_entry *first, *last;
};

struct udev_device {
    uint64_t mark;
    atomic_int references;
    struct udev *udev;
    struct udev_device *parent;
    const char *action, *subsystem, *type;
    char path[PATH], node[32];
    dev_t number;
    struct list properties, attributes;
};

struct udev_enumerate {
    atomic_int references;
    struct udev *udev;
    struct udev_enumerate *real;
    // What the program looks for. Something of each kind has to fit, if there is any.
    struct list subsystems, no_subsystems, names, properties, attributes, parents;
    // This is about something that none of Fae's devices has.
    bool is_other;
    struct list found;
};

struct udev_monitor {
    uint64_t mark;
    atomic_int references;
    struct udev *udev;
    struct udev_monitor *real;
    struct list subsystems;
    bool is_other;
    // What the program waits for: news from the real one, changes in the folders with Fae's devices, or
    // more news from there.
    int all, folders, more;
    // Those that it knows, and those that it hasn't heard about yet, with a plus or a minus.
    struct list known, news;
};

// The real library.
#define LIBRARY "libudev.so.1"
#define REAL(name, ...) FROM(LIBRARY, name, __VA_ARGS__)

// Passes on what isn't about devices, or not about finding them. All arguments and results are
// numbers or pointers.
#define PASS(name)                                                                              \
    PUBLIC uintptr_t name(uintptr_t a, uintptr_t b, uintptr_t c, uintptr_t d) {                 \
        static uintptr_t (*real)(uintptr_t, uintptr_t, uintptr_t, uintptr_t);                   \
        if (!real)                                                                              \
            real = (__typeof__(real))function_in(LIBRARY, #name);                               \
        return real ? real(a, b, c, d) : 0;                                                     \
    }

PASS(udev_new)
PASS(udev_ref)
PASS(udev_unref)
PASS(udev_get_userdata)
PASS(udev_set_userdata)
PASS(udev_set_log_fn)
PASS(udev_get_log_priority)
PASS(udev_set_log_priority)
PASS(udev_util_encode_string)
PASS(udev_hwdb_new)
PASS(udev_hwdb_ref)
PASS(udev_hwdb_unref)
PASS(udev_hwdb_get_properties_list_entry)
PASS(udev_queue_new)
PASS(udev_queue_ref)
PASS(udev_queue_unref)
PASS(udev_queue_get_udev)
PASS(udev_queue_get_kernel_seqnum)
PASS(udev_queue_get_udev_seqnum)
PASS(udev_queue_get_udev_is_active)
PASS(udev_queue_get_queue_is_empty)
PASS(udev_queue_get_seqnum_is_finished)
PASS(udev_queue_get_seqnum_sequence_is_finished)
PASS(udev_queue_get_queued_list_entry)
PASS(udev_queue_get_fd)
PASS(udev_queue_flush)

// Lists.

static void add(struct list *list, const char *name, const char *value) {
    struct udev_list_entry *entry = calloc(1, sizeof *entry);
    if (!entry)
        return;
    entry->mark = OWN_ENTRY;
    entry->name = strdup(name);
    entry->value = value ? strdup(value) : NULL;
    if (list->last)
        list->last->next = entry;
    else
        list->first = entry;
    list->last = entry;
}

// Without a name, the text is that.
static void add_text(struct list *list, const char *name, const char *format, ...) {
    char text[TEXT];
    va_list rest;
    va_start(rest, format);
    vsnprintf(text, sizeof text, format, rest);
    va_end(rest);
    add(list, name ? name : text, name ? text : NULL);
}

static void clear(struct list *list) {
    for (struct udev_list_entry *entry = list->first, *next; entry; entry = next) {
        next = entry->next;
        free(entry->name);
        free(entry->value);
        free(entry);
    }
    *list = (struct list){0};
}

static struct udev_list_entry *get(const struct list *list, const char *name) {
    struct udev_list_entry *entry = list->first;
    while (entry && strcmp(entry->name, name) != 0)
        entry = entry->next;
    return entry;
}

static bool is_own_entry(const struct udev_list_entry *entry) {
    return entry && entry->mark == OWN_ENTRY;
}

PUBLIC struct udev_list_entry *udev_list_entry_get_next(struct udev_list_entry *entry) {
    if (!entry)
        return NULL;
    return is_own_entry(entry) ? entry->next : REAL(udev_list_entry_get_next, entry);
}

PUBLIC const char *udev_list_entry_get_name(struct udev_list_entry *entry) {
    if (!entry)
        return NULL;
    return is_own_entry(entry) ? entry->name : REAL(udev_list_entry_get_name, entry);
}

PUBLIC const char *udev_list_entry_get_value(struct udev_list_entry *entry) {
    if (!entry)
        return NULL;
    return is_own_entry(entry) ? entry->value : REAL(udev_list_entry_get_value, entry);
}

PUBLIC struct udev_list_entry *udev_list_entry_get_by_name(struct udev_list_entry *entry,
                                                           const char *name) {
    if (!is_own_entry(entry))
        return entry ? REAL(udev_list_entry_get_by_name, entry, name) : NULL;
    return get(&(struct list){.first = entry}, name);
}

// Fae's devices. Like real ones, each is a USB device with parts, and the folders say what belongs to
// what.

#define PLACE OWN_PLACE

static struct udev_device *start(struct udev *udev, const char *path, const char *subsystem,
                                 const char *type) {
    struct udev_device *device = calloc(1, sizeof *device);
    if (!device)
        return NULL;
    device->mark = OWN_DEVICE;
    device->references = 1;
    device->udev = udev;
    device->subsystem = subsystem;
    device->type = type;
    snprintf(device->path, sizeof device->path, "%s", path);
    add(&device->properties, "DEVPATH", device->path + strlen("/sys"));
    add(&device->properties, "SUBSYSTEM", subsystem);
    if (type)
        add(&device->properties, "DEVTYPE", type);
    return device;
}

static void give_node(struct udev_device *device, const char *node) {
    snprintf(device->node, sizeof device->node, "%s", node);
    device->number = device_of(node);
    add(&device->properties, "DEVNAME", node);
    add_text(&device->properties, "MAJOR", "%u", major(device->number));
    add_text(&device->properties, "MINOR", "%u", minor(device->number));
}

enum kind { GAMEPAD, CAMERA, KEY, SERIAL, USB };

// The parts of each kind of device: "%1$d" is the number of the device, and "%2$d" the one in the name
// of a part, if that is another.
static const struct part {
    enum kind kind;
    const char *path, *subsystem, *node;
} PARTS[] = {
    {GAMEPAD, PLACE "gamepad%1$d", "usb", NULL},
    {GAMEPAD, PLACE "gamepad%1$d/input%1$d", "input", NULL},
    {GAMEPAD, PLACE "gamepad%1$d/input%1$d/event%1$d", "input", "/dev/input/event%1$d"},
    {GAMEPAD, PLACE "gamepad%1$d/input%1$d/js%2$d", "input", "/dev/input/js%2$d"},
    {KEY, PLACE "key%1$d", "usb", NULL},
    {KEY, PLACE "key%1$d/hid", "hid", NULL},
    {KEY, PLACE "key%1$d/hid/hidraw%1$d", "hidraw", "/dev/hidraw%1$d"},
    {SERIAL, PLACE "serial%1$d", "usb", NULL},
    {SERIAL, PLACE "serial%1$d/ttyUSB%1$d", "tty", "/dev/ttyUSB%1$d"},
    {USB, PLACE "usb%1$d/250-%2$d", "usb", "/dev/bus/usb/250/%2$03d"},
    {CAMERA, PLACE "camera%1$d", "usb", NULL},
    {CAMERA, PLACE "camera%1$d/video%1$d", "video4linux", "/dev/video%1$d"},
};

static struct offered *const OFFERED[] = {
    [GAMEPAD] = &gamepads, [KEY] = &keys, [SERIAL] = &serial_ports, [USB] = &usb_devices};

// The other number in the names of parts.
static int second(enum kind kind, int number) {
    return kind == USB ? usb_address(number) : js_number(number);
}

// Everything about it is in files.
static void describe_usb(struct udev_device *device) {
    static const char *const NAMES[] = {
        "idVendor",         "idProduct",          "bcdDevice",     "bDeviceClass",
        "bDeviceSubClass",  "bDeviceProtocol",    "busnum",        "devnum",
        "speed",            "manufacturer",       "product",       "serial",
        "bNumInterfaces",   "bNumConfigurations", "bConfigurationValue",
    };
    static const struct {
        const char *property, *name;
    } SAME[] = {
        {"ID_VENDOR_ID", "idVendor"}, {"ID_MODEL_ID", "idProduct"},   {"ID_VENDOR", "manufacturer"},
        {"ID_MODEL", "product"},      {"ID_SERIAL_SHORT", "serial"}, {"BUSNUM", "busnum"},
        {"DEVNUM", "devnum"},
    };
    for (size_t i = 0; i < COUNT(NAMES); i++) {
        char path[PATH + 32], text[TEXT] = "";
        snprintf(path, sizeof path, "%s/%s", device->path, NAMES[i]);
        int fd = open(path, O_RDONLY | O_CLOEXEC);
        if (fd < 0)
            continue;
        ssize_t length = read(fd, text, sizeof text - 1);
        close(fd);
        text[length > 0 ? strcspn(text, "\n") : 0] = '\0';
        add(&device->attributes, NAMES[i], text);
    }
    for (size_t i = 0; i < COUNT(SAME); i++)
        if (get(&device->attributes, SAME[i].name))
            add(&device->properties, SAME[i].property,
                get(&device->attributes, SAME[i].name)->value);
}

static struct udev_device *make_part(struct udev *udev, const struct part *part, int number,
                                     const char *path) {
    if (part->kind == USB) {
        struct udev_device *device = start(udev, path, part->subsystem, "usb_device");
        char node[32];
        snprintf(node, sizeof node, "/dev/bus/usb/250/%03d", usb_address(number));
        if (device) {
            give_node(device, node);
            add(&device->properties, "ID_BUS", "usb");
            describe_usb(device);
        }
        return device;
    }
    struct about (*const ABOUT[])(void) = {about_gamepad, about_camera, about_key};
    struct about about =
        part->kind == SERIAL ? about_serial_port(number) : ABOUT[part->kind]();
    bool is_usb = strcmp(part->subsystem, "usb") == 0;
    struct udev_device *device = start(udev, path, part->subsystem, is_usb ? "usb_device" : NULL);
    if (!device)
        return NULL;
    struct list *properties = &device->properties, *attributes = &device->attributes;
    add(properties, "ID_BUS", "usb");
    add_text(properties, "ID_VENDOR_ID", "%04x", about.vendor);
    add_text(properties, "ID_MODEL_ID", "%04x", about.product);
    if (part->node) {
        char node[32];
        snprintf(node, sizeof node, part->node, number, js_number(number));
        give_node(device, node);
    }
    if (is_usb) {
        add_text(attributes, "idVendor", "%04x", about.vendor);
        add_text(attributes, "idProduct", "%04x", about.product);
        add_text(attributes, "bcdDevice", "%04x", about.version);
        add(attributes, "manufacturer", "Fae");
        add(attributes, "product", about.name);
        return device;
    }
    switch (part->kind) {
    case GAMEPAD:
        add(properties, "ID_INPUT", "1");
        add(properties, "ID_INPUT_JOYSTICK", "1");
        if (part->node)
            break;
        add(attributes, "name", about.name);
        add(attributes, "id/bustype", "0003");
        add_text(attributes, "id/vendor", "%04x", about.vendor);
        add_text(attributes, "id/product", "%04x", about.product);
        add_text(attributes, "id/version", "%04x", about.version);
        break;
    case CAMERA:
        add(properties, "ID_V4L_VERSION", "2");
        add(properties, "ID_V4L_PRODUCT", about.name);
        add(properties, "ID_V4L_CAPABILITIES", ":capture:");
        add(attributes, "name", about.name);
        add(attributes, "index", "0");
        break;
    case SERIAL:
        add(properties, "ID_MODEL", about.name);
        add(properties, "ID_MODEL_ENC", about.name);
        break;
    case KEY:
        if (part->node)
            break;
        add(attributes, "uevent", key_property("uevent"));
        add(properties, "HID_NAME", about.name);
        add(properties, "HID_UNIQ", "");
        add_text(properties, "HID_ID", "0003:%08X:%08X", about.vendor, about.product);
        break;
    case USB:
        break;
    }
    return device;
}

static struct udev_device *make(struct udev *udev, const char *path) {
    int number;
    if (sscanf(path, PLACE "%*[a-z]%d", &number) != 1)
        return NULL;
    for (size_t i = 0; i < COUNT(PARTS); i++) {
        char own[PATH];
        snprintf(own, sizeof own, PARTS[i].path, number, second(PARTS[i].kind, number));
        if (strcmp(own, path) == 0)
            return make_part(udev, &PARTS[i], number, path);
    }
    return NULL;
}

// The paths of all that are there now.
static struct list own_paths(void) {
    struct list paths = {0};
    for (size_t i = 0; i < COUNT(PARTS); i++) {
        int numbers[MOST] = {camera_number()}, count = camera_number() >= 0;
        if (PARTS[i].kind != CAMERA)
            count = list_offered(OFFERED[PARTS[i].kind], numbers);
        for (int each = 0; each < count; each++)
            add_text(&paths, NULL, PARTS[i].path, numbers[each],
                     second(PARTS[i].kind, numbers[each]));
    }
    return paths;
}

static bool is_own(const struct udev_device *device) {
    return device && device->mark == OWN_DEVICE;
}

// Runs `check` for each of Fae's devices, and returns the first for which that is so.
#define FIRST_OWN(udev, device, check)                                                          \
    ({                                                                                          \
        struct list paths = own_paths();                                                        \
        struct udev_device *device = NULL;                                                      \
        for (struct udev_list_entry *entry = paths.first; entry; entry = entry->next) {         \
            device = make(udev, entry->name);                                                   \
            if (device && (check))                                                              \
                break;                                                                          \
            udev_device_unref(device);                                                          \
            device = NULL;                                                                      \
        }                                                                                       \
        clear(&paths);                                                                          \
        device;                                                                                 \
    })

static const char *name_of(const struct udev_device *device) {
    return strrchr(device->path, '/') + 1;
}

PUBLIC struct udev_device *udev_device_ref(struct udev_device *device) {
    if (!is_own(device))
        return device ? REAL(udev_device_ref, device) : NULL;
    atomic_fetch_add(&device->references, 1);
    return device;
}

PUBLIC struct udev_device *udev_device_unref(struct udev_device *device) {
    if (!is_own(device))
        return device ? REAL(udev_device_unref, device) : NULL;
    if (atomic_fetch_sub(&device->references, 1) == 1) {
        udev_device_unref(device->parent);
        clear(&device->properties);
        clear(&device->attributes);
        device->mark = 0;
        free(device);
    }
    return NULL;
}

PUBLIC struct udev_device *udev_device_new_from_syspath(struct udev *udev, const char *path) {
    if (path && strncmp(path, PLACE, strlen(PLACE)) == 0)
        return FIRST_OWN(udev, device, strcmp(device->path, path) == 0);
    return REAL(udev_device_new_from_syspath, udev, path);
}

PUBLIC struct udev_device *udev_device_new_from_devnum(struct udev *udev, char type, dev_t number) {
    struct udev_device *own =
        type == 'c' && number ? FIRST_OWN(udev, device, device->number == number) : NULL;
    return own ? own : REAL(udev_device_new_from_devnum, udev, type, number);
}

PUBLIC struct udev_device *udev_device_new_from_subsystem_sysname(struct udev *udev,
                                                                  const char *subsystem,
                                                                  const char *name) {
    struct udev_device *own = NULL;
    if (subsystem && name)
        own = FIRST_OWN(udev, device, strcmp(device->subsystem, subsystem) == 0 &&
                                          strcmp(name_of(device), name) == 0);
    return own ? own : REAL(udev_device_new_from_subsystem_sysname, udev, subsystem, name);
}

PUBLIC struct udev_device *udev_device_new_from_device_id(struct udev *udev, const char *id) {
    return REAL(udev_device_new_from_device_id, udev, id);
}

PUBLIC struct udev_device *udev_device_new_from_environment(struct udev *udev) {
    return REAL(udev_device_new_from_environment, udev);
}

// The program doesn't own it, and it goes with the device.
PUBLIC struct udev_device *udev_device_get_parent(struct udev_device *device) {
    if (!is_own(device))
        return device ? REAL(udev_device_get_parent, device) : NULL;
    if (!device->parent) {
        char path[PATH];
        strcpy(path, device->path);
        *strrchr(path, '/') = '\0';
        device->parent = make(device->udev, path);
    }
    return device->parent;
}

PUBLIC struct udev_device *udev_device_get_parent_with_subsystem_devtype(struct udev_device *device,
                                                                         const char *subsystem,
                                                                         const char *type) {
    if (!is_own(device))
        return device ? REAL(udev_device_get_parent_with_subsystem_devtype, device, subsystem, type)
                      : NULL;
    if (!subsystem)
        return NULL;
    do
        device = udev_device_get_parent(device);
    while (device && (strcmp(device->subsystem, subsystem) != 0 ||
                      (type && (!device->type || strcmp(device->type, type) != 0))));
    return device;
}

// What Fae's devices answer, and otherwise the real ones.
#define ANSWER(type, name, own)                                                                 \
    PUBLIC type name(struct udev_device *device) {                                              \
        return is_own(device) ? (own) : device ? REAL(name, device) : (type)0;                  \
    }

ANSWER(struct udev *, udev_device_get_udev, device->udev)
ANSWER(const char *, udev_device_get_syspath, device->path)
ANSWER(const char *, udev_device_get_devpath, device->path + strlen("/sys"))
ANSWER(const char *, udev_device_get_sysname, name_of(device))
ANSWER(const char *, udev_device_get_sysnum, name_of(device) + strcspn(name_of(device), "0123456789"))
ANSWER(const char *, udev_device_get_subsystem, device->subsystem)
ANSWER(const char *, udev_device_get_devtype, device->type)
ANSWER(const char *, udev_device_get_devnode, device->node[0] ? device->node : NULL)
ANSWER(const char *, udev_device_get_driver, NULL)
ANSWER(const char *, udev_device_get_action, device->action)
ANSWER(dev_t, udev_device_get_devnum, device->number)
ANSWER(int, udev_device_get_is_initialized, 1)
ANSWER(unsigned long long, udev_device_get_seqnum, 0)
ANSWER(unsigned long long, udev_device_get_usec_since_initialized, 1)
ANSWER(struct udev_list_entry *, udev_device_get_properties_list_entry, device->properties.first)
ANSWER(struct udev_list_entry *, udev_device_get_sysattr_list_entry, device->attributes.first)
ANSWER(struct udev_list_entry *, udev_device_get_devlinks_list_entry, NULL)
ANSWER(struct udev_list_entry *, udev_device_get_tags_list_entry, NULL)
ANSWER(struct udev_list_entry *, udev_device_get_current_tags_list_entry, NULL)

static const char *value(const struct list *list, const char *name) {
    struct udev_list_entry *entry = name ? get(list, name) : NULL;
    return entry ? entry->value : NULL;
}

PUBLIC const char *udev_device_get_property_value(struct udev_device *device, const char *name) {
    if (!is_own(device))
        return device ? REAL(udev_device_get_property_value, device, name) : NULL;
    return value(&device->properties, name);
}

PUBLIC const char *udev_device_get_sysattr_value(struct udev_device *device, const char *name) {
    if (!is_own(device))
        return device ? REAL(udev_device_get_sysattr_value, device, name) : NULL;
    return value(&device->attributes, name);
}

PUBLIC int udev_device_set_sysattr_value(struct udev_device *device, const char *name,
                                         const char *value) {
    return is_own(device) ? -EACCES : REAL(udev_device_set_sysattr_value, device, name, value);
}

PUBLIC int udev_device_has_tag(struct udev_device *device, const char *tag) {
    return !is_own(device) && device && REAL(udev_device_has_tag, device, tag);
}

PUBLIC int udev_device_has_current_tag(struct udev_device *device, const char *tag) {
    return !is_own(device) && device && REAL(udev_device_has_current_tag, device, tag);
}

// Looking for devices.

static bool fits(const char *pattern, const char *text) {
    return text && fnmatch(pattern, text, 0) == 0;
}

static bool is_any(const struct list *list, const char *text) {
    struct udev_list_entry *entry = list->first;
    while (entry && !fits(entry->name, text))
        entry = entry->next;
    return entry || !list->first;
}

PUBLIC struct udev_enumerate *udev_enumerate_new(struct udev *udev) {
    struct udev_enumerate *real = udev ? REAL(udev_enumerate_new, udev) : NULL;
    struct udev_enumerate *search = real ? calloc(1, sizeof *search) : NULL;
    if (!search)
        return NULL;
    *search = (struct udev_enumerate){.references = 1, .udev = udev, .real = real};
    return search;
}

PUBLIC struct udev_enumerate *udev_enumerate_ref(struct udev_enumerate *search) {
    if (search)
        atomic_fetch_add(&search->references, 1);
    return search;
}

PUBLIC struct udev_enumerate *udev_enumerate_unref(struct udev_enumerate *search) {
    if (search && atomic_fetch_sub(&search->references, 1) == 1) {
        REAL(udev_enumerate_unref, search->real);
        clear(&search->subsystems);
        clear(&search->no_subsystems);
        clear(&search->names);
        clear(&search->parents);
        clear(&search->properties);
        clear(&search->attributes);
        clear(&search->found);
        free(search);
    }
    return NULL;
}

PUBLIC struct udev *udev_enumerate_get_udev(struct udev_enumerate *search) {
    return search ? search->udev : NULL;
}

PUBLIC int udev_enumerate_add_match_subsystem(struct udev_enumerate *search, const char *name) {
    if (search && name)
        add(&search->subsystems, name, NULL);
    return search ? REAL(udev_enumerate_add_match_subsystem, search->real, name) : -EINVAL;
}

PUBLIC int udev_enumerate_add_match_sysname(struct udev_enumerate *search, const char *name) {
    if (search && name)
        add(&search->names, name, NULL);
    return search ? REAL(udev_enumerate_add_match_sysname, search->real, name) : -EINVAL;
}

PUBLIC int udev_enumerate_add_match_property(struct udev_enumerate *search, const char *name,
                                             const char *value) {
    if (search && name)
        add(&search->properties, name, value);
    return search ? REAL(udev_enumerate_add_match_property, search->real, name, value) : -EINVAL;
}

PUBLIC int udev_enumerate_add_match_sysattr(struct udev_enumerate *search, const char *name,
                                            const char *value) {
    if (search && name)
        add(&search->attributes, name, value);
    return search ? REAL(udev_enumerate_add_match_sysattr, search->real, name, value) : -EINVAL;
}

PUBLIC int udev_enumerate_add_match_tag(struct udev_enumerate *search, const char *tag) {
    if (!search)
        return -EINVAL;
    search->is_other |= tag != NULL;
    return REAL(udev_enumerate_add_match_tag, search->real, tag);
}

PUBLIC int udev_enumerate_add_match_parent(struct udev_enumerate *search,
                                           struct udev_device *parent) {
    if (!search)
        return -EINVAL;
    if (is_own(parent)) {
        add(&search->parents, parent->path, NULL);
        return 0;
    }
    search->is_other |= parent != NULL;
    return REAL(udev_enumerate_add_match_parent, search->real, parent);
}

PUBLIC int udev_enumerate_add_match_is_initialized(struct udev_enumerate *search) {
    return search ? REAL(udev_enumerate_add_match_is_initialized, search->real) : -EINVAL;
}

PUBLIC int udev_enumerate_add_nomatch_subsystem(struct udev_enumerate *search, const char *name) {
    if (search && name)
        add(&search->no_subsystems, name, NULL);
    return search ? REAL(udev_enumerate_add_nomatch_subsystem, search->real, name) : -EINVAL;
}

PUBLIC int udev_enumerate_add_nomatch_sysattr(struct udev_enumerate *search, const char *name,
                                              const char *value) {
    return search ? REAL(udev_enumerate_add_nomatch_sysattr, search->real, name, value) : -EINVAL;
}

PUBLIC int udev_enumerate_add_syspath(struct udev_enumerate *search, const char *path) {
    return search ? REAL(udev_enumerate_add_syspath, search->real, path) : -EINVAL;
}

static bool is_wanted(const struct udev_enumerate *search, struct udev_device *device) {
    if (search->is_other || !is_any(&search->subsystems, device->subsystem) ||
        !is_any(&search->names, name_of(device)))
        return false;
    if (search->no_subsystems.first && is_any(&search->no_subsystems, device->subsystem))
        return false;
    // Any of the properties is enough, but all attributes have to fit.
    bool is_right = !search->properties.first;
    for (struct udev_list_entry *entry = search->properties.first; entry; entry = entry->next)
        is_right |= fits(entry->value ? entry->value : "*", value(&device->properties, entry->name));
    for (struct udev_list_entry *entry = search->attributes.first; entry; entry = entry->next)
        is_right &= fits(entry->value ? entry->value : "*", value(&device->attributes, entry->name));
    const struct udev_list_entry *parent = search->parents.first;
    return is_right && (!parent || strncmp(device->path, parent->name, strlen(parent->name)) == 0);
}

static void take(struct udev_enumerate *search) {
    clear(&search->found);
    // The real library only knows about the real parents.
    struct udev_list_entry *entry =
        search->parents.first ? NULL : REAL(udev_enumerate_get_list_entry, search->real);
    for (; entry; entry = REAL(udev_list_entry_get_next, entry))
        add(&search->found, REAL(udev_list_entry_get_name, entry), NULL);
}

PUBLIC int udev_enumerate_scan_devices(struct udev_enumerate *search) {
    if (!search)
        return -EINVAL;
    int result = REAL(udev_enumerate_scan_devices, search->real);
    take(search);
    struct list paths = own_paths();
    for (struct udev_list_entry *entry = paths.first; entry; entry = entry->next) {
        struct udev_device *device = make(search->udev, entry->name);
        if (device && is_wanted(search, device))
            add(&search->found, device->path, NULL);
        udev_device_unref(device);
    }
    clear(&paths);
    return result;
}

PUBLIC int udev_enumerate_scan_subsystems(struct udev_enumerate *search) {
    if (!search)
        return -EINVAL;
    int result = REAL(udev_enumerate_scan_subsystems, search->real);
    take(search);
    return result;
}

PUBLIC struct udev_list_entry *udev_enumerate_get_list_entry(struct udev_enumerate *search) {
    return search ? search->found.first : NULL;
}

// Waiting for devices.

PUBLIC struct udev_monitor *udev_monitor_new_from_netlink(struct udev *udev, const char *name) {
    struct udev_monitor *real = udev ? REAL(udev_monitor_new_from_netlink, udev, name) : NULL;
    struct udev_monitor *monitor = real ? calloc(1, sizeof *monitor) : NULL;
    if (!monitor)
        return NULL;
    *monitor = (struct udev_monitor){
        .mark = OWN_MONITOR,
        .references = 1,
        .udev = udev,
        .real = real,
        .all = epoll_create1(EPOLL_CLOEXEC),
        .folders = inotify_init1(IN_CLOEXEC | IN_NONBLOCK),
        .more = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK),
        .known = own_paths(),
    };
    const uint32_t CHANGES = IN_CREATE | IN_MOVED_TO | IN_DELETE;
    for (size_t i = 0; i < COUNT(OFFERED); i++)
        if (OFFERED[i] && OFFERED[i]->folder[0])
            inotify_add_watch(monitor->folders, OFFERED[i]->folder, CHANGES);
    int files[] = {REAL(udev_monitor_get_fd, real), monitor->folders, monitor->more};
    for (size_t i = 0; i < COUNT(files); i++)
        epoll_ctl(monitor->all, EPOLL_CTL_ADD, files[i], &(struct epoll_event){.events = EPOLLIN});
    return monitor;
}

PUBLIC struct udev_monitor *udev_monitor_ref(struct udev_monitor *monitor) {
    if (monitor)
        atomic_fetch_add(&monitor->references, 1);
    return monitor;
}

PUBLIC struct udev_monitor *udev_monitor_unref(struct udev_monitor *monitor) {
    if (monitor && atomic_fetch_sub(&monitor->references, 1) == 1) {
        REAL(udev_monitor_unref, monitor->real);
        close(monitor->folders);
        close(monitor->more);
        close(monitor->all);
        clear(&monitor->subsystems);
        clear(&monitor->known);
        clear(&monitor->news);
        free(monitor);
    }
    return NULL;
}

PUBLIC struct udev *udev_monitor_get_udev(struct udev_monitor *monitor) {
    return monitor ? monitor->udev : NULL;
}

PUBLIC int udev_monitor_get_fd(struct udev_monitor *monitor) {
    return monitor ? monitor->all : -EINVAL;
}

PUBLIC int udev_monitor_enable_receiving(struct udev_monitor *monitor) {
    return monitor ? REAL(udev_monitor_enable_receiving, monitor->real) : -EINVAL;
}

PUBLIC int udev_monitor_set_receive_buffer_size(struct udev_monitor *monitor, int size) {
    return monitor ? REAL(udev_monitor_set_receive_buffer_size, monitor->real, size) : -EINVAL;
}

// Some versions of the library also call this themselves, with the real one.
PUBLIC int udev_monitor_filter_update(struct udev_monitor *monitor) {
    if (!monitor)
        return -EINVAL;
    bool is_ours = monitor->mark == OWN_MONITOR;
    return REAL(udev_monitor_filter_update, is_ours ? monitor->real : monitor);
}

PUBLIC int udev_monitor_filter_remove(struct udev_monitor *monitor) {
    if (!monitor)
        return -EINVAL;
    clear(&monitor->subsystems);
    monitor->is_other = false;
    return REAL(udev_monitor_filter_remove, monitor->real);
}

PUBLIC int udev_monitor_filter_add_match_tag(struct udev_monitor *monitor, const char *tag) {
    if (!monitor)
        return -EINVAL;
    monitor->is_other = true;
    return REAL(udev_monitor_filter_add_match_tag, monitor->real, tag);
}

PUBLIC int udev_monitor_filter_add_match_subsystem_devtype(struct udev_monitor *monitor,
                                                           const char *subsystem,
                                                           const char *type) {
    if (!monitor || !subsystem)
        return -EINVAL;
    add(&monitor->subsystems, subsystem, type);
    return REAL(udev_monitor_filter_add_match_subsystem_devtype, monitor->real, subsystem, type);
}

static bool is_heard(const struct udev_monitor *monitor, const struct udev_device *device) {
    if (monitor->is_other)
        return false;
    const struct udev_list_entry *entry = monitor->subsystems.first;
    while (entry && (strcmp(entry->name, device->subsystem) != 0 ||
                     (entry->value && (!device->type || strcmp(entry->value, device->type) != 0))))
        entry = entry->next;
    return entry || !monitor->subsystems.first;
}

// Adds what is only in the first list to the news.
static void compare(struct udev_monitor *monitor, const struct list *one, const struct list *other,
                    const char *action) {
    for (struct udev_list_entry *entry = one->first; entry; entry = entry->next)
        if (!get(other, entry->name))
            add(&monitor->news, entry->name, action);
}

PUBLIC struct udev_device *udev_monitor_receive_device(struct udev_monitor *monitor) {
    if (!monitor)
        return NULL;
    char changes[4096];
    if (read(monitor->folders, changes, sizeof changes) > 0) {
        struct list now = own_paths();
        compare(monitor, &monitor->known, &now, "remove");
        compare(monitor, &now, &monitor->known, "add");
        clear(&monitor->known);
        monitor->known = now;
        if (monitor->news.first)
            eventfd_write(monitor->more, 1);
    }
    struct udev_list_entry *entry;
    eventfd_t nothing;
    while ((entry = monitor->news.first)) {
        struct udev_device *device = make(monitor->udev, entry->name);
        const char *action = strcmp(entry->value, "add") == 0 ? "add" : "remove";
        struct list rest = {entry->next, entry->next ? monitor->news.last : NULL};
        entry->next = NULL;
        clear(&monitor->news);
        monitor->news = rest;
        if (!rest.first)
            eventfd_read(monitor->more, &nothing);
        if (device && is_heard(monitor, device)) {
            device->action = action;
            add(&device->properties, "ACTION", action);
            return device;
        }
        udev_device_unref(device);
    }
    return REAL(udev_monitor_receive_device, monitor->real);
}
