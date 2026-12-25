#!/bin/bash
# Makes the Rust side of libva for `fae-va`, from the headers in `fae-vaapi`. It needs bindgen.
set -euo pipefail
cd "$(dirname "$0")/.."

functions='Initialize|Terminate|ErrorStr|SetInfoCallback|SetErrorCallback|GetConfigAttributes'
functions+='|(Create|Destroy)(Config|Context|Surfaces|Buffer|Image)|ExportSurfaceHandle|SyncSurface'
functions+='|MapBuffer|UnmapBuffer|BeginPicture|RenderPicture|EndPicture|GetImage'
types='VAEnc(Sequence|Picture|Slice)ParameterBufferH264|VAEncMiscParameterBuffer(ROI)?|VAEncROI'
types+='|VADRMPRIMESurfaceDescriptor|VACodedBufferSegment|VAEncPackedHeader(ParameterBuffer|Type)'
values='VA_(STATUS_SUCCESS|RC_CQP|RT_FORMAT_(YUV420|RGB32)|ENC_PACKED_HEADER_(SEQUENCE|SLICE)'
values+='|PICTURE_H264_(INVALID|SHORT_TERM_REFERENCE)|INVALID_(ID|SURFACE)|FOURCC_(NV12|BGRX)'
values+='|EXPORT_SURFACE_.*|SURFACE_ATTRIB_(SETTABLE|MEM_TYPE_DRM_PRIME_2|USAGE_HINT_.*)|PROGRESSIVE'
values+='|ATTRIB_NOT_SUPPORTED|LSB_FIRST|CODED_BUF_STATUS_SLICE_OVERFLOW_MASK)'

all=$(mktemp --suffix=.h)
trap 'rm "$all"' EXIT
printf '#include <va/%s.h>\n' va va_enc_h264 va_drmcommon > "$all"
bindgen "$all" --dynamic-loading Va --with-derive-default --no-layout-tests --no-doc-comments \
    --no-prepend-enum-name --merge-extern-blocks \
    --raw-line '// Made by scripts/bind-va.sh.' \
    --allowlist-function "va($functions)" --allowlist-type "$types" --allowlist-var "$values" \
    -- -Icrates/fae-vaapi/libva |
    # The newer libloading asks for more than bindgen knows.
    sed 's/P: AsRef<::std::ffi::OsStr>,/P: ::libloading::AsFilename,/' > crates/fae-va/src/va/sys.rs
