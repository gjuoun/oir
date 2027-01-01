#!/bin/sh
:; for a in "$@"; do case "$a" in panic=abort|panic=immediate-abort|-Cpanic=abort|-Cpanic=immediate-abort) exec "$@" -C force-unwind-tables=no;; esac; done; exec "$@"
@%*
