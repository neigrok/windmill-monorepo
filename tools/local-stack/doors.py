# Which program a path of the one origin reaches, read from production's Caddyfile, so a stack routes as production does
# and holds no table of its own. The app's host takes each path to a program by a named matcher and its handle: the store's
# doors (`store_doors`), the AI service's (`ai_doors`), each product's (`product_doors`) and the server's (`@backend`), in
# that order; a path none of them takes is the web's.
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[2]
CADDYFILE = ROOT / "backend/deploy/Caddyfile"


# One matcher with its handle: the program its paths go to, as compose names it, the headers left behind on the way, and the
# seconds a request waits for a program that takes no connection.
class Door:
    TEXT = re.compile(r"@(\w+) path (?P<paths>.+)\n\s*handle @\1 \{\n\s*reverse_proxy (?P<program>[\w-]+):\d+(?P<rules>[^@]*?)\n\t\}")
    REMOVED = re.compile(r"header_up -(\S+)")
    WAIT = re.compile(r"lb_try_duration (\d+)s")

    def __init__(self, text):
        self.program = text["program"]
        self.paths = text["paths"].lower().split()
        self.removed = {name.lower() for name in self.REMOVED.findall(text["rules"])}
        wait = self.WAIT.search(text["rules"])
        self.wait = int(wait[1]) if wait else 0

    # As Caddy matches a path: in any case, whole, or by all before a last `*`.
    def takes(self, path):
        path = path.lower()
        return any(path.startswith(known[:-1]) if known.endswith("*") else path == known for known in self.paths)


class Doors:
    SNIPPET = re.compile(r"^\((\w+)\) \{\n(.*?)^\}$", re.MULTILINE | re.DOTALL)
    APP_HOST = re.compile(r"^\{\$DOMAIN_APP\} \{\n(.*?)^\}$", re.MULTILINE | re.DOTALL)

    def __init__(self, caddyfile):
        snippets = dict(self.SNIPPET.findall(caddyfile))
        host = self.APP_HOST.search(caddyfile)[1]
        whole = re.sub(r"import (\w+)", lambda imported: snippets[imported[1]], host)

        self.doors = [Door(text) for text in Door.TEXT.finditer(whole)]

    # The door a path goes through, or none where the web answers it.
    def find(self, path):
        return next((door for door in self.doors if door.takes(path)), None)
