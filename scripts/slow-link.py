#!/usr/bin/env python3
"""Passes UDP on like a slow or unreliable network would, to test Fae with it.

    scripts/slow-link.py wan 9000 127.0.0.1:8032

Then use port 9000 in the link instead of 8032. Delay is there and back together. Like a
real router, it lets data wait for up to 100 ms when there is too much, and then loses it.
"""

import asyncio
import random
import sys

# Delay in ms, loss in both directions, and speed towards the client in Mbit/s.
LINKS = {"lan": (1, 0, 1000), "wan": (80, 0.01, 20), "poor": (200, 0.03, 5)}
WAITING = 0.1


class Direction:
    def __init__(self, delay, loss, speed):
        self.delay, self.loss, self.speed = delay / 2000, loss, speed * 1e6 / 8
        self.free = 0  # When the link has sent everything that waits.

    def send(self, data, deliver):
        loop = asyncio.get_running_loop()
        now = loop.time()
        start = max(self.free, now)
        if start - now > WAITING or random.random() < self.loss:
            return
        self.free = start + len(data) / self.speed
        loop.call_at(self.free + self.delay, deliver, data)


class ToServer(asyncio.DatagramProtocol):
    """One client's own connection to the server."""

    def __init__(self, link, answer):
        self.back, self.answer = Direction(*link), answer

    def datagram_received(self, data, _):
        self.back.send(data, self.answer)


class ToClients(asyncio.DatagramProtocol):
    def __init__(self, link, server):
        self.link, self.server, self.clients = link, server, {}

    def connection_made(self, transport):
        self.transport = transport

    def datagram_received(self, data, client):
        if client not in self.clients:
            forth = Direction(*self.link)
            answer = lambda data: self.transport.sendto(data, client)
            opened = asyncio.get_running_loop().create_datagram_endpoint(
                lambda: ToServer(self.link, answer), remote_addr=self.server
            )
            self.clients[client] = forth, asyncio.ensure_future(opened)
        forth, opened = self.clients[client]
        opened.add_done_callback(
            lambda opened: forth.send(data, opened.result()[0].sendto)
        )


async def main():
    if len(sys.argv) != 4 or sys.argv[1] not in LINKS:
        sys.exit(__doc__)
    link, port, server = LINKS[sys.argv[1]], int(sys.argv[2]), sys.argv[3]
    host, server_port = server.rsplit(":", 1)
    server = host.strip("[]"), int(server_port)
    loop = asyncio.get_running_loop()
    await loop.create_datagram_endpoint(
        lambda: ToClients(link, server), local_addr=("0.0.0.0", port)
    )
    await asyncio.Event().wait()


asyncio.run(main())
