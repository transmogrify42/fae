#!/usr/bin/env python3
"""Checks that Chrome uses the real GPU inside a Fae desktop.

Run it inside the desktop, as an ordinary user. It starts Chrome with its sandbox on and
no graphics flags, then asks Chrome what it is using, also for two videos that it plays.
Works with Python 3.6.
"""

import argparse
import base64
import glob
import http.client
import http.server
import json
import os
import shutil
import socket
import socketserver
import struct
import subprocess
import sys
import tempfile
import threading
import time

SOFTWARE = ("swiftshader", "llvmpipe", "softpipe", "software", "basic render")

PAGE = b"""<!doctype html><title>Fae</title><body style="margin:0;background:#123">
<canvas id=c width=900 height=500></canvas><script>
const gl = c.getContext('webgl2') || c.getContext('webgl');
(function draw(t) {
  if (!gl) return;
  gl.clearColor(Math.sin(t / 500) / 2 + .5, .4, .7, 1); gl.clear(gl.COLOR_BUFFER_BIT);
  window.frames_drawn = (window.frames_drawn || 0) + 1; requestAnimationFrame(draw);
})(0);
async function facts() {
  const info = gl && gl.getExtension('WEBGL_debug_renderer_info');
  const start = window.frames_drawn;
  await new Promise(done => setTimeout(done, 2000));
  let adapter = navigator.gpu && await navigator.gpu.requestAdapter();
  let a = adapter && adapter.info;
  return JSON.stringify({
    webgl: gl ? gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER) : null,
    fps: gl ? (window.frames_drawn - start) / 2 : 0,
    webgpu: a ? [a.vendor, a.architecture, a.device, a.description].join(' ').trim() : null,
  });
}
// Records a moving picture and plays it, so that Chrome has to choose a decoder.
async function play(type) {
  if (!MediaRecorder.isTypeSupported(type)) return false;
  const big = document.createElement('canvas');
  big.width = 1280; big.height = 720;
  const pen = big.getContext('2d');
  const timer = setInterval(() => {
    pen.fillStyle = `hsl(${performance.now() / 5 % 360} 80% 50%)`;
    pen.fillRect(performance.now() % 1200, 0, 300, 720);
  }, 16);
  const recorder = new MediaRecorder(big.captureStream(60), {mimeType: type});
  const parts = [];
  recorder.ondataavailable = event => parts.push(event.data);
  const recorded = new Promise(done => recorder.onstop = done);
  recorder.start();
  await new Promise(done => setTimeout(done, 1500));
  recorder.stop();
  await recorded;
  clearInterval(timer);
  const video = document.createElement('video');
  video.muted = true; video.width = 640;
  document.body.append(video);
  video.src = URL.createObjectURL(new Blob(parts, {type}));
  const ended = new Promise((done, failed) => {
    video.onended = () => done(true);
    video.onerror = () => failed(video.error.message);
  });
  await video.play();
  await ended;
  video.remove();
  return true;
}</script>"""

VIDEOS = [
    ("H.264 video", "video/mp4;codecs=avc1.42001f"),
    ("VP9 video", "video/webm;codecs=vp9"),
]


