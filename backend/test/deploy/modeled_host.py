#!/usr/bin/env python3
# The host deploy_production_test.py deploys to: `docker` and `flock` as deploy-production.sh calls them, answered from the
# case's state, a JSON file WM_DEPLOY_STATE names. A case starts it a hundred times and more, so it is a file of its own that
# loads little.
import json
import os
from pathlib import Path
import signal
import sys


PROVISIONED = "PASS windmill_subscriptions database: provisioned, refused to the backend role (rules unchanged)"
# The last line analytics-db prints, which the deploy shows: its reader's, here while neither of the reader's secrets
# is set.
READER_DARK = ("NOTE windmill_analytics_reader role: ANALYTICS_READER_DB_PASSWORD and ANALYTICS_TIME_ZONE are not set, so "
               "windmill_analytics_reader is not provisioned\n")
# Each product service in the order a deploy starts it, and the image it is pinned to here.
PRODUCT_IMAGES = {"roadmap": "sha256:" + "4" * 64, "gym": "sha256:" + "6" * 64, "journal": "sha256:" + "3" * 64}
PRODUCT_PROVISIONED = {product: f"PASS windmill_{product} database: provisioned, refused to the backend role (rules unchanged)\n"
                       for product in PRODUCT_IMAGES}
BACKEND_UP = ["compose", "up", "-d", "--pull", "never", "db", "subscriptions-db", "server", "embedder", "caddy"]
SUBSCRIPTIONS_UP = ["compose", "up", "-d", "--no-deps", "--pull", "never", "subscriptions"]
# The provisioning line and image each service that starts beside the backend has here, analytics and the products alike.
BESIDE = {"analytics": (READER_DARK, "sha256:" + "9" * 64),
          **{product: (PRODUCT_PROVISIONED[product], image) for product, image in PRODUCT_IMAGES.items()}}
# The agents' gateway, which starts after them all on no database, and the image it is pinned to here.
GATEWAY = "agents-gateway"
GATEWAY_IMAGE = "sha256:" + "2" * 64
IMAGES = {**{service: image for service, (_, image) in BESIDE.items()}, GATEWAY: GATEWAY_IMAGE}
# The kernel settings each service that starts last is given here: the products one set, the gateway another.
SYSCTLS = {**{product: {"net.ipv4.tcp_rmem": "100 200 200"} for product in PRODUCT_IMAGES}, GATEWAY: {"net.ipv4.tcp_rmem": "100 100 100"}}
HEALTH = "{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}"


# How a deploy asks the candidate whether it starts on its settings.
SETTINGS_CHECK = ["compose", "--env-file", ".env.next", "-f", "docker-compose.next.yml", "run", "--rm", "--no-deps", "-T",
                  "--entrypoint", "sh", "server", "-c",
                  "! command -v windmill-accounts > /dev/null || windmill-accounts --check-settings"]


# What a unit's variables begin with: AGENTS_GATEWAY for agents-gateway.
def prefix(service):
    return service.upper().replace("-", "_")


def server_config(environment=".env"):
    env = dict(line.split("=", 1) for line in Path(environment).read_text().splitlines() if "=" in line)
    return {"image": env.get("SERVER_IMAGE", "ghcr.io/neigrok/windmill-monorepo:" + env.get("BACKEND_TAG", "latest")), "environment": {
        "AI_INSTALLATIONS_ENABLED": env.get("AI_INSTALLATIONS_ENABLED", "false"),
        "AI_INSTALLATION_PROXY_MODE": env.get("AI_INSTALLATION_PROXY_MODE", "cloudflare"),
        "AI_INSTALLATION_IP_HMAC_KEY": env.get("AI_INSTALLATION_IP_HMAC_KEY", ""),
        "POSTGRES_PASSWORD": env["POSTGRES_PASSWORD"]}}


