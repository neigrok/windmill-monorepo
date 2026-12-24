#!/usr/bin/env python3
# Both sides of the agents' gateway at its bounds: a product whose answers are 16 MB, and agents that call it and read none
# of them, `python3 unread_answers.py <gateway's host:port> <product's port>`. First 960 short calls from 40 addresses,
# nearly every connection it has, then 160 calls of 1 MB from 8. Prints as JSON what each round was answered with, and what
# another agent's ping was meanwhile. Standard library alone, since it runs in a bare Python image beside the gateway.
import asyncio
import collections
import json
import resource
import sys


ANSWER = 16_000_000


async def product(reader, writer):
    head = await reader.readuntil(b"\r\n\r\n")
    length = int(head.lower().split(b"content-length: ", 1)[1].split(b"\r\n", 1)[0])
    await reader.readexactly(length)
    writer.write(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: %d\r\n\r\n" % ANSWER)
    try:
        for _ in range(ANSWER // 16_000):
            writer.write(b"x" * 16_000)
            await writer.drain()
    except OSError:
        pass
    writer.close()


# The status of one message's answer, and the connection it is left unread on. The reader takes 1 KiB of it, then no more.
async def send(gateway, address, message):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, **message}).encode()
    reader, writer = await asyncio.open_connection(*gateway, limit=1024)
    writer.write(b"POST /mcp HTTP/1.1\r\nHost: gateway\r\nAuthorization: Bearer a-bearer\r\nCF-Connecting-IP: %s\r\n"
                 b"Content-Length: %d\r\n\r\n" % (address.encode(), len(body)) + body)
    status = await asyncio.wait_for(reader.readline(), 30)
    return status.decode().split(" ")[1], writer


async def round_of_calls(gateway, addresses, calls, note):
    call = {"method": "tools/call", "params": {"name": "roadmap_list_trees", "arguments": {"note": note}}}
    answered, unread = collections.Counter(), []
    for _ in range(calls):
        sent = await asyncio.gather(*(send(gateway, f"192.0.2.{address}", call) for address in range(1, addresses + 1)))
        answered.update(status for status, _ in sent)
        unread += [writer for _, writer in sent]

    another, writer = await send(gateway, "198.51.100.1", {"method": "ping"})
    for writer in (*unread, writer):
        writer.transport.abort()
    return {"answered": dict(sorted(answered.items())), "another agent": another}


async def main(gateway, port):
    resource.setrlimit(resource.RLIMIT_NOFILE, (4096, resource.getrlimit(resource.RLIMIT_NOFILE)[1]))
    serving = await asyncio.start_server(product, "0.0.0.0", port, backlog=1024)
    host, gateway_port = gateway.rsplit(":", 1)

    short = await round_of_calls((host, int(gateway_port)), 40, 24, "Roses")
    await asyncio.sleep(3)
    long = await round_of_calls((host, int(gateway_port)), 8, 20, "x" * 1_000_000)
    print(json.dumps({"short": short, "long": long}))
    serving.close()


asyncio.run(main(sys.argv[1], int(sys.argv[2])))
