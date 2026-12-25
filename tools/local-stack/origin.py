# The one origin of a local stack, which a phone or a page talks to as it does to production's edge: each path goes to its
# program by production's own routes (doors.py), a WebSocket's upgrade among them, and the stack hears every exchange.
import http.client
import http.server
import re
import select
import socket
import threading
import time
import urllib.parse
import zlib

CALL = re.compile(r"^/v1/calls/[^/]+")
ENVELOPE = re.compile(r"^/api/\d+/envelope/?$")
ENVELOPE_MAX = 8 << 20


# A route as a log may name it: a call's id stands as `{callId}`.
def route(path):
    return CALL.sub("/v1/calls/{callId}", urllib.parse.urlsplit(path).path)


# The network between the phone and the AI service's live door (`/v1/calls/…` WebSockets), as a suite breaks it: a cut
# closes the door's connections open now, both ways; silence stops carrying their bytes either way without closing them,
# and holds a door's connection opened meanwhile unconnected; a hold keeps every read of a call's result unanswered; clear
# lets held connections and reads go on and new ones pass. A silenced connection stays dead. Every other WebSocket, the
# sync engine's among them, is carried untouched.
class Network:
    def __init__(self):
        self.changed = threading.Condition()
        self.lines = []
        self.silent = False
        self.holding = False

    def door(self):
        return [line for line in self.lines if line.door]

    def cut(self):
        with self.changed:
            for line in self.door():
                if line.state in ("passing", "dead"):
                    line.close()
            self.changed.notify_all()

    def silence(self):
        with self.changed:
            self.silent = True
            for line in self.door():
                if line.state == "passing":
                    line.state = "dead"
            self.changed.notify_all()

    def hold(self):
        with self.changed:
            self.holding = True

    def clear(self):
        with self.changed:
            self.silent = self.holding = False
            for line in self.lines:
                if line.state == "held":
                    line.state = "passing"
            self.changed.notify_all()

    # Before a case: no fault stands, and what an earlier case left dead is closed.
    def reset(self):
        self.clear()
        with self.changed:
            for line in self.lines:
                if line.state == "dead":
                    line.close()
            self.lines = [line for line in self.lines if line.state != "closed"]

    def count(self, state):
        with self.changed:
            return sum(1 for line in self.door() if line.state == state)

    def wait_while_holding(self, seconds):
        with self.changed:
            self.changed.wait_for(lambda: not self.holding, seconds)

    def close(self):
        self.clear()
        with self.changed:
            for line in self.lines:
                line.close()


# One WebSocket through the origin: the phone's socket, the upstream's once connected, whether it is the AI service's live
# door, and whether bytes pass.
class Line:
    def __init__(self, phone, door):
        self.phone = phone
        self.service = None
        self.door = door
        self.state = "passing"

    def close(self):
        self.state = "closed"
        for end in (self.phone, self.service):
            if end is None:
                continue
            try:
                end.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            end.close()


