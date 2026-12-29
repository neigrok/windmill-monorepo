#!/usr/bin/env python3
import hashlib
import subprocess
import sys

# Backend CI builds every image again for each commit, and no two builds share a content ID, so an image's ID cannot
# say whether anything it is built from changed. The commit can. Each unit deploy-production.sh keeps or deploys on
# its own is built from the paths its rules count: the longest rule naming a path decides, and Markdown never counts.
# Given a commit, this prints each unit's fingerprint, the sha256 of the git tree entries its rules count there, as the
# .env lines the deploy workflow renders (README.md, "What a deploy replaces").
RECIPE = ".github/workflows/backend.yml"
UNITS = {
    # The server and its migration, one image, and the embedder. backend/Dockerfile copies the whole contract and nothing
    # of deploy/ or its tests.
    "BACKEND_INPUTS": {
        "backend/": True,
        "backend/deploy/": False,
        "backend/test/deploy/": False,
        "services/embedder/": True,
        "packages/api-contract/": True,
        RECIPE: True,
    },
    "SUBSCRIPTIONS_INPUTS": {"services/subscriptions/": True, RECIPE: True},
    "AI_INPUTS": {"services/ai/": True, RECIPE: True},
    "ANALYTICS_INPUTS": {"services/analytics/": True, RECIPE: True},
    # Beside its own folder, a product's Dockerfile copies the two shared packages, the product's own rules and the registry
    # the service embeds.
    "ROADMAP_INPUTS": {
        "services/roadmap/": True,
        "services/roadmap/crates/mcp/src/quickstart.md": True,
        "packages/sync/": True,
        "packages/service/": True,
        "packages/products/Cargo.toml": True,
        "packages/products/crates/roadmap/": True,
        "packages/api-contract/roadmap/sync/roadmap.registry.json": True,
        RECIPE: True,
    },
    # As roadmap's does, services/gym/Dockerfile copies the shared packages and gym's rules, and the contract's files the
    # service embeds.
    "GYM_INPUTS": {
        "services/gym/": True,
        "packages/sync/": True,
        "packages/service/": True,
        "packages/products/Cargo.toml": True,
        "packages/products/crates/gym/": True,
        "packages/products/crates/order/": True,
        "packages/api-contract/gym/sync/gym.registry.json": True,
        "packages/api-contract/gym/catalog-3.json": True,
        "packages/api-contract/gym/movements.json": True,
        RECIPE: True,
    },
    "JOURNAL_INPUTS": {
        "services/journal/": True,
        "packages/sync/": True,
        "packages/service/": True,
        "packages/products/Cargo.toml": True,
        "packages/products/crates/journal/": True,
        "packages/api-contract/journal/sync/journal.registry.json": True,
        RECIPE: True,
    },
    # Of the contract its Dockerfile copies nothing.
    "AGENTS_GATEWAY_INPUTS": {
        "services/agents-gateway/": True,
        "packages/sync/": True,
        "packages/service/": True,
        RECIPE: True,
    },
}


def counts(rules, path):
    if path.endswith(".md") and path not in rules:
        return False
    naming = [rule for rule in rules if path == rule or (rule.endswith("/") and path.startswith(rule))]
    return bool(naming) and rules[max(naming, key=len)]


def main():
    listing = subprocess.run(["git", "ls-tree", "-r", "-z", "--full-tree", sys.argv[1]],
                             check=True, capture_output=True).stdout
    entries = [entry for entry in listing.split(b"\0") if entry]
    for unit, rules in UNITS.items():
        counted = [entry for entry in entries
                   if counts(rules, entry.partition(b"\t")[2].decode("utf-8", "surrogateescape"))]
        print(unit + "=" + hashlib.sha256(b"\0".join(counted)).hexdigest())


if __name__ == "__main__":
    main()
