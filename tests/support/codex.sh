test "$1" = exec
test ! -e local-only
test ! -e greeting.txt
test -z "${LINEAR_API_KEY:-}"
prompt=$(cat)
echo "$prompt" | grep -q 'Follow the instructions'
if test "$3" = read-only; then
  test "$4" = --ephemeral
  echo "$prompt" | grep -q 'Check the exact greeting'
  if echo "$prompt" | grep -q 'Added greeting'; then exit 9; fi
  head=$(cat "$HEAD_LOG")
  echo "$prompt" | grep -q "git diff $(git rev-parse HEAD) $head"
  case "$MODE" in
    error) echo Approve; exit 1 ;;
    empty) exit 0 ;;
    stale) echo changed > "$HEAD_LOG" ;;
  esac
  if test "$(git show "$head:greeting.txt")" = hello; then
    echo Approve
    echo "Verified the exact greeting with git show."
  else
    echo "Changes required"
    echo "greeting.txt:1 contains goodbye. Replace with hello to meet the request and check the first line."
  fi
  exit 0
fi
test "$3" = workspace-write
echo "$prompt" | grep -q 'Write hello to greeting.txt'
pwd >> "$TRACE"
case "$prompt" in
  *TEST-1*)
    if test "$GREETING" = goodbye; then echo 'exit 0' > bin/verify; fi
    echo "$GREETING" > greeting.txt; echo 'Added greeting' ;;
  *TEST-2*) echo 'Nothing to change' ;;
  *TEST-3*) echo partial > broken; echo 'agent error' >&2; exit 2 ;;
  *) exit 3 ;;
esac
