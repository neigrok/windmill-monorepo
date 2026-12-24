#!/bin/bash
# Makes the account a store's reviewer signs in to, in production: draws its address and its code into the private file named,
# unless that file holds them already, gives both to the deploy as secrets, deploys the image that serves now with them, and
# fills the account (fill.mjs). It prints neither the address nor the code; read them from the file to type them into the
# store's form. Run again, it keeps the same address and code and fills only the rooms that are empty.
# Run: tools/reviewer-account/set-up.sh <private file>     (needs `gh` signed in and web/node_modules)
set -euo pipefail

named=${1:?the private file to keep the address and the code in}
file="$(cd "$(dirname "$named")" && pwd)/$(basename "$named")"
cd "$(dirname "$0")/../.."

if [ ! -s "$file" ]; then
  umask 077
  python3 -c 'import secrets
print(f"WINDMILL_REVIEWER_EMAIL=reviewer-{secrets.token_hex(6)}@windmill.works")
print(f"WINDMILL_REVIEWER_CODE={secrets.randbelow(10**6):06d}")' > "$file"
fi
chmod 600 "$file"
set -a
. "$file"
set +a

echo "1 of 3  giving the address and the code to the deploy"
for name in WINDMILL_REVIEWER_EMAIL WINDMILL_REVIEWER_CODE; do
  printf '%s' "${!name}" | gh secret set "$name"
done

echo "2 of 3  deploying the server with them, a few minutes"
image=$(gh run list --workflow backend.yml --branch main --event push --status success --limit 1 --json headSha --jq '.[0].headSha')
before=$(gh run list --workflow deploy.yml --event workflow_dispatch --limit 1 --json databaseId --jq '.[0].databaseId // 0')
gh workflow run deploy.yml --ref main -f image_tag="$image" > /dev/null
run=$before
until [ "$run" != "$before" ]; do
  sleep 5
  run=$(gh run list --workflow deploy.yml --event workflow_dispatch --limit 1 --json databaseId --jq '.[0].databaseId // 0')
done
gh run watch "$run" --interval 15 --exit-status > /dev/null

echo "3 of 3  filling the account"
WINDMILL_ORIGIN=https://windmill.works node tools/reviewer-account/fill.mjs
echo "The address and the code are in $file"