def compose(state, arguments):
    command = arguments[1:]
    environment = command[1] if command[0] == "--env-file" else ".env"
    while command[0] in ("--env-file", "-f"):
        command = command[2:]
    if command == ["version"]:
        return 1 if state.get("composeUnavailable") else 0, ""
    if command == ["config", "-q"]:
        return 1 if state.get("failAt") == "config" else 0, ""
    if command == ["pull", "ai"]:
        return 1 if state.get("aiImageMissing") else 0, ""
    if command == ["pull", "subscriptions"]:
        return 1 if state.get("subscriptionsImageMissing") else 0, ""
    if command[0] == "pull" and command[1] in IMAGES:
        return 1 if state.get(command[1] + "ImageMissing") else 0, ""
    if command[0] == "pull":
        return 1 if state.get("failAt") == "pull" else 0, ""
    if command == ["config", "--format", "json"]:
        env = dict(line.split("=", 1) for line in Path(environment).read_text().splitlines() if "=" in line)
        return 0, json.dumps({"services": {"server": server_config(environment),
            "subscriptions": {"image": env.get("SUBSCRIPTIONS_IMAGE",
                                               "ghcr.io/neigrok/windmill-monorepo:subscriptions-" + env["IMAGE_TAG"])},
            "ai": {"image": env.get("AI_IMAGE", "ghcr.io/neigrok/windmill-monorepo:ai-" + env["IMAGE_TAG"])},
            **{service: {"image": env.get(prefix(service) + "_IMAGE",
                                          "ghcr.io/neigrok/windmill-monorepo:" + service + "-" + env["IMAGE_TAG"]),
                         **({"sysctls": SYSCTLS[service]} if service in SYSCTLS else {})}
               for service in IMAGES},
            "caddy": {"image": "caddy:2"}}})
    if command == ["config", "--services"]:
        beside = [name for service in BESIDE for name in (service + "-db", service)]
        return 0, "\n".join(["db", "subscriptions-db", "ai-db", "server", "embedder", "subscriptions", "ai", *beside, GATEWAY, "caddy"]) + "\n"
    if arguments == SETTINGS_CHECK:
        refused = state.get("refusedServerSetting")
        if refused:
            sys.stderr.write(f"windmill-accounts: {refused}\n")
        return 1 if refused else 0, ""
    if command == ["ps", "-q", "server"]:
        return 0, "server-container"
    if command == ["ps", "-aq", "ai-db"]:
        return 0, "ai-provisioning-container"
    if command == ["ps", "-aq", "ai"]:
        return (1, "") if state.get("aiListFails") else (0, "ai-container")
    if command == ["ps", "-q", "ai"]:
        return 0, state.get("aiRunning", "")
    if command == ["logs", "--no-log-prefix", "--tail", "1", "ai-db"]:
        return 0, "PASS windmill_ai database: provisioned, refused to the backend role (rules unchanged)\n"
    if command == ["up", "-d", "--no-deps", "--pull", "never", "ai"]:
        return 1 if state.get("aiUpFails") else 0, ""
    if command == ["up", "-d", "--no-deps", "--pull", "never", "ai-db"]:
        return 1 if state.get("aiProvisionUpFails") else 0, ""
    for service, (provisioned, _) in BESIDE.items():
        if command == ["ps", "-aq", service + "-db"]:
            return 0, service + "-provisioning-container"
        if command == ["logs", "--no-log-prefix", "--tail", "1", service + "-db"]:
            return 0, state.get(service + "ProvisioningLine", provisioned)
        if command == ["up", "-d", "--no-deps", "--pull", "never", service + "-db"]:
            return 1 if state.get(service + "ProvisionUpFails") else 0, ""
    for service in IMAGES:
        if command == ["ps", "-aq", service]:
            return 0, service + "-container"
        if command == ["ps", "-q", service]:
            return 0, state.get(service + "Running", "")
        if command == ["up", "-d", "--no-deps", "--pull", "never", service]:
            return 1 if state.get(service + "UpFails") else 0, ""
    if command == ["ps", "-aq", "subscriptions-db"]:
        return 0, "provisioning-container"
    if command == ["ps", "-aq", "subscriptions"]:
        return 0, "subscriptions-container"
    if command == ["ps", "-q", "subscriptions"]:
        return 0, "subscriptions-container" if state.get("subscriptionsRunning", True) else ""
    if command == ["logs", "--no-log-prefix", "--tail", "1", "subscriptions-db"]:
        return 0, state.get("provisioningLine", PROVISIONED) + "\n"
    if command == SUBSCRIPTIONS_UP[1:]:
        return 1 if state.get("subscriptionsUpFails") else 0, ""
    if command == ["create", "--no-recreate", "--pull", "never", *PRODUCT_IMAGES, GATEWAY]:
        state.pop("withoutContainer", None)
        return 0, ""
    if command == BACKEND_UP[1:] and state.get("backendUpFails"):
        return 1, "Error response from daemon: No such image: caddy:2.8"
    if command[0] == "up":
        state["promoted"] = True
        if "--force-recreate" in command:
            if not state.get("staleMount"):
                state["caddyMount"] = Path("Caddyfile").read_text()
            if not state.get("staleConfig"):
                state["caddyActive"] = {"file": state["caddyMount"]}
        return 0, ""
    caddy = command[3:] if command[:3] == ["exec", "-T", "caddy"] else None
    if caddy == ["cat", "/etc/caddy/Caddyfile"]:
        return 0, state["caddyMount"]
    if caddy == ["caddy", "reload", "--config", "/etc/caddy/Caddyfile", "--adapter", "caddyfile"]:
        if not state.get("staleConfig"):
            state["caddyActive"] = {"file": state["caddyMount"]}
        return 0, ""
    if caddy == ["caddy", "adapt", "--config", "/etc/caddy/Caddyfile", "--adapter", "caddyfile"]:
        return 0, json.dumps({"file": state["caddyMount"]})
    if caddy == ["wget", "-qO-", "http://127.0.0.1:2019/config/"]:
        return 0, json.dumps(state["caddyActive"])
    server = command[3:] if command[:3] == ["exec", "-T", "server"] else None
    if server and server[:3] == ["sh", "-eu", "-c"]:
        if server[-1] == "installation-key-present":
            key = state.get("serverEnvironment", {}).get("AI_INSTALLATION_IP_HMAC_KEY", server_config()["environment"]["AI_INSTALLATION_IP_HMAC_KEY"])
            return (0, "") if 32 <= len(key) <= 1024 else (1, "PRIVATE_DEPLOY_SECRET")
        key, expected = server[-2:]
        actual = state.get("serverEnvironment", {}).get(key, server_config()["environment"][key])
        return (0, "") if actual == expected else (1, "PRIVATE_DEPLOY_SECRET")
    raise AssertionError("unmodeled docker command: " + repr(arguments))


