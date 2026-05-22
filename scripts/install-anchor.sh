#!/usr/bin/env bash

# Pin Node to the version CI runs (see .nvmrc). Newer Node versions break
# named-export interop for `@anchor-lang/core`'s CJS build, which makes
# `anchor.BN` (and similar named imports) undefined under ts-mocha.
REQUIRED_NODE_VERSION="$(cat "$(dirname "$0")/../.nvmrc" 2>/dev/null | tr -d '[:space:]')"
CURRENT_NODE_VERSION="$(node --version 2>/dev/null | sed 's/^v//')"

if [ -n "$REQUIRED_NODE_VERSION" ] && [ "$CURRENT_NODE_VERSION" != "$REQUIRED_NODE_VERSION" ]; then
    echo "Error: Node $REQUIRED_NODE_VERSION required (got ${CURRENT_NODE_VERSION:-none})." >&2
    echo "       Run 'nvm use' (reads .nvmrc) before 'make test'." >&2
    exit 1
fi

if ! command -v avm &> /dev/null; then
    echo 'avm not installed. Installing...'
    cargo install --git https://github.com/coral-xyz/anchor avm --force
    avm --version
fi

if ! command -v anchor &> /dev/null; then
    echo 'anchor not installed. Installing...'
    avm install 1.0.2
    avm use 1.0.2
    anchor --version
fi

yarn install
