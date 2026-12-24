#!/usr/bin/env python3
"""Passes data on like a slow or unreliable network would, to test Fae with it.

    scripts/slow-link.py wan 9000 127.0.0.1:8032 [tcp]

Then use port 9000 in the link instead of 8032. Delay is there and back together. Like a
real router, it lets data wait for up to 100 ms when there is too much, and then loses it.

With "tcp" it answers nothing over UDP, like many company networks, and passes on TCP. Lost
data then holds up what follows until it has been sent again. A real network would also
slow down after that, so TCP does better here than it should.
"""

import asyncio
import random
import sys

# Delay in ms, loss in both directions, speed towards the client in Mbit/s, and how many packets in a
# row get lost at a time, on average.
LINKS = {
    "lan": (1, 0, 1000, 1),
    "wan": (80, 0.01, 20, 1),
    "poor": (200, 0.03, 5, 1),
    "wireless": (80, 0.03, 20, 4),
}
WAITING = 0.1


class Direction:
    def __init__(self, delay, loss, speed, row):
        self.delay, self.speed = delay / 2000, speed * 1e6 / 8
        self.begins = loss / row / (1 - loss)
        self.goes_on = 1 - 1 / row
        self.is_losing = False
        self.free = 0  # When the link has sent everything that waits.

    def send(self, data, deliver):
        loop = asyncio.get_running_loop()
        now = loop.time()
        start = max(self.free, now)
        self.is_losing = random.random() < (self.goes_on if self.is_losing else self.begins)
        if start - now > WAITING or self.is_losing:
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


async def pass_on(link, reader, writer):
    delay, loss, speed = link[0] / 2000, link[1], link[2] * 1e6 / 8
    loop = asyncio.get_running_loop()
    free = arrival = 0
    try:
        while True:
            data = await reader.read(1400)
            now = loop.time()
            if not data:
                break
            free = max(free, now) + len(data) / speed
            again = delay * 2 if random.random() < loss else 0
            # A bit later each time, because equal times could swap places.
            arrival = max(arrival + 1e-6, free + delay + again)
            if writer.is_closing():
                break
            loop.call_at(arrival, writer.write, data)
            if free - now > WAITING:
                await asyncio.sleep(free - now - WAITING)
    except OSError:
        pass
    loop.call_at(max(arrival, loop.time()), writer.close)


async def main():
    tcp = sys.argv[4:] == ["tcp"]
    if len(sys.argv) != 4 + tcp or sys.argv[1] not in LINKS:
        sys.exit(__doc__)
    link, port, server = LINKS[sys.argv[1]], int(sys.argv[2]), sys.argv[3]
    host, server_port = server.rsplit(":", 1)
    server = host.strip("[]"), int(server_port)
    loop = asyncio.get_running_loop()
    if tcp:
        async def serve(reader, writer):
            away_reader, away_writer = await asyncio.open_connection(*server, limit=1400)
            await asyncio.gather(
                pass_on(link, reader, away_writer), pass_on(link, away_reader, writer)
            )

        silent = asyncio.DatagramProtocol
        await loop.create_datagram_endpoint(silent, local_addr=("0.0.0.0", port))
        await asyncio.start_server(serve, "0.0.0.0", port, limit=1400)
    else:
        await loop.create_datagram_endpoint(
            lambda: ToClients(link, server), local_addr=("0.0.0.0", port)
        )
    await asyncio.Event().wait()


asyncio.run(main())