# The host's lock (backend/deploy/README.md, "The host's lock"), as `vpsOpsLock` holds it: free, held by another
# operation past the deploy's wait, or released by it while the deploy waits. The calls on a lock another operation
# holds are kept, apart from docker's.
def flock_shim(arguments):
    path = Path(os.environ["WM_DEPLOY_STATE"])
    state = json.loads(path.read_text())
    holder = state.get("vpsOpsLock", "free")
    if holder == "free":
        return 0
    state.setdefault("locks", []).append(arguments)
    path.write_text(json.dumps(state))
    if holder == "released":
        return 1 if arguments[0] == "-n" else 0
    return 1


# What `docker inspect` says of the containers and images of the services beside the backend in IMAGES.
def inspect_beside(state, arguments):
    for service, image in IMAGES.items():
        if arguments == ["inspect", "--format", "{{.State.Status}} {{.State.ExitCode}}", service + "-provisioning-container"]:
            return state.get(service + "ProvisioningOutcome", "exited 0")
        if arguments == ["inspect", "--format", HEALTH, service + "-container"]:
            health = state.get(service + "Health", ["healthy"])
            return health.pop(0) if len(health) > 1 else health[0]
        if arguments == ["inspect", "--format", "{{.Image}}", service + "-container"]:
            return state.get(service + "RunningId", image)
        if arguments[:3] == ["inspect", "--format", "{{.Image}}"] and arguments[3] == state.get(service + "Running"):
            return state.get(service + "OldImageId", "sha256:" + "8" * 64)
        if arguments[:4] == ["image", "inspect", "--format", "{{.Id}}"] and ":" + service + "-" in arguments[4]:
            return state.get(service + "ImageId", image)
    return None


