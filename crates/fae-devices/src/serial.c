// Serial ports. Programs get a terminal from Fae, which the kernel makes for everyone, and use it like
// any other. This only does what such a terminal can't: the lines that aren't data, and parity.

#include "devices.h"
#include <sys/ioctl.h>
#include <termios.h>

struct offered serial_ports = {.name = "ttyUSB"};

// The kernel's own `termios2`. Its older `termios` is the same without the speeds.
struct settings {
    uint32_t input, output, control, local;
    uint8_t line, characters[19];
    uint32_t speed_in, speed_out;
};

#define SET_WITH_SPEED(how) _IOW('T', 0x2b + (how), struct settings)
#define GET_WITH_SPEED _IOR('T', 0x2a, struct settings)

// The kinds of requests to Fae. Each has a connection of its own, and gets one number back.
enum { OPEN, SET, GET, SET_LINES, GET_LINES };

// The answers for `GET` and `SET`: the size of characters, and these.
enum { TWO_STOPS = 1 << 4, ODD = 1 << 5, EVEN = 1 << 6, SOFTWARE = 1 << 7, HARDWARE = 1 << 8 };

// The lines that a program sets, and further up those that it only reads.
enum { DTR = 1, RTS = 2, BREAK = 4, CTS = 1 << 8, DSR = 2 << 8, RI = 4 << 8, CD = 8 << 8 };

void prepare_serial_ports(void) {
    prepare_offered(&serial_ports, "FAE_SERIAL");
}

int serial_number(const char *path) {
    int number, end = 0;
    if (sscanf(path, "/dev/ttyUSB%d%n", &number, &end) != 1 || path[end])
        return -1;
    return is_offered(&serial_ports, number) ? number : -1;
}

// What Fae's file about it says: the kernel's number for the terminal, and then those of the vendor
// and the product, and the name.
static dev_t read_about(int number, struct about *about) {
    static _Thread_local char text[200];
    char path[sizeof serial_ports.folder + 32];
    snprintf(path, sizeof path, "%s/%s%d", serial_ports.folder, serial_ports.name, number);
    int fd = NEXT(open, path, O_RDONLY | O_CLOEXEC);
    ssize_t length = fd < 0 ? 0 : read(fd, text, sizeof text - 1);
    if (fd >= 0)
        syscall(SYS_close, fd);
    text[length < 0 ? 0 : length] = '\0';
    unsigned major, minor, vendor, product;
    int name = 0;
    if (sscanf(text, "%u:%u %x:%x %n", &major, &minor, &vendor, &product, &name) != 4)
        return 0;
    if (about)
        *about = (struct about){vendor, product, 0x0100, text + name};
    return makedev(major, minor);
}

struct about about_serial_port(int number) {
    struct about about = {0};
    read_about(number, &about);
    return about.name ? about : (struct about){.name = ""};
}

// The number of the port that is open there, or minus one.
static int port_of(int fd) {
    // Linux gives these numbers to terminals that programs make.
    enum { FIRST_TERMINAL = 136, LAST_TERMINAL = 143 };
    struct stat about;
    if (!serial_ports.folder[0] || syscall(SYS_fstat, fd, &about) < 0 ||
        !S_ISCHR(about.st_mode) || major(about.st_rdev) < FIRST_TERMINAL ||
        major(about.st_rdev) > LAST_TERMINAL)
        return -1;
    int numbers[MOST];
    for (int left = list_offered(&serial_ports, numbers); left > 0; left--)
        if (read_about(numbers[left - 1], NULL) == about.st_rdev)
            return numbers[left - 1];
    return -1;
}

