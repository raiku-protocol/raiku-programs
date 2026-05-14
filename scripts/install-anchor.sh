#!/usr/bin/env bash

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

yarn add ts-mocha
yarn add ts-node