def docker_shim(arguments):
    path = Path(os.environ["WM_DEPLOY_STATE"])
    state = json.loads(path.read_text())
    state["commands"].append(arguments)
    if arguments[:3] == ["compose", "up", "-d"] and state.pop("killAt", None) == "up":
        path.write_text(json.dumps(state))
        os.kill(os.getppid(), signal.SIGKILL)
        return 0
    if arguments[:3] == ["inspect", "--format", '{"image":{{json .Config.Image}},"id":{{json .Image}}}']:
        status, output = 0, json.dumps({"image": state.get("serverImage", server_config()["image"]),
                                      "id": state.get("serverImageId", "sha256:" + "a" * 64)})
    elif arguments == ["inspect", "--format", HEALTH, "server-container"]:
        health = state.get("serverHealth", ["healthy"])
        status, output = 0, health.pop(0) if len(health) > 1 else health[0]
    elif arguments == ["inspect", "--format", "{{.State.Status}} {{.State.ExitCode}}", "ai-provisioning-container"]:
        status, output = 0, state.get("aiProvisioningOutcome", "exited 0")
    elif arguments == ["inspect", "--format", HEALTH, "ai-container"]:
        health = state.get("aiHealth", ["healthy"])
        status, output = 0, health.pop(0) if len(health) > 1 else health[0]
    elif arguments == ["inspect", "--format", "{{.Image}}", "ai-container"]:
        status, output = 0, state.get("aiRunningId", "sha256:" + "d" * 64)
    elif arguments[:3] == ["inspect", "--format", "{{.Image}}"] and arguments[3] == state.get("aiRunning"):
        status, output = 0, state.get("aiOldImageId", "sha256:" + "f" * 64)
    elif arguments[:4] == ["image", "inspect", "--format", "{{.Id}}"] and ":ai-" in arguments[4]:
        status, output = 0, state.get("aiImageId", "sha256:" + "d" * 64)
    elif (beside := inspect_beside(state, arguments)) is not None:
        status, output = 0, beside
    elif arguments == ["inspect", "--format", "{{.State.Status}} {{.State.ExitCode}}", "provisioning-container"]:
        status, output = 0, state.get("provisioningOutcome", "exited 0")
    elif arguments == ["inspect", "--format", HEALTH, "subscriptions-container"]:
        health = state.get("subscriptionsHealth", ["healthy"])
        status, output = 0, health.pop(0) if len(health) > 1 else health[0]
    elif arguments == ["inspect", "--format", "{{.Image}}", "subscriptions-container"]:
        status, output = 0, state.get("subscriptionsRunningId", "sha256:" + "b" * 64)
    elif arguments[:4] == ["image", "inspect", "--format", "{{.Id}}"] and arguments[4] in state.get("absentImages", []):
        status, output = 1, "Error: No such image: " + arguments[4]
    elif arguments[:4] == ["image", "inspect", "--format", "{{.Id}}"] and ":subscriptions-" in arguments[4]:
        status, output = 0, state.get("subscriptionsImageId", "sha256:" + "b" * 64)
    elif arguments[:4] == ["image", "inspect", "--format", "{{.Id}}"] and arguments[4].startswith("sha256:"):
        status, output = 0, arguments[4]
    elif arguments[:4] == ["image", "inspect", "--format", "{{.Id}}"]:
        status, output = 0, state.get("candidateImageId", "sha256:" + "a" * 64)
    elif arguments in (["image", "prune", "-af"], ["builder", "prune", "-af"]):
        status, output = 0, ""
        # Of the images the live deployment is pinned to, it takes each that no container uses.
        for service in state.get("withoutContainer", []):
            if IMAGES[service] in Path(".env").read_text():
                state.setdefault("absentImages", []).append(IMAGES[service])
    elif arguments[0] == "run":
        status, output = 0, ""
        for setting in state.get("refusedSettings", []):
            if "--sysctl=" + setting in arguments:
                status = 125
                sys.stderr.write(f"docker: Error response from daemon: failed to write sysctl {setting}: invalid argument\n")
    else:
        status, output = compose(state, arguments)
    path.write_text(json.dumps(state))
    sys.stdout.write(output)
    return status


if __name__ == "__main__":
    sys.exit({"docker": docker_shim, "flock": flock_shim}[sys.argv[1]](sys.argv[2:]))
