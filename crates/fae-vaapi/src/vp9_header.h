// The parts of a VP9 frame header that NVIDIA's decoder needs but VA-API leaves out.

#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

struct vp9_segment {
    // Quantizer, loop filter, reference frame and skipping, in this order.
    bool enabled[4];
    int16_t value[4];
};

// Some of it stays the same until a frame changes it, so each stream needs its own.
struct vp9_header {
    // As the VP9 specification numbers them. 1 is BT.601 and 2 is BT.709.
    uint8_t color_space;
    bool full_range;

    bool filter_deltas_enabled;
    int8_t reference_deltas[4];
    int8_t mode_deltas[2];

    uint8_t quantizer;
    int8_t y_dc_delta;
    int8_t uv_dc_delta;
    int8_t uv_ac_delta;

    bool absolute_values;
    struct vp9_segment segments[8];
};

// Returns false if this isn't the start of a frame.
bool vp9_read_header(struct vp9_header *header, const uint8_t *data, size_t size);
