// The few x264 calls that Fae needs. x264's settings are one large struct that changes
// between versions, so it is filled in here instead of being described in Rust.

#include <stdint.h>
#include <stdlib.h>
#include <x264.h>

struct encoder {
    x264_t *x264;
    int64_t frame;
};

// x264 may save up an eighth of a second of what the connection carries for one frame.
static void set_rate(x264_param_t *p, int kilobits_per_second) {
    p->rc.i_vbv_max_bitrate = kilobits_per_second;
    p->rc.i_vbv_buffer_size = kilobits_per_second / 8;
}

struct encoder *fae_x264_open(int width, int height, int full_color, int frames_per_second,
                              int threads) {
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
    p.rc.i_rc_method = X264_RC_CRF;
    p.rc.f_rf_constant = 23;
    set_rate(&p, 20000);
    // BT.709, with the limited range that every decoder expects.
    p.vui.b_fullrange = 0;
    p.vui.i_colorprim = p.vui.i_transfer = p.vui.i_colmatrix = 1;
    p.i_log_level = X264_LOG_ERROR;
    if (x264_param_apply_profile(&p, full_color ? "high444" : "high") < 0)
        return NULL;

    struct encoder *e = calloc(1, sizeof *e);
    if (e && !(e->x264 = x264_encoder_open(&p))) {
        free(e);
        e = NULL;
    }
    return e;
}

// Returns the size of the frame, which x264 owns until the next call, or a negative number.
int fae_x264_encode(struct encoder *e, const uint8_t *const planes[3], const int strides[3],
                    int whole, int quantizer, int kilobits_per_second,
                    const uint8_t **data) {
    x264_param_t p;
    x264_encoder_parameters(e->x264, &p);
    if (p.rc.i_vbv_max_bitrate != kilobits_per_second) {
        set_rate(&p, kilobits_per_second);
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
    in.i_pts = e->frame++;
    in.i_type = whole ? X264_TYPE_IDR : X264_TYPE_AUTO;
    in.i_qpplus1 = quantizer < 0 ? X264_QP_AUTO : quantizer + 1;
    x264_nal_t *nals;
    int count;
    int size = x264_encoder_encode(e->x264, &nals, &count, &in, &out);
    *data = size > 0 ? nals[0].p_payload : NULL;
    return size;
}

void fae_x264_close(struct encoder *e) {
    x264_encoder_close(e->x264);
    free(e);
}
