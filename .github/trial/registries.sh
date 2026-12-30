#!/usr/bin/env bash
# What the action's first step costs with each registry as it is, refusing at once, and saying nothing.
set -uo pipefail
yq '.runs.steps[0].run' .github/actions/postgres/action.yml >/tmp/pull.sh
yq '.runs.steps[1].run' .github/actions/postgres/action.yml >/tmp/start.sh
cp /etc/hosts /tmp/hosts
try() {
  local what=$1
  shift
  { cat /tmp/hosts; printf '%s\n' "$@"; } | sudo tee /etc/hosts >/dev/null
  docker rm -f postgres >/dev/null 2>&1
  docker images -q | sort -u | xargs -r docker rmi -f >/dev/null 2>&1
  echo "=== $what"
  local began=$SECONDS
  bash -eo pipefail /tmp/pull.sh 2>&1 | cut -c1-300
  echo "=== it took $((SECONDS - began)) s and ended with ${PIPESTATUS[0]}"
  docker image inspect postgres:16 --format '{{.Id}}' 2>&1 | head -1
}
nowhere=10.255.255.1
try "all as they are" ""
bash -eo pipefail /tmp/start.sh && docker exec postgres psql -U postgres -Atc 'show fsync; show server_version' | paste -sd' '
try "Amazon refuses" "127.0.0.1 public.ecr.aws"
try "Amazon and Google refuse" "127.0.0.1 public.ecr.aws" "127.0.0.1 mirror.gcr.io"
try "all three refuse" "127.0.0.1 public.ecr.aws" "127.0.0.1 mirror.gcr.io" "127.0.0.1 registry-1.docker.io" "127.0.0.1 auth.docker.io"
try "Amazon says nothing" "$nowhere public.ecr.aws"
try "Amazon and Google say nothing" "$nowhere public.ecr.aws" "$nowhere mirror.gcr.io"
layers=$(curl -s -o /dev/null -w '%{redirect_url}' -H "Authorization: Bearer $(curl -s 'https://public.ecr.aws/token/?scope=repository:docker/library/postgres:pull&service=public.ecr.aws' | jq -r .token)" \
  "https://public.ecr.aws/v2/docker/library/postgres/blobs/$(curl -s -H 'Accept: application/vnd.oci.image.manifest.v1+json' -H "Authorization: Bearer $(curl -s 'https://public.ecr.aws/token/?scope=repository:docker/library/postgres:pull&service=public.ecr.aws' | jq -r .token)" \
  "https://public.ecr.aws/v2/docker/library/postgres/manifests/$(docker buildx imagetools inspect public.ecr.aws/docker/library/postgres:16 --raw | jq -r '.manifests[] | select(.platform.architecture == "amd64" and .platform.os == "linux") | .digest' | head -1)" | jq -r '.layers[0].digest')" | cut -d/ -f3)
echo "Amazon's layers come from [$layers]"
[[ -z $layers ]] || try "Amazon's layers never come" "$nowhere $layers"
sudo cp /tmp/hosts /etc/hosts
