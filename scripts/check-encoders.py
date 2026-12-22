#!/usr/bin/env python3
"""Checks every encoding claim of `fae probe` with a real one-second encode.

Run it on a machine with a GPU:

    cargo build --release && scripts/check-encoders.py

It encodes a test picture on the GPU with FFmpeg, decodes it in software and looks at
the pixels. A stream that only says it is 4:4:4 fails: the picture has one-pixel color
lines that a 4:2:0 or 4:2:2 step anywhere on the way turns into a flat color. A 10-bit
stream must keep apart shades that 8 bits can't.

`--self-test` needs no GPU. It uses x264 and x265 to show that the check accepts real
4:4:4 and rejects fakes.

Exit status: 0 if everything claimed was checked and passed, 1 if anything failed, 2 if
nothing failed but something could not be checked.

Needs FFmpeg with ffprobe, and nvidia-smi for NVIDIA. 4:4:4 on AMD and Intel needs
FFmpeg 6.0 or later. Works with Python 3.6, which is what RHEL 8 has.
"""

import argparse
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
from array import array

WIDTH, HEIGHT, FRAMES = 640, 480, 60
LINES = 160  # Height of each of the two bands of color lines.
# How much of the lines' contrast must survive. Real 4:4:4 keeps nearly all of it at
# this quality. 4:2:0 keeps none.
MIN_CONTRAST = 0.8
MIN_LUMA_PSNR = 30.0
QP = "12"
TIMEOUT = 60

PASS, FAIL, UNCHECKED = "PASS", "FAIL", "NOT CHECKED"


class Unchecked(Exception):
    """The claim can't be tested with the tools on this machine."""


class Failed(Exception):
    """The claim was tested and is wrong."""


# The test picture ------------------------------------------------------------------


