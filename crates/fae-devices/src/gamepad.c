// Answers like the kernel does for a gamepad of the most common kind. Fae keeps a file for each one in
// a folder, so programs see them come and go. What someone presses comes through a socket, in the
// form in which the kernel would give it.

#include "devices.h"
#include <linux/input.h>
#include <linux/joystick.h>
#include <sys/inotify.h>

// What Fae also gets through the socket, besides what programs write: which gamepad it is, and how
// it should shake.
enum { IS = 0x101, SHAKES = 0x102 };

#define NAME "Your gamepad"

// The number that Fae gives the first one in its name.
enum { FIRST = 500 };

// The first number of the older kind that this computer doesn't use itself.
static int first_js;

static char folder[256];
static struct sockaddr_un address = {.sun_family = AF_UNIX};
// Whether this program has ever opened one.
static atomic_bool has_opened;

static const uint16_t KEYS[] = {BTN_SOUTH, BTN_EAST, BTN_NORTH,  BTN_WEST,   BTN_TL,    BTN_TR,
                                BTN_SELECT, BTN_START, BTN_MODE, BTN_THUMBL, BTN_THUMBR};

static const struct {
    uint16_t code;
    struct input_absinfo range;
} AXES[] = {
#define STICK {.minimum = -32768, .maximum = 32767, .fuzz = 16, .flat = 128}
#define TRIGGER {.maximum = 255}
#define CROSS {.minimum = -1, .maximum = 1}
    {ABS_X, STICK},   {ABS_Y, STICK},    {ABS_Z, TRIGGER},   {ABS_RX, STICK},
    {ABS_RY, STICK},  {ABS_RZ, TRIGGER}, {ABS_HAT0X, CROSS}, {ABS_HAT0Y, CROSS},
};

void prepare_gamepads(void) {
    const char *text = getenv("FAE_GAMEPADS");
    const char *socket = text ? strrchr(text, ':') : NULL;
    if (!socket || strlen(socket + 1) >= sizeof address.sun_path ||
        (size_t)(socket - text) + 16 > sizeof folder)
        return;
    strcpy(address.sun_path, socket + 1);
    memcpy(folder, text, socket - text);
    for (;; first_js++) {
        char path[32];
        snprintf(path, sizeof path, "/dev/input/js%d", first_js);
        if (NEXT(access, path, F_OK) != 0)
            break;
    }
}

int js_number(int number) {
    return number - FIRST + first_js;
}

struct about about_gamepad(void) {
    // One that games know: a wired Xbox 360 gamepad.
    return (struct about){0x045e, 0x028e, 0x0110, NAME};
}

int list_gamepads(int numbers[GAMEPADS]) {
    int count = 0;
    char path[32];
    for (int number = FIRST; number < FIRST + GAMEPADS; number++) {
        snprintf(path, sizeof path, "/dev/input/event%d", number);
        if (gamepad_number(path) >= 0)
            numbers[count++] = number;
    }
    return count;
}

void watch_gamepads(int inotify) {
    if (folder[0])
        inotify_add_watch(inotify, folder, IN_CREATE | IN_DELETE);
}

const char *gamepad_folder(const char *path) {
    __asm__("" : "+r"(path));
    if (!folder[0] || !path || strncmp(path, "/dev/input", 10) != 0)
        return path;
    return path[10] == '\0' || (path[10] == '/' && path[11] == '\0') ? folder : path;
}

int gamepad_number(const char *path) {
    if (!folder[0] || strncmp(path, "/dev/input/", 11) != 0)
        return -1;
    int number, end = 0;
    if (sscanf(path + 11, "event%d%n", &number, &end) != 1 || path[11 + end]) {
        end = 0;
        if (sscanf(path + 11, "js%d%n", &number, &end) != 1 || path[11 + end] || number < first_js)
            return -1;
        number += FIRST - first_js;
    }
    char file[sizeof folder + 32];
    snprintf(file, sizeof file, "%s/event%d", folder, number);
    int before = errno;
    int result = NEXT(access, file, F_OK);
    errno = before;
    return result == 0 ? number : -1;
}

static void tell(int fd, struct input_event event) {
    // This is so little that there is always room.
    send(fd, &event, sizeof event, MSG_NOSIGNAL);
}

int open_gamepad(int number, bool is_old, int flags) {
    int fd = connect_to(&address, flags);
    if (fd >= 0) {
        atomic_store(&has_opened, true);
        tell(fd, (struct input_event){.type = IS, .code = number, .value = is_old});
    }
    return fd;
}

static bool is_gamepad(int fd) {
    if (!atomic_load(&has_opened))
        return false;
    struct sockaddr_un other;
    socklen_t length = sizeof other;
    int before = errno;
    int result = getpeername(fd, (struct sockaddr *)&other, &length);
    errno = before;
    return result == 0 && length > offsetof(struct sockaddr_un, sun_path) &&
           other.sun_family == AF_UNIX && strncmp(other.sun_path, address.sun_path,
                                                  length - offsetof(struct sockaddr_un, sun_path)) == 0;
}

static void set(uint8_t *bits, unsigned bit) {
    bits[bit / 8] |= 1 << bit % 8;
}

// Which kinds of events there are, or which ones of a kind.
static void tell_bits(unsigned kind, uint8_t *bits) {
    switch (kind) {
    case 0:
        set(bits, EV_SYN);
        set(bits, EV_KEY);
        set(bits, EV_ABS);
        set(bits, EV_FF);
        break;
    case EV_KEY:
        for (size_t i = 0; i < COUNT(KEYS); i++)
            set(bits, KEYS[i]);
        break;
    case EV_ABS:
        for (size_t i = 0; i < COUNT(AXES); i++)
            set(bits, AXES[i].code);
        break;
    case EV_FF:
        // The kernel says that all gamepads can do the others too, and some programs insist.
        set(bits, FF_RUMBLE);
        set(bits, FF_PERIODIC);
        set(bits, FF_SQUARE);
        set(bits, FF_TRIANGLE);
        set(bits, FF_SINE);
        set(bits, FF_GAIN);
        break;
    }
}

