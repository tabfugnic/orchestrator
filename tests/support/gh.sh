case "$1 $2" in
  'pr view') cat "$HEAD_LOG"; exit ;;
  'pr comment')
    test "$3" = https://github.com/example/repo/pull/7
    test "$4" = --body
    test "$MODE" != unpublished
    echo "$5" > "$REPORT"
    exit ;;
  'pr create') git ls-remote origin "refs/heads/$4" | cut -f1 > "$HEAD_LOG" ;;
  *) exit 1 ;;
esac
echo "$@" >> "$PR_LOG"
echo https://github.com/example/repo/pull/7
