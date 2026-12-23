// Follows sections 6.2 and 7.2 of the VP9 bitstream specification, version 0.6.

#include "vp9_header.h"
#include <string.h>

struct reader {
    const uint8_t *data;
    size_t bits;
    size_t next;
};

// Past the end it reads zeros. The caller checks for that once, when it is done.
static unsigned take(struct reader *r, int count) {
    unsigned value = 0;
    for (; count > 0; count--, r->next++) {
        unsigned bit = r->next < r->bits ? r->data[r->next / 8] >> (7 - r->next % 8) & 1 : 0;
        value = value << 1 | bit;
    }
    return value;
}

static int take_signed(struct reader *r, int count) {
    int value = (int) take(r, count);
    return take(r, 1) ? -value : value;
}

static bool sync_code(struct reader *r) {
    return take(r, 24) == 0x498342;
}

static void color(struct vp9_header *h, struct reader *r, unsigned profile) {
    if (profile >= 2)
        take(r, 1); // 10 or 12 bits
    h->color_space = take(r, 3);
    bool subsampling = profile == 1 || profile == 3;
    if (h->color_space != 7) {
        h->full_range = take(r, 1);
        if (subsampling)
            take(r, 3);
    } else {
        // RGB
        h->full_range = true;
        if (subsampling)
            take(r, 1);
    }
}

static void render_size(struct reader *r) {
    if (take(r, 1))
        take(r, 32);
}

static void forget(struct vp9_header *h) {
    memset(h->segments, 0, sizeof h->segments);
    h->absolute_values = false;
    h->reference_deltas[0] = 1;
    h->reference_deltas[1] = 0;
    h->reference_deltas[2] = -1;
    h->reference_deltas[3] = -1;
    h->mode_deltas[0] = h->mode_deltas[1] = 0;
}

static void loop_filter(struct vp9_header *h, struct reader *r) {
    take(r, 6); // level
    take(r, 3); // sharpness
    h->filter_deltas_enabled = take(r, 1);
    if (h->filter_deltas_enabled && take(r, 1)) {
        for (int i = 0; i < 4; i++)
            if (take(r, 1))
                h->reference_deltas[i] = take_signed(r, 6);
        for (int i = 0; i < 2; i++)
            if (take(r, 1))
                h->mode_deltas[i] = take_signed(r, 6);
    }
}

static void segmentation(struct vp9_header *h, struct reader *r) {
    if (!take(r, 1))
        return;
    if (take(r, 1)) {
        for (int i = 0; i < 7; i++)
            if (take(r, 1))
                take(r, 8);
        bool temporal = take(r, 1);
        for (int i = 0; i < 3; i++)
            if (temporal && take(r, 1))
                take(r, 8);
    }
    if (take(r, 1)) {
        static const int bits[4] = {8, 6, 2, 0};
        h->absolute_values = take(r, 1);
        memset(h->segments, 0, sizeof h->segments);
        for (int i = 0; i < 8; i++)
            for (int j = 0; j < 4; j++) {
                struct vp9_segment *segment = &h->segments[i];
                segment->enabled[j] = take(r, 1);
                if (segment->enabled[j])
                    segment->value[j] = j < 2 ? take_signed(r, bits[j]) : (int) take(r, bits[j]);
            }
    }
}

bool vp9_read_header(struct vp9_header *header, const uint8_t *data, size_t size) {
    struct reader reader = {data, size * 8, 0}, *r = &reader;
    struct vp9_header h = *header;

    if (take(r, 2) != 2)
        return false;
    unsigned profile = take(r, 1);
    profile |= take(r, 1) << 1;
    if (profile == 3)
        take(r, 1);
    // Such a frame only repeats an old one.
    if (take(r, 1))
        return false;
    bool key = !take(r, 1);
    bool shown = take(r, 1);
    bool resilient = take(r, 1);
    bool intra = key;
    if (key) {
        if (!sync_code(r))
            return false;
        color(&h, r, profile);
        take(r, 32); // size
        render_size(r);
    } else {
        intra = shown ? false : take(r, 1);
        if (!resilient)
            take(r, 2); // which probabilities to reset
        if (intra) {
            if (!sync_code(r))
                return false;
            if (profile > 0) {
                color(&h, r, profile);
            } else {
                h.color_space = 1;
                h.full_range = false;
            }
            take(r, 8); // which references it replaces
            take(r, 32);
            render_size(r);
        } else {
            take(r, 8);
            take(r, 3 * 4); // references
            bool found = false;
            for (int i = 0; i < 3 && !found; i++)
                found = take(r, 1);
            if (!found)
                take(r, 32);
            render_size(r);
            take(r, 1); // precise motion
            if (!take(r, 1))
                take(r, 2); // interpolation
        }
    }
    if (!resilient)
        take(r, 2);
    take(r, 2);
    if (intra || resilient)
        forget(&h);
    loop_filter(&h, r);
    h.quantizer = take(r, 8);
    h.y_dc_delta = take(r, 1) ? take_signed(r, 4) : 0;
    h.uv_dc_delta = take(r, 1) ? take_signed(r, 4) : 0;
    h.uv_ac_delta = take(r, 1) ? take_signed(r, 4) : 0;
    segmentation(&h, r);
    if (r->next > r->bits)
        return false;
    *header = h;
    return true;
}
