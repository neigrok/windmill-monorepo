#!/usr/bin/env python3
# The production Caddyfile in Caddy's own image, its upstreams stood in by Caddy answering with their name and port:
# which service and port each host and path reaches, that the Cloudflare gate answers ahead of every route, and that the
# App Store's door answers only Apple's subnet. The stand-in subscription and products' services answer on their internal
# ports too, so a route that reached one would show, and every address Caddy sends a request to is read from its own
# adaptation of the file. Needs Docker.
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import base64
import hashlib
import http.server
import json
import re
import socket
import ssl
import tempfile
import threading
import secrets
import subprocess
import time
import unittest


CADDYFILE = Path(__file__).resolve().parents[2] / "deploy/Caddyfile"


class CaddyfileRoutesTest(unittest.TestCase):
    def setUp(self):
        self.network = "caddyfile-routes-" + secrets.token_hex(4)
        self.docker("network", "create", self.network)
        self.addCleanup(self.docker, "network", "rm", self.network)
        self.server = self.stand_in("server", ":8080")
        self.stand_in("subscriptions", ":8082-8083")
        class AiHandler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"
            def do_PUT(self):
                self.do_GET()
            def log_message(self, *_):
                pass

            def do_GET(self):
                if self.headers.get("Upgrade", "").lower() == "websocket":
                    key = self.headers["Sec-WebSocket-Key"]
                    accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
                    self.send_response(101)
                    self.send_header("Connection", "Upgrade")
                    self.send_header("Upgrade", "websocket")
                    self.send_header("Sec-WebSocket-Accept", accept)
                    self.send_header("Sec-WebSocket-Protocol", "wm-live.v1")
                    self.end_headers()
                    body = json.dumps({"cookie": self.headers.get("Cookie"), "protocol": self.headers.get("Sec-WebSocket-Protocol")}).encode()
                    self.wfile.write(bytes([0x81, len(body)]) + body)
                    self.wfile.flush()
                    if self.path == "/v1/calls/long/transcription":
                        time.sleep(5)
                        self.wfile.write(b"\x81\x04late")
                    return
                if self.path == "/v1/calls/long/result":
                    self.send_response(200)
                    self.send_header("Content-Length", "10")
                    self.end_headers()
                    self.wfile.write(b"early ")
                    self.wfile.flush()
                    time.sleep(5)
                    self.wfile.write(b"late")
                    return
                body = json.dumps({key: self.headers.get(key) for key in ("Cookie", "X-Windmill-Installation", "Authorization", "Sec-WebSocket-Protocol")}) if self.path in {"/v1/calls/headers", "/v1/pictures/headers"} else "ai:8084"
                self.send_response(200)
                self.send_header("Content-Length", str(len(body.encode())))
                self.end_headers()
                self.wfile.write(body.encode())

        server = http.server.ThreadingHTTPServer(("0.0.0.0", 0), AiHandler)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        directory = tempfile.TemporaryDirectory(prefix="ai-caddy-upstream-")
        self.addCleanup(directory.cleanup)
        config = Path(directory.name) / "Caddyfile"
        config.write_text(":8084 {\n reverse_proxy host.docker.internal:" + str(server.server_port) + "\n}\n:8085 {\n respond ai:8085\n}\n")
        self.ai_container = self.docker("run", "-d", "--network", self.network, "--network-alias", "ai",
            "--add-host", "host.docker.internal:host-gateway", "-v", str(config) + ":/etc/caddy/Caddyfile:ro", "caddy:2")
        self.addCleanup(self.docker, "rm", "-f", self.ai_container)
        self.edges, self.products = {}, {}
        maintenance = tempfile.TemporaryDirectory(prefix="caddy-maintenance-")
        self.addCleanup(maintenance.cleanup)
        self.maintenance = Path(maintenance.name)
        web = tempfile.TemporaryDirectory(prefix="caddy-web-")
        self.addCleanup(web.cleanup)
        self.web = Path(web.name)

    def docker(self, *arguments):
        result = subprocess.run(["docker", *arguments], capture_output=True, text=True, timeout=120, check=True)
        return (result.stdout + (result.stderr if arguments[0] == "logs" else "")).strip()

    def stand_in(self, service, ports):
        container = self.docker("run", "-d", "--network", self.network, "--network-alias", service, "caddy:2",
                                "caddy", "respond", "--listen", ports, "--body", service + ":{{.Port}}")
        self.addCleanup(self.docker, "rm", "-f", container)
        return container

    # A product's service: on each of its ports it answers with the port and the credentials as they reached it, and the
    # list it gives back names every request whose head it has read, before any of its body.
    def product_stand_in(self, product, public, internal):
        heads = []
        class ProductHandler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"
            def log_message(self, *_):
                pass

            def do_GET(self):
                heads.append(self.path)
                body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                answer = " ".join([product + ":" + self.headers["Port"], self.headers.get("Cookie", "-"),
                                   self.headers.get("Authorization", "-"), str(len(body))]).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(answer)))
                self.end_headers()
                self.wfile.write(answer)

            do_POST = do_GET

        server = http.server.ThreadingHTTPServer(("0.0.0.0", 0), ProductHandler)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        directory = tempfile.TemporaryDirectory(prefix=product + "-caddy-upstream-")
        self.addCleanup(directory.cleanup)
        config = Path(directory.name) / "Caddyfile"
        config.write_text(f":{public}, :{internal} {{\n" + " reverse_proxy host.docker.internal:" + str(server.server_port) +
                          " {\n  header_up Port {http.request.local.port}\n }\n}\n")
        container = self.docker("run", "-d", "--network", self.network, "--network-alias", product,
            "--add-host", "host.docker.internal:host-gateway", "-v", str(config) + ":/etc/caddy/Caddyfile:ro", "caddy:2")
        self.addCleanup(self.docker, "rm", "-f", container)
        self.products[product] = container
        return heads

    def edge(self, cloudflare_ranges, caddyfile=CADDYFILE):
        container = self.docker("run", "-d", "--network", self.network, "-p", "127.0.0.1::443",
                                "-e", "DOMAIN_APP=app.localhost", "-e", "DOMAIN_API=api.localhost",
                                "-e", "ACME_EMAIL=ops@example.invalid", "-e", "CF_IPS=" + cloudflare_ranges,
                                "-v", str(caddyfile) + ":/etc/caddy/Caddyfile:ro",
                                "-v", str(self.maintenance) + ":/srv/windmill-maintenance:ro",
                                "-v", str(self.web) + ":/srv/windmill-web:ro", "caddy:2")
        self.addCleanup(self.docker, "rm", "-f", container)
        port = self.docker("port", container, "443/tcp").splitlines()[0].rsplit(":", 1)[1]
        for attempt in range(60):
            if self.answer(port, "app.localhost", "GET", "/v1/me")[0] != 0:
                self.edges[port] = container
                return port
            time.sleep(0.5)
        raise AssertionError("the edge never answered: " + self.docker("logs", container))

    def answer(self, port, host, method, path, client="17.58.0.1", body=""):
        result = subprocess.run(["curl", "-sk", "--max-time", "15", "-X", method, "--resolve", f"{host}:{port}:127.0.0.1",
                                 "-H", "CF-Connecting-IP: " + client, "-w", "\n%{http_code}",
                                 *(["--data", body] if body else []), f"https://{host}:{port}{path}"],
                                capture_output=True, text=True, timeout=30)
        body, status = result.stdout.rsplit("\n", 1)
        return int(status), body

    def routes(self, port):
        requests = [("app.localhost", "POST", "/v1/stores/app-store/notifications"),
                    ("app.localhost", "GET", "/v1/stores/app-store/notifications"),
                    ("api.localhost", "POST", "/v1/stores/app-store/notifications"),
                    ("app.localhost", "GET", "/v1/stores"),
                    ("app.localhost", "GET", "/v1/storesfront"),
                    ("app.localhost", "GET", "/v1/me"),
                    ("api.localhost", "GET", "/v1/me"),
                    ("app.localhost", "GET", "/internal/v1/feed"),
                    ("api.localhost", "GET", "/internal/v1/feed"),
                    ("app.localhost", "GET", "/v1/allowance"),
                    ("api.localhost", "PUT", "/v1/pictures/example"),
                    ("api.localhost", "POST", "/v1/ai/passes"),
                    ("api.localhost", "GET", "/v1/calls/example/result"),
                    ("app.localhost", "GET", "/v1/allowance-extra"),
                    ("app.localhost", "GET", "/v1/calls"),
                    ("app.localhost", "GET", "/internal/v1/budgets")]
        return {request: self.answer(port, *request) for request in requests}

    def test_store_doors_reach_the_public_port_and_every_other_path_stays_where_it_was(self):
        port = self.edge("0.0.0.0/0 ::/0")

        self.assertEqual(self.routes(port), {
            ("app.localhost", "POST", "/v1/stores/app-store/notifications"): (200, "subscriptions:8082"),
            ("app.localhost", "GET", "/v1/stores/app-store/notifications"): (200, "subscriptions:8082"),
            ("api.localhost", "POST", "/v1/stores/app-store/notifications"): (200, "subscriptions:8082"),
            ("app.localhost", "GET", "/v1/stores"): (200, "server:8080"),
            ("app.localhost", "GET", "/v1/storesfront"): (200, "server:8080"),
            ("app.localhost", "GET", "/v1/me"): (200, "server:8080"),
            ("api.localhost", "GET", "/v1/me"): (200, "server:8080"),
            ("app.localhost", "GET", "/internal/v1/feed"): (404, ""),
            ("api.localhost", "GET", "/internal/v1/feed"): (200, "server:8080"),
            ("app.localhost", "GET", "/v1/allowance"): (200, "ai:8084"),
            ("api.localhost", "PUT", "/v1/pictures/example"): (200, "ai:8084"),
            ("api.localhost", "POST", "/v1/ai/passes"): (200, "server:8080"),
            ("api.localhost", "GET", "/v1/calls/example/result"): (200, "ai:8084"),
            ("app.localhost", "GET", "/v1/allowance-extra"): (200, "server:8080"),
            ("app.localhost", "GET", "/v1/calls"): (200, "server:8080"),
            ("app.localhost", "GET", "/internal/v1/budgets"): (404, "")})

    def test_roadmap_s_paths_reach_its_service_s_public_port_and_every_path_beside_them_stays_where_it_was(self):
        self.product_stand_in("roadmap", 8086, 8087)
        (self.web / "roadmap").mkdir()
        (self.web / "roadmap/index.html").write_text("the landing\n")
        roadmaps = ("/v1/trees/t_1/progress", "/v1/gallery", "/t/t_1", "/gallery", "/og/t_1.png",
                    "/roadmap/v1/sync/hello")
        others = ("/v1/trees", "/v1/gallery/more", "/t", "/gallery.html", "/roadmap", "/roadmap/", "/roadmap/v1", "/roadmap/mcp",
                  "/.well-known/oauth-protected-resource", "/.well-known/oauth-authorization-server",
                  "/internal/accounts/a")
        port = self.edge("0.0.0.0/0 ::/0")
        def answers(paths):
            return {(host, path): self.answer(port, host + ".localhost", "GET", path)
                    for host in ("app", "api") for path in paths}

        self.assertEqual(answers(roadmaps), {(host, path): (200, "roadmap:8086 - - 0")
                                             for host in ("app", "api") for path in roadmaps})

        absent, landing = (404, ""), (200, "the landing\n")
        beside = {(host, path): (200, "server:8080") for host in ("app", "api") for path in others}
        beside.update({("app", "/t"): absent, ("app", "/gallery.html"): (301, ""), ("app", "/roadmap"): landing,
                       ("app", "/roadmap/"): landing, ("app", "/roadmap/v1"): absent, ("app", "/roadmap/mcp"): absent,
                       ("app", "/.well-known/oauth-protected-resource"): absent,
                       ("app", "/internal/accounts/a"): absent})
        self.assertEqual(answers(others), beside)

    def test_gym_s_paths_reach_its_service_s_public_port_and_every_path_beside_them_stays_where_it_was(self):
        self.product_stand_in("gym", 8088, 8089)
        (self.web / "gym").mkdir()
        (self.web / "gym/index.html").write_text("the landing\n")
        gyms = ("/gym/v1/sync/hello", "/gym/v1/shared/a-token")
        others = {"/gym": (200, "the landing\n"), "/gym/v1": (404, ""), "/gym/mcp": (404, ""), "/v1/gym/sessions": (200, "server:8080")}
        port = self.edge("0.0.0.0/0 ::/0")

        self.assertEqual({(host, path): self.answer(port, host + ".localhost", "GET", path)
                          for host in ("app", "api") for path in gyms},
                         {(host, path): (200, "gym:8088 - - 0") for host in ("app", "api") for path in gyms})
        self.assertEqual({path: self.answer(port, "app.localhost", "GET", path) for path in others}, others)

    def test_journal_s_paths_reach_its_service_s_public_port_and_its_page_and_what_it_kept_private_do_not(self):
        self.product_stand_in("journal", 8090, 8091)
        (self.web / "journal").mkdir()
        (self.web / "journal/index.html").write_text("the landing\n")
        journals = ("/journal/v1/sync/hello", "/journal/v1/echoes", "/journal/v1/echoes/2026-10-01/dismiss",
                    "/journal/v1/admin/echoes/explain/2026-10-01")
        others = ("/journal", "/journal/", "/journal/v1", "/journal/mcp", "/internal/accounts/a/echoes")
        port = self.edge("0.0.0.0/0 ::/0")
        def answers(paths):
            return {(host, path): self.answer(port, host + ".localhost", "GET", path)
                    for host in ("app", "api") for path in paths}

        self.assertEqual(answers(journals), {(host, path): (200, "journal:8090 - - 0")
                                             for host in ("app", "api") for path in journals})

        absent, landing = (404, ""), (200, "the landing\n")
        self.assertEqual(answers(others), {
            **{("api", path): (200, "server:8080") for path in others},
            ("app", "/journal"): landing, ("app", "/journal/"): landing, ("app", "/journal/v1"): absent,
            ("app", "/journal/mcp"): absent, ("app", "/internal/accounts/a/echoes"): absent})

    def test_agents_reach_every_product_through_the_gateway_alone_at_one_address_on_both_hosts(self):
        for product, public, internal in (("roadmap", 8086, 8087), ("gym", 8088, 8089), ("journal", 8090, 8091)):
            self.product_stand_in(product, public, internal)
        self.stand_in("agents-gateway", ":8092")
        port = self.edge("0.0.0.0/0 ::/0")
        metadata = "/.well-known/oauth-protected-resource"
        def answers(paths):
            return {(host, path): self.answer(port, host + ".localhost", "POST", path) for host in ("app", "api") for path in paths}

        ours = ("/mcp", metadata + "/mcp")
        self.assertEqual(answers(ours), {(host, path): (200, "agents-gateway:8092") for host in ("app", "api") for path in ours})

        closed = ("/mcp/", "/mcp/x", "/internal/mcp", *(path for product in ("roadmap", "gym", "journal")
                                                       for path in (f"/{product}/mcp", f"{metadata}/{product}/mcp")))
        self.assertEqual(answers(closed), {(host, path): (404, "") if host == "app" else (200, "server:8080")
                                           for host in ("app", "api") for path in closed})

        # No path of any host is sent to an internal listener: these are all the addresses the file has.
        adapted = self.docker("exec", self.edges[port], "caddy", "adapt", "--config", "/etc/caddy/Caddyfile", "--adapter", "caddyfile")
        self.assertEqual(set(re.findall(r'"dial":"([^"]+)"', adapted)), {
            "server:8080", "subscriptions:8082", "ai:8084", "roadmap:8086", "gym:8088", "journal:8090", "agents-gateway:8092"})

    def test_an_agent_s_call_waits_while_the_gateway_is_replaced_and_reaches_it_once(self):
        heads = self.product_stand_in("agents-gateway", 8092, 8093)
        port = self.edge("0.0.0.0/0 ::/0")
        self.assertEqual(self.answer(port, "app.localhost", "POST", "/mcp"), (200, "agents-gateway:8092 - - 0"))

        gateway = self.products["agents-gateway"]
        self.docker("stop", gateway)
        back = threading.Timer(2, self.docker, ("start", gateway))
        back.start()
        started = time.monotonic()
        answered = self.answer(port, "app.localhost", "POST", "/mcp")
        waited = time.monotonic() - started
        back.join()

        self.assertEqual((answered, heads), ((200, "agents-gateway:8092 - - 0"), ["/mcp", "/mcp"]))
        self.assertGreater(waited, 1.5)

    def test_an_agent_s_renewal_waits_while_the_server_is_replaced_and_one_the_old_server_took_is_not_sent_again(self):
        port = self.edge("0.0.0.0/0 ::/0")
        renewal = "grant_type=refresh_token&refresh_token=a-token"
        pool = ThreadPoolExecutor()
        self.addCleanup(pool.shutdown)
        requests = [("app.localhost", "POST", "/oauth/token", renewal), ("api.localhost", "POST", "/oauth/token", renewal),
                    ("app.localhost", "POST", "/oauth/register", "{}"),
                    ("app.localhost", "GET", "/.well-known/oauth-authorization-server", "")]

        self.docker("kill", self.server)
        waiting = [pool.submit(self.answer, port, host, method, path, body=body) for host, method, path, body in requests]
        self.assertEqual(self.answer(port, "app.localhost", "GET", "/v1/me")[0], 502)
        heads = self.product_stand_in("server", 8080, 8081)
        self.assertEqual([asked.result() for asked in waiting], [(200, f"server:8080 - - {len(body)}") for *_, body in requests])
        self.assertEqual(sorted(heads), sorted(path for _, _, path, _ in requests))

        # A server that takes a renewal, says nothing and dies, with the next one there at once. Docker's log shows what it
        # took once the line ends.
        self.docker("kill", self.products["server"])
        dying = self.docker("run", "-d", "--network", self.network, "--network-alias", "server", "caddy:2",
                            "sh", "-c", "sleep 60 | nc -l -p 8080")
        self.addCleanup(self.docker, "rm", "-f", dying)
        asked = pool.submit(self.answer, port, "app.localhost", "POST", "/oauth/token", body=renewal + "\n")
        for attempt in range(100):
            taken = self.docker("logs", dying)
            if renewal in taken:
                break
            time.sleep(0.1)
        self.docker("kill", dying)
        heads = self.product_stand_in("server", 8080, 8081)

        self.assertEqual((taken.count(renewal), asked.result()[0], heads), (1, 502, []))

    def test_a_service_gets_every_credential_as_sent_and_a_body_only_once_the_edge_has_all_of_it(self):
        paths = {"agents-gateway": (8092, "/mcp"), "roadmap": (8086, "/roadmap/v1/sync/push"),
                 "gym": (8088, "/gym/v1/sync/push"), "journal": (8090, "/journal/v1/sync/push")}
        heads = {service: self.product_stand_in(service, public, public + 1) for service, (public, _) in paths.items()}
        port = self.edge("0.0.0.0/0 ::/0")
        context = ssl._create_unverified_context()
        for service, (public, path) in paths.items():
            with self.subTest(service), socket.create_connection(("127.0.0.1", int(port)), timeout=20) as connection:
                with context.wrap_socket(connection, server_hostname="app.localhost") as stream:
                    stream.sendall((f"POST {path} HTTP/1.1\r\nHost: app.localhost:{port}\r\n"
                        "Cookie: wm_session=a-session\r\nAuthorization: Bearer a-bearer\r\nConnection: close\r\n"
                        "Content-Length: 2097152\r\n\r\n").encode() + b"a" * 2_000_000)
                    time.sleep(2)
                    before_the_rest = list(heads[service])
                    stream.sendall(b"a" * 97_152)
                    response = b""
                    while chunk := stream.recv(4096):
                        response += chunk

                self.assertEqual((before_the_rest, heads[service]), ([], [path]))
                self.assertEqual(response.rsplit(b"\r\n\r\n", 1)[1],
                                 f"{service}:{public} wm_session=a-session Bearer a-bearer 2097152".encode())

    # The file's own limit is shortened to 2 s, so that a socket and a stream can outlast it here.
    def test_a_body_that_trickles_past_the_limit_is_ended_and_a_socket_and_a_stream_that_outlast_it_are_not(self):
        heads = self.product_stand_in("gym", 8088, 8089)
        shortened, limits = re.subn(r"read_body \d+s", "read_body 2s", CADDYFILE.read_text())
        self.assertEqual(limits, 1)
        caddyfile = self.web / "Caddyfile"
        caddyfile.write_text(shortened)
        port = self.edge("0.0.0.0/0 ::/0", caddyfile)
        context = ssl._create_unverified_context()

        def opened(head):
            connection = context.wrap_socket(socket.create_connection(("127.0.0.1", int(port)), timeout=20), server_hostname="app.localhost")
            self.addCleanup(connection.close)
            connection.sendall((head + "\r\n\r\n").encode())
            return connection

        started = time.monotonic()
        trickle = opened("POST /gym/v1/sync/push HTTP/1.1\r\nHost: app.localhost\r\nContent-Length: 1000")
        live = opened("GET /v1/calls/long/transcription HTTP/1.1\r\nHost: app.localhost\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n"
                      "Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==")
        stream = opened("GET /v1/calls/long/result HTTP/1.1\r\nHost: app.localhost")

        trickle.settimeout(0.25)
        ended = b""
        while not ended and time.monotonic() - started < 10:
            try:
                trickle.sendall(b"a")
                ended = trickle.recv(4096)
            except TimeoutError:
                pass
        ended_after = time.monotonic() - started
        endings = []
        for connection in (live, stream):
            received = b""
            while not received.endswith(b"late") and (chunk := connection.recv(4096)):
                received += chunk
            endings.append((received[-4:], time.monotonic() - started > 4))

        self.assertEqual((ended.split(b"\r\n")[0], heads), (b"HTTP/1.1 499 status code 499", []))
        self.assertTrue(1.5 < ended_after < 4, ended_after)
        self.assertEqual(endings, [(b"late", True), (b"late", True)])

    def test_a_pause_answers_every_path_on_both_hosts_503_until_it_is_lifted_and_the_gate_still_answers_first(self):
        port = self.edge("0.0.0.0/0 ::/0")
        routes = self.routes(port)
        paused = "Windmill is down for a planned update and will be back shortly."
        (self.maintenance / "on").write_text("planned\n")

        self.assertEqual(self.routes(port), {request: (503, paused) for request in routes})
        for host, path in (("app.localhost", "/"), ("app.localhost", "/roadmap"), ("app.localhost", "/mcp"), ("api.localhost", "/robots.txt")):
            self.assertEqual(self.answer(port, host, "GET", path), (503, paused))
        headers = subprocess.run(["curl", "-sk", "--max-time", "5", "-o", "/dev/null", "-D", "-", "--resolve",
                                  f"app.localhost:{port}:127.0.0.1", "-H", "CF-Connecting-IP: 17.58.0.1",
                                  f"https://app.localhost:{port}/v1/me"], capture_output=True, text=True, timeout=30).stdout.lower()
        self.assertIn("\nretry-after: 600\n", headers)
        self.assertIn("\ncache-control: no-store\n", headers)
        self.assertEqual(self.answer(port, "app.localhost", "GET", "/.well-known/acme-challenge/token")[0], 404)
        outside = self.edge("192.0.2.0/24")
        self.assertEqual(set(self.routes(outside).values()), {(403, "")})

        (self.maintenance / "on").unlink()
        self.assertEqual(self.routes(port), routes)

    def test_the_apps_files_for_links_answer_as_json_from_the_web_root_paused_or_not_and_their_neighbours_answer_as_before(self):
        association = '{"applinks": {"details": [{"appIDs": ["ABCDE12345.works.windmill.app"]}]}}\n'
        (self.web / ".well-known").mkdir()
        (self.web / ".well-known/apple-app-site-association").write_text(association)
        asset_links = '[{"target": {"package_name": "works.windmill.app"}}]\n'
        (self.web / ".well-known/assetlinks.json").write_text(asset_links)
        (self.web / "404.html").write_text("not found\n")
        served = (200, "application/json", association)
        links_served = (200, "application/json", asset_links)
        missing = (404, "text/html; charset=utf-8", "not found\n")
        paused = (503, "text/plain; charset=utf-8", "Windmill is down for a planned update and will be back shortly.")
        proxied = (200, "text/plain; charset=utf-8", "server:8080")

        def answers(port):
            typed = {}
            for host, path in (("app.localhost", "/.well-known/apple-app-site-association"), ("app.localhost", "/.well-known/"),
                               ("app.localhost", "/.well-known/assetlinks.json"),
                               ("app.localhost", "/.well-known/oauth-authorization-server"),
                               ("api.localhost", "/.well-known/apple-app-site-association"),
                               ("api.localhost", "/.well-known/assetlinks.json")):
                result = subprocess.run(["curl", "-sk", "--max-time", "5", "--resolve", f"{host}:{port}:127.0.0.1",
                                         "-H", "CF-Connecting-IP: 17.58.0.1", "-w", "\n%{http_code}\n%{content_type}",
                                         f"https://{host}:{port}{path}"], capture_output=True, text=True, timeout=30)
                body, status, content_type = result.stdout.rsplit("\n", 2)
                typed[host, path] = (int(status), content_type, body)
            return typed

        port = self.edge("0.0.0.0/0 ::/0")
        self.assertEqual(answers(port), {
            ("app.localhost", "/.well-known/apple-app-site-association"): served,
            ("app.localhost", "/.well-known/"): missing,
            ("app.localhost", "/.well-known/assetlinks.json"): links_served,
            ("app.localhost", "/.well-known/oauth-authorization-server"): proxied,
            ("api.localhost", "/.well-known/apple-app-site-association"): proxied,
            ("api.localhost", "/.well-known/assetlinks.json"): proxied})

        (self.maintenance / "on").write_text("planned\n")
        self.assertEqual(answers(port), {
            ("app.localhost", "/.well-known/apple-app-site-association"): served,
            ("app.localhost", "/.well-known/"): paused,
            ("app.localhost", "/.well-known/assetlinks.json"): links_served,
            ("app.localhost", "/.well-known/oauth-authorization-server"): paused,
            ("api.localhost", "/.well-known/apple-app-site-association"): proxied,
            ("api.localhost", "/.well-known/assetlinks.json"): proxied})
        self.assertEqual(set(answers(self.edge("192.0.2.0/24")).values()), {(403, "", "")})

        (self.maintenance / "on").unlink()
        (self.web / ".well-known/apple-app-site-association").unlink()
        (self.web / ".well-known/assetlinks.json").unlink()
        self.assertEqual(answers(port), {
            ("app.localhost", "/.well-known/apple-app-site-association"): missing,
            ("app.localhost", "/.well-known/"): missing,
            ("app.localhost", "/.well-known/assetlinks.json"): missing,
            ("app.localhost", "/.well-known/oauth-authorization-server"): proxied,
            ("api.localhost", "/.well-known/apple-app-site-association"): proxied,
            ("api.localhost", "/.well-known/assetlinks.json"): proxied})

    def test_every_shelf_page_s_short_address_redirects_onto_its_file(self):
        port = self.edge("0.0.0.0/0 ::/0")
        pages = ("pricing", "privacy", "terms", "refunds", "changelog", "connect", "support")
        located = {}
        for page in pages:
            result = subprocess.run(["curl", "-sk", "--max-time", "5", "--resolve", f"app.localhost:{port}:127.0.0.1",
                                     "-H", "CF-Connecting-IP: 17.58.0.1", "-o", "/dev/null",
                                     "-w", "%{http_code} %{redirect_url}", f"https://app.localhost:{port}/{page}"],
                                    capture_output=True, text=True, timeout=30)
            located[page] = result.stdout
        self.assertEqual(located, {page: f"301 https://app.localhost:{port}/{page}.html" for page in pages})

    def test_unhashed_root_scripts_and_styles_revalidate_and_hashed_assets_are_kept_for_good(self):
        (self.web / "assets").mkdir()
        for name in ("sw.js", "appearance.js", "chrome.css", "assets/app-1a2b3c.js", "pricing.html"):
            (self.web / name).write_text("file\n")
        port = self.edge("0.0.0.0/0 ::/0")
        policy = {}
        for path in ("/sw.js", "/appearance.js", "/chrome.css", "/assets/app-1a2b3c.js", "/pricing.html"):
            result = subprocess.run(["curl", "-sk", "--max-time", "5", "--resolve", f"app.localhost:{port}:127.0.0.1",
                                     "-H", "CF-Connecting-IP: 17.58.0.1", "-o", "/dev/null",
                                     "-w", "%{http_code} %header{cache-control}", f"https://app.localhost:{port}{path}"],
                                    capture_output=True, text=True, timeout=30)
            policy[path] = result.stdout
        self.assertEqual(policy, {"/sw.js": "200 no-cache", "/appearance.js": "200 no-cache", "/chrome.css": "200 no-cache",
                                  "/assets/app-1a2b3c.js": "200 public, max-age=31536000, immutable",
                                  "/pricing.html": "200 "})

    def test_the_app_store_door_answers_apple_s_subnet_alone(self):
        port = self.edge("0.0.0.0/0 ::/0")
        path = "/v1/stores/app-store/notifications"

        answers = {client: self.answer(port, "app.localhost", "POST", path, client)
                   for client in ["17.0.0.1", "17.255.255.254", "170.1.2.3", "18.0.0.1", "117.0.0.1",
                                  "17.1.2.3, 203.0.113.9", "2620:149::1", ""]}

        self.assertEqual(answers, {
            "17.0.0.1": (200, "subscriptions:8082"),
            "17.255.255.254": (200, "subscriptions:8082"),
            "170.1.2.3": (403, ""),
            "18.0.0.1": (403, ""),
            "117.0.0.1": (403, ""),
            "17.1.2.3, 203.0.113.9": (403, ""),
            "2620:149::1": (403, ""),
            "": (403, "")})
        self.assertEqual(self.answer(port, "api.localhost", "POST", path, "203.0.113.9"), (403, ""))
        self.assertEqual(self.answer(port, "app.localhost", "GET", "/v1/stores/play-store/notifications", "203.0.113.9"),
                         (200, "subscriptions:8082"))

    def test_a_closed_app_store_door_answers_apple_503_and_every_other_path_as_before_until_it_opens(self):
        port = self.edge("0.0.0.0/0 ::/0")
        routes = self.routes(port)
        (self.maintenance / "app-store-door-closed").write_text("door-drill\n")

        closed = {request: (503, "") if request[2].startswith("/v1/stores/app-store/") else answer
                  for request, answer in routes.items()}
        self.assertEqual(self.routes(port), closed)
        self.assertEqual(self.answer(port, "app.localhost", "POST", "/v1/stores/app-store/notifications", "203.0.113.9"),
                         (403, ""))
        self.assertEqual(self.answer(port, "app.localhost", "POST", "/v1/stores/play-store/notifications"),
                         (200, "subscriptions:8082"))

        (self.maintenance / "app-store-door-closed").unlink()
        self.assertEqual(self.routes(port), routes)

    def test_the_cloudflare_gate_answers_before_the_store_doors(self):
        port = self.edge("192.0.2.0/24")

        self.assertEqual(set(self.routes(port).values()), {(403, "")})

    def test_ai_credentials_cross_only_the_intended_boundary_and_error_logs_omit_them(self):
        port = self.edge("0.0.0.0/0 ::/0")
        marker = "PRIVATE_AI_EDGE_MARKER"
        result = subprocess.run(["curl", "-sk", "--max-time", "5", "--resolve", f"app.localhost:{port}:127.0.0.1",
            "-H", "Cookie: session=" + marker, "-H", "X-Windmill-Installation: " + marker,
            "-H", "Authorization: Bearer " + marker, "-H", "Sec-WebSocket-Protocol: wm-live.v1," + marker,
            f"https://app.localhost:{port}/v1/pictures/headers"], capture_output=True, text=True, timeout=10, check=True)
        self.assertEqual(json.loads(result.stdout), {"Cookie": None, "X-Windmill-Installation": None,
            "Authorization": "Bearer " + marker, "Sec-WebSocket-Protocol": "wm-live.v1," + marker})
        self.docker("stop", self.ai_container)
        result = subprocess.run(["curl", "-sk", "--max-time", "5", "--resolve", f"app.localhost:{port}:127.0.0.1",
            "-H", "Cookie: session=" + marker, "-H", "Authorization: Bearer " + marker,
            "-H", "Sec-WebSocket-Protocol: wm-live.v1," + marker, "-w", "\n%{http_code}",
            f"https://app.localhost:{port}/v1/calls/{marker}/transcription"], capture_output=True, text=True, timeout=10, check=True)
        self.assertEqual(result.stdout.rsplit("\n", 1)[1], "502")
        self.assertNotIn(marker, self.docker("logs", self.edges[port]))
        # Caddy downgrades handled errors to DEBUG; exercise the same runtime encoder at ERROR too.
        adapted = json.loads(self.docker("exec", self.edges[port], "caddy", "adapt",
            "--config", "/etc/caddy/Caddyfile", "--adapter", "caddyfile"))
        for server in adapted["apps"]["http"]["servers"].values():
            server.pop("errors", None)
        with tempfile.TemporaryDirectory(prefix="ai-caddy-error-proof-") as directory:
            config = Path(directory) / "error-proof.json"
            config.write_text(json.dumps(adapted))
            self.docker("cp", str(config), self.edges[port] + ":/tmp/error-proof.json")
            self.docker("exec", self.edges[port], "caddy", "reload", "--config", "/tmp/error-proof.json")
        result = subprocess.run(["curl", "-sk", "--max-time", "5", "--resolve", f"api.localhost:{port}:127.0.0.1",
            "-H", "Cookie: session=" + marker, "-H", "Authorization: Bearer " + marker,
            "-H", "Sec-WebSocket-Protocol: wm-live.v1," + marker, "-w", "\n%{http_code}",
            f"https://api.localhost:{port}/v1/calls/{marker}/transcription"], capture_output=True, text=True, timeout=10, check=True)
        self.assertEqual(result.stdout.rsplit("\n", 1)[1], "502")
        for _ in range(30):
            logs = self.docker("logs", self.edges[port])
            self.assertNotIn(marker, logs)
            entries = [json.loads(line) for line in logs.splitlines() if line.startswith("{")]
            errors = [entry for entry in entries if entry.get("level") == "error"]
            if errors:
                break
            time.sleep(0.1)
        self.assertTrue(errors, logs)
        self.assertTrue(all("request" not in entry for entry in errors))

    # A browser's upgrade carries the session cookie, as every same-origin WebSocket does; the AI service never sees it.
    def test_ai_websocket_upgrade_and_frame_pass_through_and_the_session_cookie_stays_behind(self):
        port = self.edge("0.0.0.0/0 ::/0")
        context = ssl._create_unverified_context()
        with socket.create_connection(("127.0.0.1", int(port)), timeout=5) as connection:
            with context.wrap_socket(connection, server_hostname="app.localhost") as stream:
                stream.sendall((f"GET /v1/calls/example/transcription?label=talk HTTP/1.1\r\nHost: app.localhost:{port}\r\n"
                    "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n"
                    "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nCookie: wm_session=browser-session-canary\r\n"
                    "Sec-WebSocket-Protocol: wm-live.v1,wm-pass.v1.test.canary.signature\r\n\r\n").encode())
                response = b""
                while b"\r\n\r\n" not in response:
                    response += stream.recv(4096)
                headers, frame = response.split(b"\r\n\r\n", 1)
                self.assertIn(b" 101 ", headers)
                self.assertIn(b"sec-websocket-protocol: wm-live.v1", headers.lower())
                while len(frame) < 2 or len(frame) < 2 + frame[1]:
                    chunk = stream.recv(4096)
                    if not chunk:
                        break
                    frame += chunk
                self.assertEqual(frame[0], 0x81)
                self.assertEqual(json.loads(frame[2:2 + frame[1]]),
                                 {"cookie": None, "protocol": "wm-live.v1,wm-pass.v1.test.canary.signature"})


if __name__ == "__main__":
    unittest.main()
