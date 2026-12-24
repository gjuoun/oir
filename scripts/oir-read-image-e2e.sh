#!/usr/bin/env bash
# OIR-72: real-binary read-image e2e (mock completions server).
set -uo pipefail
cargo test -p oir --test config_bind_e2e read_image