static int shake(int fd, struct ff_effect *effect) {
    static atomic_uint effects;
    uint32_t strong, weak;
    if (effect->type == FF_RUMBLE) {
        strong = effect->u.rumble.strong_magnitude;
        weak = effect->u.rumble.weak_magnitude;
    } else if (effect->type == FF_PERIODIC) {
        // Both motors get this one, like the kernel does it.
        int magnitude = abs(effect->u.periodic.magnitude) * 2;
        strong = weak = magnitude > UINT16_MAX ? UINT16_MAX : magnitude;
    } else {
        return fail(EINVAL);
    }
    if (effect->id < 0)
        effect->id = atomic_fetch_add(&effects, 1) % FF_MAX_EFFECTS;
    struct input_event event = {.type = SHAKES, .code = effect->id, .value = strong << 16 | weak};
    event.input_event_usec = effect->replay.length;
    tell(fd, event);
    return 0;
}

static int copy(void *to, unsigned size, const void *from, size_t length) {
    if (length > size)
        length = size;
    memcpy(to, from, length);
    return length;
}

// The older kind.
static int control_old(uint32_t request, void *about) {
    unsigned number = _IOC_NR(request), size = _IOC_SIZE(request);
    if (!about)
        return fail(EFAULT);
    uint8_t axes[ABS_CNT] = {0};
    for (size_t i = 0; i < COUNT(AXES); i++)
        axes[i] = AXES[i].code;
    if (request == JSIOCGVERSION)
        return *(uint32_t *)about = JS_VERSION, 0;
    if (request == JSIOCGAXES)
        return *(uint8_t *)about = COUNT(AXES), 0;
    if (request == JSIOCGBUTTONS)
        return *(uint8_t *)about = COUNT(KEYS), 0;
    if (number == _IOC_NR(JSIOCGNAME(0)))
        return copy(about, size, NAME, sizeof NAME);
    if (number == _IOC_NR(JSIOCGAXMAP))
        return copy(about, size, axes, sizeof axes);
    if (number == _IOC_NR(JSIOCGBTNMAP) && _IOC_DIR(request) == _IOC_READ)
        return copy(about, size, KEYS, sizeof KEYS);
    if (request == JSIOCGCORR)
        return memset(about, 0, size), 0;
    // The values are right already.
    return _IOC_DIR(request) == _IOC_WRITE ? 0 : fail(EINVAL);
}

static int control(int fd, uint32_t request, void *about) {
    if (_IOC_TYPE(request) == 'j')
        return control_old(request, about);
    if (_IOC_TYPE(request) != 'E')
        return fail(ENOTTY);
    unsigned number = _IOC_NR(request), size = _IOC_SIZE(request);
    if (request == EVIOCGRAB)
        return 0;
    if (request == EVIOCRMFF) {
        // Programs give the number itself here.
        tell(fd, (struct input_event){.type = EV_FF, .code = (uintptr_t)about});
        return 0;
    }
    if (!about)
        return fail(EFAULT);
    if (request == EVIOCSFF)
        return shake(fd, about);
    if (_IOC_DIR(request) != _IOC_READ)
        return fail(EINVAL);
    if (request == EVIOCGVERSION) {
        *(int *)about = EV_VERSION;
        return 0;
    }
    if (request == EVIOCGID) {
        struct about own = about_gamepad();
        *(struct input_id *)about =
            (struct input_id){BUS_USB, own.vendor, own.product, own.version};
        return 0;
    }
    if (request == EVIOCGEFFECTS) {
        *(int *)about = FF_MAX_EFFECTS;
        return 0;
    }
    if (number >= _IOC_NR(EVIOCGABS(0)) && number <= _IOC_NR(EVIOCGABS(ABS_MAX))) {
        for (size_t i = 0; i < COUNT(AXES); i++) {
            if (AXES[i].code == number - _IOC_NR(EVIOCGABS(0)) && size >= sizeof AXES[i].range) {
                memcpy(about, &AXES[i].range, sizeof AXES[i].range);
                return 0;
            }
        }
        return fail(EINVAL);
    }
    if (number == _IOC_NR(EVIOCGNAME(0)))
        return copy(about, size, NAME, sizeof NAME);
    bool is_bits = number >= _IOC_NR(EVIOCGBIT(0, 0)) && number <= _IOC_NR(EVIOCGBIT(EV_MAX, 0));
    // Whatever is pressed comes as soon as someone opens it.
    bool is_empty = number == _IOC_NR(EVIOCGPROP(0)) || number == _IOC_NR(EVIOCGKEY(0)) ||
                    number == _IOC_NR(EVIOCGLED(0)) || number == _IOC_NR(EVIOCGSND(0)) ||
                    number == _IOC_NR(EVIOCGSW(0));
    if (!is_bits && !is_empty)
        return fail(ENOENT);
    uint8_t bits[KEY_CNT / 8] = {0};
    if (is_bits)
        tell_bits(number - _IOC_NR(EVIOCGBIT(0, 0)), bits);
    return copy(about, size, bits, sizeof bits);
}

bool control_gamepad(int fd, uint32_t request, void *about, int *result) {
    if (!is_gamepad(fd))
        return false;
    *result = control(fd, request, about);
    return true;
}