class DevTools:
    """Just enough of a WebSocket client to talk to Chrome."""

    def __init__(self, port, path):
        self.socket = socket.create_connection(("127.0.0.1", port), timeout=30)
        key = base64.b64encode(os.urandom(16)).decode()
        self.socket.sendall(
            ("GET %s HTTP/1.1\r\nHost: 127.0.0.1:%d\r\nUpgrade: websocket\r\n"
             "Connection: Upgrade\r\nSec-WebSocket-Key: %s\r\n"
             "Sec-WebSocket-Version: 13\r\n\r\n" % (path, port, key)).encode()
        )
        self.stream = self.socket.makefile("rb")
        if b" 101 " not in self.stream.readline():
            raise RuntimeError("Chrome refused the debugging connection")
        while self.stream.readline().strip():
            pass
        self.last = 0
        self.events = []

    def ask(self, method, **params):
        self.last += 1
        data = json.dumps({"id": self.last, "method": method, "params": params}).encode()
        # Clients must mask what they send. A mask of zeros leaves it unchanged.
        header = b"\x81\xfe" + struct.pack(">H", len(data)) + b"\0\0\0\0"
        self.socket.sendall(header + data)
        while True:
            answer = json.loads(self.message().decode())
            if answer.get("id") == self.last:
                if "error" in answer:
                    raise RuntimeError(answer["error"]["message"])
                return answer["result"]
            self.events.append(answer)

    def message(self):
        text = b""
        while True:
            first, size = self.stream.read(2)
            if size == 126:
                size = struct.unpack(">H", self.stream.read(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self.stream.read(8))[0]
            text += self.stream.read(size)
            if first & 0x80:
                return text


class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(PAGE)

    def log_message(self, *_):
        pass


class Server(socketserver.ThreadingMixIn, http.server.HTTPServer):
    """Threaded, because Chrome opens a spare connection and sends nothing on it."""

    daemon_threads = True


def wait_for(what, check, seconds=40):
    end = time.time() + seconds
    while time.time() < end:
        found = check()
        if found:
            return found
        time.sleep(0.3)
    sys.exit("Gave up waiting for " + what)


def sandboxed(profile):
    """Whether Chrome's page processes are locked down, and Chrome was not told otherwise."""
    pages = []
    for folder in glob.glob("/proc/[0-9]*"):
        try:
            with open(folder + "/cmdline", "rb") as file:
                command = file.read().decode(errors="replace").replace("\0", " ")
            with open(folder + "/status") as file:
                status = file.read()
        except OSError:
            continue
        if profile in command and "--no-sandbox" in command:
            return False
        if "--type=renderer" in command and "chrom" in command:
            pages.append("Seccomp:\t2" in status)
    return bool(pages) and all(pages)


def is_hardware(name):
    return bool(name) and not any(word in name.lower() for word in SOFTWARE)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chrome", default="google-chrome")
    parser.add_argument("--hold", type=float, default=0, help="seconds to stay open")
    options = parser.parse_args()
    if not shutil.which(options.chrome):
        sys.exit(options.chrome + " was not found")

    server = Server(("127.0.0.1", 0), Page)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    address = "http://localhost:%d/" % server.server_port
    with tempfile.TemporaryDirectory() as profile:
        chrome = subprocess.Popen(
            [options.chrome, "--user-data-dir=" + profile, "--remote-debugging-port=0",
             "--no-first-run", "--no-default-browser-check",
             # A desktop with no login password would ask for a keyring password first.
             "--password-store=basic", address]
        )
        try:
            failed = check(chrome, profile, address)
            sys.stdout.flush()
            time.sleep(options.hold)
        finally:
            chrome.terminate()
            chrome.wait()
            time.sleep(1)
    return 1 if failed else 0


def decoder(page, kind):
    """Plays a video of this kind. Returns whether the GPU decoded it, and what did."""
    page.events.clear()
    answer = page.ask("Runtime.evaluate", expression="play(%s)" % json.dumps(kind),
                      awaitPromise=True, userGesture=True)
    if "exceptionDetails" in answer:
        return False, "did not play: %s" % answer["result"].get("value", "no reason")
    if not answer["result"].get("value"):
        return False, "this browser can't record it"
    found = {}
    for event in page.events:
        if event.get("method") == "Media.playerPropertiesChanged":
            for item in event["params"]["properties"]:
                found[item["name"]] = item["value"]
    name = found.get("kVideoDecoderName", "unknown decoder")
    return found.get("kIsPlatformVideoDecoder") == "true", name


def check(chrome, profile, address):
    port_file = os.path.join(profile, "DevToolsActivePort")

    def read_port():
        if chrome.poll() is not None:
            sys.exit("Chrome stopped with status %d" % chrome.returncode)
        if os.path.exists(port_file):
            with open(port_file) as file:
                return file.read().split()
        return None

    port, browser_path = wait_for("Chrome", read_port)
    port = int(port)

    def find_page():
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        connection.request("GET", "/json/list")
        targets = json.loads(connection.getresponse().read().decode())
        return next((t for t in targets if t["url"] == address), None)

    page_path = wait_for("the test page", find_page)["webSocketDebuggerUrl"].split(str(port))[1]
    page = DevTools(port, page_path)

    def loaded():
        ready = page.ask("Runtime.evaluate", expression="typeof facts == 'function'")
        return ready["result"].get("value")

    wait_for("the test page to load", loaded)
    answer = page.ask("Runtime.evaluate", expression="facts()", awaitPromise=True)
    if "exceptionDetails" in answer:
        sys.exit("The test page failed: " + answer["result"].get("description", "no reason"))
    facts = json.loads(answer["result"]["value"])
    browser = DevTools(port, browser_path)
    gpu = browser.ask("SystemInfo.getInfo")["gpu"]
    features = gpu.get("featureStatus", {})
    page.ask("Media.enable")
    videos = [(name, *decoder(page, kind)) for name, kind in VIDEOS]

    print("Browser          " + browser.ask("Browser.getVersion")["product"])
    results = [("Sandbox", sandboxed(profile), "on" if sandboxed(profile) else "OFF")]
    for name, key in [("Compositing", "gpu_compositing"), ("Rasterization", "rasterization")]:
        status = features.get(key, "unknown")
        results.append((name, status.startswith("enabled"), status))
    webgl = "%s, %.0f frames per second" % (facts["webgl"], facts["fps"])
    results.append(("WebGL", is_hardware(facts["webgl"]), webgl))
    results.append(("WebGPU", is_hardware(facts["webgpu"]), facts["webgpu"] or "no adapter"))
    results.extend(videos)
    for name, good, detail in results:
        print("%-5s %-15s %s" % ("PASS" if good else "FAIL", name, detail))
    return [name for name, good, _ in results if not good]


if __name__ == "__main__":
    sys.exit(main())
