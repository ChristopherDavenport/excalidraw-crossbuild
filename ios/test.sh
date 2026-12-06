#!/usr/bin/env bash
# Generate the bindings from a fresh host build, then run the Swift tests
# against it (Linux or macOS). Extra arguments go to `swift test`.
set -euo pipefail
cd "$(dirname "$0")"
./generate.sh
swift test "$@"
