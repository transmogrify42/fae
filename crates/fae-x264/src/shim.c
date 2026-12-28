// The few x264 calls that Fae needs. x264's settings are one large struct that changes
// between versions, so it is filled in here instead of being described in Rust.

#include <stdint.h>
#include <stdlib.h>
#include <x264.h>

struct encoder {
    x264_t *x264;
    int64_t frame;
    int is_fast;
    float *offsets; // To the quality of each block of 16 by 16 pixels.
};

// Limits the size of each frame. x264 describes this as a buffer that every frame may empty
// and that is full again for the next one.
static void set_limit(x264_param_t *p, int kilobits) {
    p->rc.i_vbv_max_bitrate = kilobits * p->i_fps_num;
    p->rc.i_vbv_buffer_size = kilobits;
}

static size_t blocks(int pixels) {
    return (pixels + 15) / 16;
}

struct encoder *fae_x264_open(int width, int height, int full_color, int frames_per_second,
                              int threads, int quality, int is_fast, int more_effort) {
    x264_param_t p;
    if (x264_param_default_preset(&p, "ultrafast", "zerolatency") < 0)
        return NULL;
    p.i_width = width;
    p.i_height = height;
    p.i_csp = full_color ? X264_CSP_I444 : X264_CSP_I420;
    p.i_threads = threads;
    p.i_fps_num = frames_per_second;
    p.i_fps_den = 1;
    p.b_vfr_input = 0;
    // Whole pictures are large, so they are sent only when asked for.
    p.i_keyint_max = X264_KEYINT_MAX_INFINITE;
    p.i_scenecut_threshold = 0;
    p.b_repeat_headers = 1;
    p.b_annexb = 1;
    // These make up for much of what "ultrafast" loses, and take little longer.
    p.b_cabac = 1;
    p.b_deblocking_filter = 1;
    if (more_effort) {
        p.analyse.intra = X264_ANALYSE_I4x4 | X264_ANALYSE_I8x8;
        p.analyse.inter = p.analyse.intra | X264_ANALYSE_PSUB16x16;
        p.analyse.b_transform_8x8 = 1;
        p.analyse.i_me_method = X264_ME_HEX;
        p.analyse.i_subpel_refine = 4;
        p.analyse.i_trellis = 1;
    }
    if (is_fast) {
        // Encoding and decoding take about half as long without these. The first needs more data,
        // and the second leaves out what only bad pictures need.
        p.b_cabac = 0;
        p.b_deblocking_filter = 0;
        // x264 doesn't look at a picture twice then, but it can't limit the size either.
        p.rc.i_rc_method = X264_RC_CQP;
        p.rc.i_qp_constant = quality;
        // Every frame says its own quantizer. x264 allows those between what these two make of the
        // constant one, which is 19 less and 19 more.
        p.rc.f_ip_factor = p.rc.f_pb_factor = 10;
        p.rc.i_aq_mode = X264_AQ_NONE;
    } else {
        p.rc.i_rc_method = X264_RC_CRF;
        p.rc.f_rf_constant = quality;
        set_limit(&p, 1000);
        // Without this, `offsets` have no effect. x264 has no other use for it at this strength.
        p.rc.i_aq_mode = X264_AQ_VARIANCE;
        p.rc.f_aq_strength = 1e-6f;
    }
    // BT.709, with the limited range that every decoder expects.
    p.vui.b_fullrange = 0;
    p.vui.i_colorprim = p.vui.i_transfer = p.vui.i_colmatrix = 1;
    p.i_log_level = X264_LOG_ERROR;
    // Allows `same`.
    p.analyse.b_mb_info = 1;
    if (x264_param_apply_profile(&p, full_color ? "high444" : "high") < 0)
        return NULL;

    struct encoder *e = calloc(1, sizeof *e);
    if (!e)
        return NULL;
    e->is_fast = is_fast;
    e->offsets = malloc(blocks(width) * blocks(height) * sizeof *e->offsets);
    e->x264 = e->offsets ? x264_encoder_open(&p) : NULL;
    if (!e->x264) {
        free(e->offsets);
        free(e);
        return NULL;
    }
    return e;
}

// A negative quantizer lets x264 choose the quality. Otherwise only the rows from `top` to
// `bottom` are encoded with it, and the rest stays as it was in the last frame. If the encoder
// `is_fast`, it needs a quantizer, and that counts for all rows.
// `same` has X264_MBINFO_CONSTANT for each block that hasn't changed since the last frame, and 0 for all
// others. It can be NULL.
// `moved` says how many pixels further down the content was in the last frame, or 0.
// `worse_by` says by how much the limit made the quantizer higher than it should be.
// Returns the size of the frame, which x264 owns until the next call, or a negative number.
int fae_x264_encode(struct encoder *e, const uint8_t *const planes[3], const int strides[3],
                    int whole, int quantizer, int top, int bottom, int kilobits,
                    const uint8_t *same, int moved, const uint8_t **data, float *worse_by) {
    x264_param_t p;
    x264_encoder_parameters(e->x264, &p);
    if (!e->is_fast && p.rc.i_vbv_buffer_size != kilobits) {
        set_limit(&p, kilobits);
        if (x264_encoder_reconfig(e->x264, &p) < 0)
            return -1;
    }
    x264_picture_t in, out;
    x264_picture_init(&in);
    in.img.i_csp = p.i_csp;
    in.img.i_plane = 3;
    for (int i = 0; i < 3; i++) {
        // x264 only reads these.
        in.img.plane[i] = (uint8_t *)planes[i];
        in.img.i_stride[i] = strides[i];
    }
    // x264 only reads this too.
    in.prop.mb_info = (uint8_t *)same;
    in.prop.i_moved = moved;
    in.i_pts = e->frame++;
    in.i_type = whole ? X264_TYPE_IDR : X264_TYPE_AUTO;
    in.i_qpplus1 = quantizer < 0 ? X264_QP_AUTO : quantizer + 1;
    if (quantizer >= 0 && !e->is_fast) {
        size_t across = blocks(p.i_width), down = blocks(p.i_height);
        for (size_t i = 0; i < across * down; i++) {
            int row = i / across * 16;
            // At the worst quality, small differences to the last frame are left out.
            e->offsets[i] = row >= top && row < bottom ? 0 : 51 - quantizer;
        }
        in.prop.quant_offsets = e->offsets;
    }
    x264_nal_t *nals;
    int count;
    int size = x264_encoder_encode(e->x264, &nals, &count, &in, &out);
    *data = size > 0 ? nals[0].p_payload : NULL;
    *worse_by = quantizer < 0 ? out.prop.f_crf_avg - p.rc.f_rf_constant : 0;
    return size;
}

void fae_x264_close(struct encoder *e) {
    x264_encoder_close(e->x264);
    free(e->offsets);
    free(e);
}
