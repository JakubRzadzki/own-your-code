#!/bin/sh
# Runs remind.py with whatever Python is available. Only exit code 2 means "pause the commit".
# Everything else becomes 0, because Copilot blocks every tool call when a hook errors.
call=$(cat)
case "$call" in
    *commit*) ;;
    *) exit 0 ;; # called before every shell command, so leave quickly
esac

script="$(dirname "$0")/remind.py"
for python in python3 python; do
    if "$python" -c "" >/dev/null 2>&1; then
        printf '%s' "$call" | "$python" "$script"
        [ $? -eq 2 ] && exit 2
        exit 0
    fi
done
exit 0
