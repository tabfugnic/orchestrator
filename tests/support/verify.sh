set -eu
test -z "${LINEAR_API_KEY:-}${GH_TOKEN:-}${GITHUB_TOKEN:-}${PRIVATE_VALUE:-}"
test ! -e local-only
test ! -e "$PRIVATE_PATH_SENTINEL"
echo "Checked $(git rev-parse HEAD) against $1"
cat greeting.txt
if grep -qx unavailable greeting.txt; then
    echo "Missing test tool"
    exit 127
fi
grep -qx hello greeting.txt
