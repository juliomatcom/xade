#!/bin/sh
# Fake `llama-server` for the unit tests. Never shipped.
#
# Run through a symlink named `llama-server` in a per-test folder holding: `exe` (the path of the
# test binary, which answers /health as `testing::fakes::fake_llama_server`), `load_ms` (how long /health
# answers 503) and an optional `mode`:
#   crash  exits 3 with a line on stderr
#   flaky  fails once like a lost port race, then behaves
# The script is never written at test time, so exec cannot hit "text file busy".
here=$(dirname "$0")
case "$(cat "$here/mode" 2>/dev/null)" in
crash)
    echo 'boom: cannot load model' >&2
    exit 3
    ;;
flaky)
    if [ ! -e "$here/tried-once" ]; then
        touch "$here/tried-once"
        echo "couldn't bind HTTP server socket, hostname: 127.0.0.1" >&2
        exit 1
    fi
    ;;
esac
while [ $# -gt 0 ]; do
    case "$1" in --port) XADE_FAKE_PORT="$2"; shift ;; esac
    shift
done
XADE_FAKE_LOAD_MS=$(cat "$here/load_ms")
export XADE_FAKE_PORT XADE_FAKE_LOAD_MS
exec "$(cat "$here/exe")" --ignored --exact testing::fakes::fake_llama_server --nocapture