# The app's Sentry envelopes go to the stack and every other request to the program its path names; a WebSocket upgrade is
# carried byte for byte, the live door's under the stack's network.
class Origin(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True

    # The connection to the web app lasts as long as the client's own: a page on vite asks for hundreds of files, and at a
    # connection each this machine runs out of ports.
    def setup(self):
        super().setup()
        self.web = http.client.HTTPConnection("127.0.0.1", self.server.stack.ports["web"], timeout=120)

    def finish(self):
        self.web.close()
        super().finish()

    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.headers.get("Upgrade", "").lower() == "websocket":
            return self.carry()
        self.forward()

    def do_POST(self):
        if ENVELOPE.match(urllib.parse.urlsplit(self.path).path):
            return self.report()
        self.forward()

    def do_PUT(self):
        self.forward()

    def do_PATCH(self):
        self.forward()

    def do_DELETE(self):
        self.forward()

    # The program a path goes to, its request as production's edge hands it on: under the client's address, which
    # Cloudflare writes, and without the headers its door removes. A browser adds its session cookie to every WebSocket of
    # its own origin, so one on an upgrade is counted apart; on any other request the client sent it, and it is a leak. A
    # path no door takes is the web's, or the server's where the stack serves no web, as on production's two hosts.
    def program(self, path):
        stack = self.server.stack
        del self.headers["CF-Connecting-IP"]
        self.headers["CF-Connecting-IP"] = self.client_address[0]

        door = stack.doors.find(path)
        if door is None:
            return "web" if stack.web else "server"

        removed = [name for name in self.headers.keys() if name.lower() in door.removed]
        if removed:
            upgrade = self.headers.get("Upgrade", "").lower() == "websocket"
            (stack.removed if upgrade else stack.leaks).append(route(path))
        for name in removed:
            del self.headers[name]
        return door.program

    # A Sentry envelope the app sent, as its SDK compresses it, taken by the stack and answered as Sentry answers; one the
    # stack cannot read (an encoding it does not know, a body that does not decompress or passes ENVELOPE_MAX, an item
    # that does not parse) is counted unreadable, kept nowhere, and answered 400.
    def report(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        encoding = self.headers.get("Content-Encoding", "")
        try:
            if encoding in ("gzip", "deflate"):
                inflate = zlib.decompressobj(31 if encoding == "gzip" else 15)
                body = inflate.decompress(body, ENVELOPE_MAX + 1)
                if inflate.unconsumed_tail or not inflate.eof:
                    raise ValueError
            elif encoding not in ("", "identity"):
                raise ValueError
            if len(body) > ENVELOPE_MAX:
                raise ValueError
            self.server.stack.reported(body)
            self.answer(200, b"{}")
        except (ValueError, TypeError, zlib.error):
            self.server.stack.unreadable += 1
            self.answer(400, b"{}")

    # An answer of the origin's own, not a program's.
    def answer(self, status, body):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)
        self.close_connection = True

    # Connects to a door's program, trying again for as long as production's edge does. What is then sent is sent once.
    def reach(self, program, seconds):
        until = time.monotonic() + seconds
        while True:
            try:
                return program.connect()
            except OSError:
                if time.monotonic() > until:
                    raise
                time.sleep(0.25)

    def forward(self):
        stack = self.server.stack
        path = urllib.parse.urlsplit(self.path).path
        program = self.program(path)
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if path.startswith("/v1/calls/") and path.endswith("/result"):
            stack.network.wait_while_holding(120)
        headers = {key: value for key, value in self.headers.items() if key.lower() not in ("host", "connection", "content-length")}

        upstream = self.web if program == "web" else http.client.HTTPConnection("127.0.0.1", stack.ports[program], timeout=120)
        door = stack.doors.find(path)
        try:
            if upstream.sock and select.select([upstream.sock], [], [], 0)[0]:
                upstream.close()
            if door:
                self.reach(upstream, door.wait)
            upstream.request(self.command, self.path, body or None, headers)
            response = upstream.getresponse()
        except (OSError, http.client.HTTPException):
            stack.log("origin", self.command, route(path), 502)
            upstream.close()
            return self.answer(502, b"{}")

        try:
            self.send_response(response.status)
            for key, value in response.getheaders():
                if key.lower() not in ("connection", "keep-alive", "transfer-encoding", "content-length"):
                    self.send_header(key, value)
            answered = None
            if "text/event-stream" in (response.getheader("Content-Type") or ""):
                self.send_header("Connection", "close")
                self.end_headers()
                for line in self.streamed(body, response):
                    self.wfile.write(line)
                    self.wfile.flush()
            else:
                answered = response.read()
                self.send_header("Content-Length", str(len(answered)))
                self.end_headers()
                self.wfile.write(answered)
            if program != "web":
                stack.heard(self.command, path, self.headers, body, response.status, answered)
        except (OSError, http.client.HTTPException):
            stack.log("origin", self.command, route(path), "broken")
            self.close_connection = True
        finally:
            if program != "web":
                upstream.close()

    # The lines of a streamed answer to the request `body` holds, each as it comes; what stops here closes the stream.
    def streamed(self, body, response):
        while line := response.readline():
            yield line

    # A WebSocket: the upgrade and every frame after it carried as bytes, both ways, while the network lets them pass.
    def carry(self):
        stack = self.server.stack
        path = urllib.parse.urlsplit(self.path).path
        program = self.program(path)
        network = stack.network
        self.close_connection = True

        line = Line(self.connection, path.startswith("/v1/calls/"))
        with network.changed:
            if network.silent and line.door:
                line.state = "held"
            network.lines.append(line)
            network.changed.wait_for(lambda: line.state != "held", 120)
            if line.state != "passing":
                return line.close()

        try:
            service = socket.create_connection(("127.0.0.1", stack.ports[program]), timeout=10)
        except OSError:
            stack.log("origin", "GET", route(path), 502)
            return line.close()
        with network.changed:
            if line.state != "passing":
                return service.close()
            line.service = service

        head = self.requestline + "\r\n" + "".join(key + ": " + value + "\r\n" for key, value in self.headers.items()) + "\r\n"
        service.sendall(head.encode("latin-1"))
        if program != "web":
            stack.heard("GET", path, self.headers, b"", "live", None)

        ends = {self.connection: service, service: self.connection}
        while line.state != "closed":
            if line.state == "dead":
                time.sleep(0.1)
                continue
            try:
                readable, _, _ = select.select(list(ends), [], [], 0.1)
                for end in readable:
                    if line.state != "passing":
                        break
                    data = end.recv(65536)
                    if not data:
                        line.close()
                        break
                    ends[end].sendall(data)
            except (OSError, ValueError):
                line.close()
        stack.log("origin", "GET", route(path), "closed")
