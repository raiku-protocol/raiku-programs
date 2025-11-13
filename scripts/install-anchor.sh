#!/usr/bin/env bash

if ! command -v avm &> /dev/null; then
    echo 'avm not installed. Installing...'
    cargo install --git https://github.com/coral-xyz/anchor avm --force
    avm --version
fi

if ! command -v anchor &> /dev/null; then
    echo 'anchor not installed. Installing...'
    avm install 0.32.1
    avm use 0.32.1
    anchor --version
fi


