#!/usr/bin/env bash

# Exit on first error
set -e

# Check if cargo-machete is installed
if ! command -v cargo-machete &> /dev/null; then
    echo "cargo-machete is not installed. Installing..."
    # NOTE: Fixed version since from 0.8.0 onwards Rust edition 2024 is required.
    cargo install --version 0.7.0 cargo-machete
fi

# Run cargo machete directly
cargo machete