// Returns Fae's answer, or minus one. `file` is for what comes with it.
static int ask(int number, int what, uint32_t first, uint32_t second, int *file, int flags) {
    int fd = connect_to(&serial_ports.address, SOCK_SEQPACKET, O_CLOEXEC);
    if (fd < 0)
        return fd;
    uint32_t request[] = {number, what, first, second};
    int32_t answer = 0;
    union {
        char bytes[CMSG_SPACE(sizeof(int))];
        struct cmsghdr header;
    } more;
    struct iovec text = {&answer, sizeof answer};
    struct msghdr message = {.msg_iov = &text,
                             .msg_iovlen = 1,
                             .msg_control = more.bytes,
                             .msg_controllen = sizeof more.bytes};
    ssize_t length = send(fd, request, sizeof request, MSG_NOSIGNAL);
    if (length > 0)
        do
            length = recvmsg(fd, &message, flags & O_CLOEXEC ? MSG_CMSG_CLOEXEC : 0);
        while (length < 0 && errno == EINTR);
    syscall(SYS_close, fd);
    if (length != sizeof answer)
        return fail(EIO);
    if (answer < 0)
        return fail(-answer);
    struct cmsghdr *header = CMSG_FIRSTHDR(&message);
    if (file && header && header->cmsg_type == SCM_RIGHTS)
        memcpy(file, CMSG_DATA(header), sizeof *file);
    return answer;
}

int open_serial_port(int number, int flags) {
    int fd = -1;
    if (ask(number, OPEN, 0, 0, &fd, flags) < 0)
        return -1;
    if (fd < 0)
        return fail(EIO);
    if (flags & O_NONBLOCK)
        fcntl(fd, F_SETFL, O_RDWR | O_NONBLOCK);
    return fd;
}

// The bits in the kernel's settings that only a real port knows. The kernel drops them.
static const uint32_t REAL = CSIZE | PARENB | PARODD;

static uint32_t speed_of(uint32_t control) {
    static const struct {
        uint32_t name, speed;
    } SPEEDS[] = {
        {B50, 50},           {B75, 75},           {B110, 110},         {B134, 134},
        {B150, 150},         {B200, 200},         {B300, 300},         {B600, 600},
        {B1200, 1200},       {B1800, 1800},       {B2400, 2400},       {B4800, 4800},
        {B9600, 9600},       {B19200, 19200},     {B38400, 38400},     {B57600, 57600},
        {B115200, 115200},   {B230400, 230400},   {B460800, 460800},   {B500000, 500000},
        {B576000, 576000},   {B921600, 921600},   {B1000000, 1000000}, {B1152000, 1152000},
        {B1500000, 1500000}, {B2000000, 2000000}, {B2500000, 2500000}, {B3000000, 3000000},
        {B3500000, 3500000}, {B4000000, 4000000},
    };
    for (size_t i = 0; i < COUNT(SPEEDS); i++)
        if (SPEEDS[i].name == (control & CBAUD))
            return SPEEDS[i].speed;
    return 0;
}

static int set(int number, uint32_t input, uint32_t control, uint32_t speed) {
    uint32_t what = 5 + (control & CSIZE) / CS6;
    if (control & CSTOPB)
        what |= TWO_STOPS;
    if (control & PARENB)
        what |= control & PARODD ? ODD : EVEN;
    if (control & CRTSCTS)
        what |= HARDWARE;
    else if (input & (IXON | IXOFF))
        what |= SOFTWARE;
    return ask(number, SET, what, speed, NULL, 0) < 0 ? -1 : 0;
}

static uint32_t real_bits(int number) {
    int what = ask(number, GET, 0, 0, NULL, 0);
    if (what < 0)
        return CS8;
    return ((what & 15) - 5) * CS6 | (what & (ODD | EVEN) ? PARENB : 0) |
           (what & ODD ? PARODD : 0);
}

// The C library's numbers for each way to set them are one less than the kernel's.
PUBLIC int tcsetattr(int fd, int how, const struct termios *settings) {
    int number = port_of(fd);
    if (number < 0)
        return NEXT(tcsetattr, fd, how, settings);
    struct termios own = *settings;
    own.c_cflag = (own.c_cflag & ~REAL) | CS8;
    int result = NEXT(tcsetattr, fd, how, &own);
    uint32_t speed = speed_of(settings->c_cflag);
    return result ? result : set(number, settings->c_iflag, settings->c_cflag, speed);
}

PUBLIC int tcgetattr(int fd, struct termios *settings) {
    int number = port_of(fd), result = NEXT(tcgetattr, fd, settings);
    if (number >= 0 && result == 0)
        settings->c_cflag = (settings->c_cflag & ~REAL) | real_bits(number);
    return result;
}

