#!/usr/bin/env python3
# Both sides of the agents' gateway at its bounds: a product whose answers are 16 MB, and agents that call it and read none
# of them, `python3 unread_answers.py <gateway's host:port> <product's port> short|long`. The short round is 160 heads that
# never end and 800 short calls from 40 addresses: nearly every connection the gateway has, and nearly every exchange it has
# room for. The long one is 160 calls at once from 8 addresses, each of a tool whose name is 1 MB long, which the product
# thinks over for 2 s. A call has a head as long as the gateway reads, in 99 lines. Prints as JSON what the calls were
# answered with, what another agent's ping was meanwhile, and in how many seconds an answer comes whole to an agent that
# reads it. Standard library alone, since it runs in a bare Python image beside the gateway.
import asyncio
import collections
import json
import resource
import sys
import time


ANSWER = 16_000_000
LONG_NAME = 1_000_000


async def product(reader, writer):
    head = await reader.readuntil(b"\r\n\r\n")
    length = int(head.lower().split(b"content-length: ", 1)[1].split(b"\r\n", 1)[0])
    await reader.readexactly(length)
    if length > LONG_NAME:
        await asyncio.sleep(2)
    writer.write(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: %d\r\n\r\n" % ANSWER)
    try:
        for _ in range(ANSWER // 16_000):
            writer.write(b"x" * 16_000)
            await writer.drain()
    except OSError:
        pass
    writer.close()


# The status of one message's answer, and the connection it is left unread on: its reader takes 1 KiB of it, then no more.
async def send(gateway, address, message):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, **message}).encode()
    reader, writer = await asyncio.open_connection(*gateway, limit=1024)
    plans = b"".join(b"X-Plan-%d: " % line + b"x" * 140 + b"\r\n" for line in range(95))
    writer.write(b"POST /mcp HTTP/1.1\r\nHost: gateway\r\nAuthorization: Bearer a-bearer\r\nCF-Connecting-IP: %s\r\n"
                 b"Content-Length: %d\r\n%s\r\n" % (address.encode(), len(body), plans) + body)
    status = await asyncio.wait_for(reader.readline(), 30)
    return status.decode().split(" ")[1], reader, writer


def call(tool="roadmap_list_trees"):
    return {"method": "tools/call", "params": {"name": tool, "arguments": {}}}


async def round_of_calls(gateway, addresses, calls, message, heads=0):
    answered, unread = collections.Counter(), []
    for _ in range(heads):
        _, writer = await asyncio.open_connection(*gateway)
        writer.write(b"POST /mcp HTTP/1.1\r\nHost: gateway\r\nX-Plan: " + b"x" * 15_000)
        unread.append(writer)
    sent = await asyncio.gather(*(send(gateway, f"192.0.2.{1 + at % addresses}", message) for at in range(calls)))
    answered.update(status for status, _, _ in sent)
    unread += [writer for _, _, writer in sent]

    another, _, writer = await send(gateway, "198.51.100.1", {"method": "ping"})
    for writer in (*unread, writer):
        writer.transport.abort()
    return {"answered": dict(sorted(answered.items())), "another agent": another}


async def read_whole(gateway):
    began = time.monotonic()
    _, reader, writer = await send(gateway, "198.51.100.1", call())
    await reader.readuntil(b"\r\n\r\n")
    await reader.readexactly(ANSWER)
    writer.close()
    return time.monotonic() - began


async def main(gateway, port, length):
    resource.setrlimit(resource.RLIMIT_NOFILE, (4096, resource.getrlimit(resource.RLIMIT_NOFILE)[1]))
    serving = await asyncio.start_server(product, "0.0.0.0", port, backlog=1024)
    host, gateway_port = gateway.rsplit(":", 1)
    gateway = (host, int(gateway_port))

    whole = await read_whole(gateway)
    if length == "short":
        answers = await round_of_calls(gateway, 40, 800, call(), heads=160)
    else:
        answers = await round_of_calls(gateway, 8, 160, call("roadmap_" + "x" * LONG_NAME))
    print(json.dumps({**answers, "whole": whole}))
    serving.close()


asyncio.run(main(sys.argv[1], int(sys.argv[2]), sys.argv[3]))
