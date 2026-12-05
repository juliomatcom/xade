#!/bin/sh
# A `llama-server` that never gets healthy: it ignores its arguments and sleeps, so a model
# stays "loading" for the e2e tests. Never shipped; reached through a symlink so no executable
# is written at test time ("text file busy").
exec sleep 30