def picture(bits):
    """One frame as planar 4:4:4: a list with the Y, U and V planes."""
    scale = 1 << (bits - 8)
    low, high, middle = 90 * scale, 166 * scale, 128 * scale
    vertical = [low, high] * (WIDTH // 2)
    patch = WIDTH // 4
    y, u, v = [], [], []
    for row in range(HEIGHT):
        if row < LINES:  # Vertical one-pixel lines, in color only.
            y += [middle] * WIDTH
            u += vertical
            v += vertical[1:] + vertical[:1]
        elif row < 2 * LINES:  # Horizontal one-pixel lines, in color only.
            y += [middle] * WIDTH
            u += [vertical[row % 2]] * WIDTH
            v += [vertical[1 - row % 2]] * WIDTH
        elif row < HEIGHT - 32:  # Four shades, one step apart.
            y += [middle + 1 + x // patch for x in range(WIDTH)]
            u += [middle] * WIDTH
            v += [middle] * WIDTH
        else:  # A brightness ramp. `source` moves a white box across it.
            y += [(16 + x * 200 // WIDTH) * scale for x in range(WIDTH)]
            u += [middle] * WIDTH
            v += [middle] * WIDTH
    return [y, u, v]


def packed(values, bits):
    if bits == 8:
        return bytes(bytearray(values))
    data = array("H", values)
    if sys.byteorder == "big":
        data.byteswap()
    return data.tobytes()


def source(bits):
    """The raw video given to the encoder, one frame at a time."""
    size = 1 if bits == 8 else 2
    white = packed([235 << (bits - 8)] * 16, bits)
    planes = picture(bits)
    luma = bytearray(packed(planes[0], bits))
    color = packed(planes[1], bits) + packed(planes[2], bits)
    for frame in range(FRAMES):
        moved = bytearray(luma)
        for row in range(HEIGHT - 24, HEIGHT - 8):
            start = (row * WIDTH + frame * 8) * size
            moved[start : start + len(white)] = white
        yield bytes(moved) + color


# Checking a decoded video -----------------------------------------------------------


def mean(values):
    return sum(values) / float(len(values))


def check_video(ffmpeg, ffprobe, path, chroma, bits):
    """Raises Failed unless the file really is what it was claimed to be."""
    probe = run(
        [ffprobe, "-v", "error", "-select_streams", "v:0", "-show_entries",
         "stream=pix_fmt,profile", "-of", "json", path]
    )
    stream = json.loads(probe.decode())["streams"][0]
    wanted = "yuv" + chroma.replace(":", "") + "p" + ("" if bits == 8 else "%dle" % bits)
    # The j formats only differ in brightness range.
    actual = stream.get("pix_fmt", "unknown").replace("yuvj", "yuv")
    if actual != wanted:
        raise Failed("the stream is %s, not %s" % (actual, wanted))

    # No -pix_fmt here, so nothing is converted.
    data = run([ffmpeg, "-v", "error", "-i", path, "-f", "rawvideo", "-"])
    size = 1 if bits == 8 else 2
    luma_size = WIDTH * HEIGHT
    color_size = {"4:4:4": luma_size, "4:2:2": luma_size // 2, "4:2:0": luma_size // 4}[chroma]
    frame_size = (luma_size + 2 * color_size) * size
    if len(data) != FRAMES * frame_size:
        raise Failed("%.1f of %d frames came back" % (len(data) / float(frame_size), FRAMES))

    peak = (1 << bits) - 1
    expected = picture(bits)
    contrast, psnr = 1.0, 100.0
    for index in (0, FRAMES // 2, FRAMES - 1):
        frame = array("B" if bits == 8 else "H")
        frame.frombytes(data[index * frame_size : (index + 1) * frame_size])
        if bits > 8 and sys.byteorder == "big":
            frame.byteswap()
        # Leave out the rows with the moving box.
        still = range(0, (HEIGHT - 32) * WIDTH, 7)
        error = mean([(frame[i] - expected[0][i]) ** 2 for i in still])
        psnr = min(psnr, 10 * math.log10(peak * peak / max(error, 1e-9)))
        if psnr < MIN_LUMA_PSNR:
            raise Failed("the picture is damaged (brightness PSNR %.1f dB)" % psnr)
        if bits > 8:
            check_shades(frame)
        if chroma == "4:4:4":
            contrast = min(contrast, line_contrast(frame, luma_size, expected))
            if contrast < MIN_CONTRAST:
                raise Failed(
                    "NOT REALLY 4:4:4: the stream says %s, but only %d%% of the one-pixel "
                    "color lines survived" % (actual, max(0, round(contrast * 100)))
                )
    result = "%s, profile %s, PSNR %.0f dB" % (actual, stream.get("profile", "unknown"), psnr)
    if chroma == "4:4:4":
        result += ", %d%% of one-pixel color contrast kept" % round(contrast * 100)
    return result


def line_contrast(frame, luma_size, expected):
    """The worst share of color contrast kept, over both directions and both planes."""
    worst = 1.0
    for plane in (1, 2):
        for band, step in ((0, 1), (LINES, WIDTH)):
            kept = wanted = 0
            for row in range(band + 16, band + LINES - 16, 2):
                for x in range(16, WIDTH - 16, 6):
                    at = row * WIDTH + x
                    sign = 1 if expected[plane][at] < expected[plane][at + step] else -1
                    start = plane * luma_size + at
                    kept += sign * (frame[start + step] - frame[start])
                    wanted += abs(expected[plane][at + step] - expected[plane][at])
            worst = min(worst, kept / float(wanted))
    return worst


def check_shades(frame):
    patch = WIDTH // 4
    shades = []
    for index in range(4):
        values = []
        for row in range(2 * LINES + 24, HEIGHT - 56, 4):
            start = row * WIDTH + index * patch
            values += frame[start + 24 : start + patch - 24]
        shades.append(mean(values))
    if any(b - a < 0.5 for a, b in zip(shades, shades[1:])):
        raise Failed(
            "NOT REALLY 10-BIT: four neighboring shades came back as "
            + ", ".join("%.1f" % shade for shade in shades)
        )


# Encoding ---------------------------------------------------------------------------


def run(command, **options):
    try:
        done = subprocess.run(
            command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=TIMEOUT, **options
        )
    except subprocess.TimeoutExpired:
        raise Failed("%s did not finish in %d seconds" % (os.path.basename(command[0]), TIMEOUT))
    if done.returncode != 0:
        lines = done.stderr.decode(errors="replace").strip().splitlines()
        # FFmpeg gives the cause first and its consequences after it.
        raise Failed("; ".join(lines[:3]) or "%s failed" % command[0])
    return done.stdout


def encode(ffmpeg, path, bits, before, filters, after, env=None):
    raw = b"".join(source(bits))
    command = [ffmpeg, "-hide_banner", "-v", "error", "-y"] + before
    command += ["-f", "rawvideo", "-pix_fmt", "yuv444p" if bits == 8 else "yuv444p10le"]
    command += ["-s", "%dx%d" % (WIDTH, HEIGHT), "-r", str(FRAMES), "-i", "-"]
    command += ["-vf", filters, "-an"] + after + [path]
    run(command, input=raw, env=env)


class Tools:
    def __init__(self, ffmpeg):
        self.ffmpeg = shutil.which(ffmpeg)
        if not self.ffmpeg:
            sys.exit("FFmpeg was not found. Install it or give its path with --ffmpeg")
        beside = os.path.join(os.path.dirname(self.ffmpeg), "ffprobe")
        self.ffprobe = beside if os.path.exists(beside) else shutil.which("ffprobe")
        if not self.ffprobe:
            sys.exit("ffprobe was not found. It normally comes with FFmpeg")
        self.version = run([self.ffmpeg, "-version"]).decode().splitlines()[0]
        self.encoders = self.names("-encoders")
        self.formats = self.names("-pix_fmts")

    def names(self, option):
        lines = run([self.ffmpeg, "-hide_banner", option]).decode().splitlines()
        return {line.split()[1] for line in lines if len(line.split()) > 1}

    def require(self, encoder, pixel_format):
        if encoder not in self.encoders:
            raise Unchecked("this FFmpeg has no %s encoder" % encoder)
        if pixel_format not in self.formats:
            raise Unchecked("this FFmpeg is too old for %s frames" % pixel_format)


CODECS = {"h264": "h264", "h265": "hevc", "av1": "av1"}


def nvidia_gpus():
    """NVIDIA's index and driver version for each PCI address."""
    if not shutil.which("nvidia-smi"):
        raise Unchecked("nvidia-smi was not found, so the GPU can't be selected")
    query = "--query-gpu=index,pci.bus_id,driver_version"
    text = run(["nvidia-smi", query, "--format=csv,noheader"]).decode()
    gpus = {}
    for line in text.strip().splitlines():
        index, address, version = [part.strip() for part in line.split(",")]
        # nvidia-smi writes 00000000:3B:00.0 where Linux writes 0000:3b:00.0.
        gpus[address.lower()[-12:]] = (index, version)
    return gpus


def encode_nvenc(tools, gpu, fmt, chroma, bits, path):
    pixels = {
        ("4:2:0", 8): "yuv420p",
        ("4:2:0", 10): "p010le",
        ("4:4:4", 8): "yuv444p",
        ("4:4:4", 10): "yuv444p16le",  # NVENC uses the top 10 bits.
    }.get((chroma, bits))
    if not pixels:
        raise Unchecked("this script has no NVENC test for %s %d-bit" % (chroma, bits))
    encoder = CODECS[fmt] + "_nvenc"
    tools.require(encoder, pixels)
    gpus = nvidia_gpus()
    if gpu.get("pci_address") not in gpus:
        raise Unchecked("nvidia-smi does not list this GPU")
    env = dict(os.environ, CUDA_DEVICE_ORDER="PCI_BUS_ID")
    env["CUDA_VISIBLE_DEVICES"] = gpus[gpu["pci_address"]][0]
    after = ["-c:v", encoder, "-gpu", "0", "-rc", "constqp", "-qp", QP]
    encode(tools.ffmpeg, path, bits, [], "format=" + pixels, after, env)


def encode_vaapi(tools, gpu, fmt, chroma, bits, path):
    if chroma == "4:4:4" and fmt != "h265":
        raise Unchecked("FFmpeg can't encode 4:4:4 %s with VA-API" % fmt)
    pixels = {
        ("4:2:0", 8): "nv12",
        ("4:2:0", 10): "p010le",
        ("4:4:4", 8): "vuyx",
        ("4:4:4", 10): "xv30le",
    }.get((chroma, bits))
    if not pixels:
        raise Unchecked("this script has no VA-API test for %s %d-bit" % (chroma, bits))
    encoder = CODECS[fmt] + "_vaapi"
    tools.require(encoder, pixels)
    before = ["-init_hw_device", "vaapi=gpu:" + gpu["render_node"], "-filter_hw_device", "gpu"]
    filters = "format=%s,hwupload" % pixels
    after = ["-c:v", encoder, "-rc_mode", "CQP", "-qp", QP]
    try:
        encode(tools.ffmpeg, path, bits, before, filters, after)
    except Failed as normal:
        # Some Intel GPUs only have the low-power encoder.
        try:
            encode(tools.ffmpeg, path, bits, before, filters, after + ["-low_power", "1"])
        except Failed as low_power:
            raise Failed("%s. In low-power mode: %s" % (normal, low_power))


ENCODE = {"NVENC": encode_nvenc, "VA-API": encode_vaapi}


# Running ----------------------------------------------------------------------------


def outcome(action):
    try:
        return PASS, action()
    except Failed as reason:
        return FAIL, str(reason)
    except Unchecked as reason:
        return UNCHECKED, str(reason)


def report(results, name, status, detail):
    print("%-12s %s\n             %s" % (status, name, detail), flush=True)
    results.append({"test": name, "status": status, "detail": detail})


def check_claims(tools, fae, folder, results):
    text = run([fae, "probe", "--json"]).decode()
    probe = json.loads(text)
    try:
        nvidia = nvidia_gpus()
    except (Failed, Unchecked):
        nvidia = {}
    system = probe["system"]
    print("System   %s, kernel %s" % (system["os"], os.uname().release))
    print("FFmpeg   " + tools.version)
    for gpu in probe["gpus"]:
        driver = gpu.get("driver") or "none"
        if gpu.get("pci_address") in nvidia:
            driver += " " + nvidia[gpu["pci_address"]][1]
        gpu["driver_version"] = driver
        print("GPU      %s, %s, driver %s" % (gpu["name"], gpu.get("pci_address"), driver))
    for problem in probe["problems"]:
        print("Problem  %s\n         Fix: %s" % (problem["what"], problem["fix"]))
    print("", flush=True)

    if not probe["gpus"]:
        report(results, "GPU", UNCHECKED, "fae probe found no GPU")
    for number, gpu in enumerate(probe["gpus"]):
        where = "%s (%s)" % (gpu["name"], gpu.get("pci_address") or gpu.get("render_node"))
        if gpu.get("encoders_unknown"):
            report(results, where, UNCHECKED, gpu["encoders_unknown"])
        elif not gpu["encoders"]:
            print("%-12s %s\n             fae probe claims no encoder" % ("NO CLAIM", where))
        for encoder in gpu["encoders"]:
            for mode in encoder["modes"]:
                fmt, chroma, bits = encoder["format"], mode["chroma"], mode["bits"]
                name = "%s %s %s %d-bit on %s" % (encoder["api"], fmt, chroma, bits, where)
                file = "%d-%s-%s-%d.mkv" % (number, fmt, chroma.replace(":", ""), bits)
                path = os.path.join(folder, file)

                def check():
                    if encoder["api"] not in ENCODE:
                        raise Unchecked("this script can't test %s" % encoder["api"])
                    ENCODE[encoder["api"]](tools, gpu, fmt, chroma, bits, path)
                    return check_video(tools.ffmpeg, tools.ffprobe, path, chroma, bits)

                report(results, name, *outcome(check))
    return probe


def self_test(tools, folder, results):
    """Software encodes with known answers, including fakes that must be rejected."""
    cases = [
        # name, encoder, filters, claimed color and bits, expected result
        ("real 4:4:4 H.264", "libx264", "format=yuv444p", "4:4:4", 8, None),
        ("real 4:4:4 H.265", "libx265", "format=yuv444p", "4:4:4", 8, None),
        ("real 4:4:4 10-bit H.265", "libx265", "format=yuv444p10le", "4:4:4", 10, None),
        ("real 4:2:0 H.264", "libx264", "format=yuv420p", "4:2:0", 8, None),
        ("real 4:2:0 10-bit H.265", "libx265", "format=yuv420p10le", "4:2:0", 10, None),
        ("4:2:0 claimed as 4:4:4", "libx264", "format=yuv420p", "4:4:4", 8, "not yuv444p"),
        ("4:2:0 stretched to 4:4:4", "libx265", "format=yuv420p,format=yuv444p",
         "4:4:4", 8, "NOT REALLY 4:4:4"),
        ("4:2:2 stretched to 4:4:4", "libx264", "format=yuv422p,format=yuv444p",
         "4:4:4", 8, "NOT REALLY 4:4:4"),
        ("4:2:0 stretched to 4:4:4 10-bit", "libx265", "format=yuv420p10le,format=yuv444p10le",
         "4:4:4", 10, "NOT REALLY 4:4:4"),
        ("8-bit stretched to 10-bit", "libx265", "format=yuv444p,format=yuv444p10le",
         "4:4:4", 10, "NOT REALLY 10-BIT"),
    ]
    print("FFmpeg   %s\n" % tools.version)
    for number, (name, encoder, filters, chroma, bits, wanted) in enumerate(cases):

        def check():
            tools.require(encoder, "yuv444p10le")
            path = os.path.join(folder, "self-%d.mkv" % number)
            after = ["-c:v", encoder, "-preset", "ultrafast", "-qp", QP]
            encode(tools.ffmpeg, path, bits, [], filters, after)
            try:
                detail = check_video(tools.ffmpeg, tools.ffprobe, path, chroma, bits)
            except Failed as reason:
                if wanted and wanted in str(reason):
                    return "rejected, as it should be: %s" % reason
                raise
            if wanted:
                raise Failed("accepted, but it should be rejected: " + detail)
            return detail

        report(results, name, *outcome(check))


def find_fae():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    for build in ("release", "debug"):
        path = os.path.join(root, "target", build, "fae")
        if os.path.exists(path):
            return path
    return "fae"


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--fae", default=find_fae(), help="the fae command to check")
    parser.add_argument("--ffmpeg", default="ffmpeg", help="the FFmpeg to use")
    parser.add_argument("--keep", metavar="FOLDER", help="keep the encoded videos here")
    parser.add_argument("--json", metavar="FILE", help="also write the results to this file")
    parser.add_argument("--self-test", action="store_true", help="test this script itself")
    options = parser.parse_args()

    tools = Tools(options.ffmpeg)
    results, probe = [], None
    with tempfile.TemporaryDirectory() as temporary:
        folder = options.keep or temporary
        os.makedirs(folder, exist_ok=True)
        if options.self_test:
            self_test(tools, folder, results)
        else:
            if not shutil.which(options.fae):
                sys.exit("%s was not found. Run cargo build, or give --fae" % options.fae)
            probe = check_claims(tools, options.fae, folder, results)

    count = {s: sum(r["status"] == s for r in results) for s in (PASS, FAIL, UNCHECKED)}
    print("\n%d passed, %d failed, %d not checked" % (count[PASS], count[FAIL], count[UNCHECKED]))
    if options.json:
        record = {
            "kernel": os.uname().release,
            "ffmpeg": tools.version,
            "probe": probe,
            "results": results,
        }
        with open(options.json, "w") as file:
            json.dump(record, file, indent=2)
            file.write("\n")
    if count[FAIL]:
        return 1
    # No result at all is not a pass either.
    return 2 if count[UNCHECKED] or not count[PASS] else 0


if __name__ == "__main__":
    sys.exit(main())