static int give_break(int number, int millis) {
    if (ask(number, SET_LINES, BREAK, BREAK, NULL, 0) < 0)
        return -1;
    usleep(millis * 1000);
    return ask(number, SET_LINES, BREAK, 0, NULL, 0) < 0 ? -1 : 0;
}

// A quarter to half of a second is what the standard wants.
enum { SHORT_BREAK = 250 };

PUBLIC int tcsendbreak(int fd, int length) {
    int number = port_of(fd);
    return number < 0 ? NEXT(tcsendbreak, fd, length) : give_break(number, SHORT_BREAK);
}

static uint32_t lines_from(int asked) {
    return (asked & TIOCM_DTR ? DTR : 0) | (asked & TIOCM_RTS ? RTS : 0);
}

static int get_lines(int number, int *lines) {
    static const struct {
        int own, kernel;
    } NAMES[] = {
        {DTR, TIOCM_DTR}, {RTS, TIOCM_RTS}, {CTS, TIOCM_CTS},
        {DSR, TIOCM_DSR}, {RI, TIOCM_RI},   {CD, TIOCM_CD},
    };
    int now = ask(number, GET_LINES, 0, 0, NULL, 0);
    if (now < 0)
        return now;
    *lines = 0;
    for (size_t i = 0; i < COUNT(NAMES); i++)
        if (now & NAMES[i].own)
            *lines |= NAMES[i].kernel;
    return 0;
}

// The next function is the C library's `ioctl`.
bool control_serial_port(int fd, uint32_t request, void *about, int *result,
                         int (*next)(int, unsigned long, ...)) {
    // Most of what programs ask terminals isn't about ports, and shouldn't take longer.
    enum { NOTHING, LINES, STOPS, SETS, GETS } what = NOTHING;
    switch (request) {
    case TIOCMGET:
    case TIOCMSET:
    case TIOCMBIS:
    case TIOCMBIC:
        what = LINES;
        break;
    case TIOCSBRK:
    case TIOCCBRK:
    case TCSBRK:
    case TCSBRKP:
        what = STOPS;
        break;
    case TCSETS:
    case TCSETSW:
    case TCSETSF:
    case SET_WITH_SPEED(0):
    case SET_WITH_SPEED(1):
    case SET_WITH_SPEED(2):
        what = SETS;
        break;
    case TCGETS:
    case GET_WITH_SPEED:
        what = GETS;
        break;
    }
    int number = what ? port_of(fd) : -1;
    if (number < 0)
        return false;
    if (what != STOPS && !about) {
        *result = fail(EFAULT);
        return true;
    }
    switch (what) {
    case LINES: {
        if (request == TIOCMGET) {
            *result = get_lines(number, about);
            break;
        }
        uint32_t asked = lines_from(*(int *)about);
        uint32_t which = request == TIOCMSET ? DTR | RTS : asked;
        uint32_t values = request == TIOCMBIC ? 0 : asked;
        *result = ask(number, SET_LINES, which, values, NULL, 0) < 0 ? -1 : 0;
        break;
    }
    case STOPS:
        if (request == TCSBRKP)
            *result = give_break(number, about ? (int)(intptr_t)about * 100 : SHORT_BREAK);
        else if (request != TCSBRK)
            *result = ask(number, SET_LINES, BREAK, request == TIOCSBRK ? BREAK : 0, NULL, 0) < 0
                          ? -1
                          : 0;
        else if (!about)
            *result = give_break(number, SHORT_BREAK);
        else
            // This only waits until everything is sent.
            return false;
        break;
    case SETS: {
        bool has_speed = request != TCSETS && request != TCSETSW && request != TCSETSF;
        struct settings own = {0};
        memcpy(&own, about, has_speed ? sizeof own : offsetof(struct settings, speed_in));
        uint32_t control = own.control;
        own.control = (control & ~REAL) | CS8;
        *result = next(fd, request, &own);
        // Without a name, the speed is a number.
        bool is_named = !has_speed || (control & CBAUD) != CBAUDEX;
        uint32_t speed = is_named ? speed_of(control) : own.speed_out;
        if (*result == 0)
            *result = set(number, own.input, control, speed);
        break;
    }
    default: {
        *result = next(fd, request, about);
        struct settings *own = about;
        if (*result == 0)
            own->control = (own->control & ~REAL) | real_bits(number);
    }
    }
    return true;
}
