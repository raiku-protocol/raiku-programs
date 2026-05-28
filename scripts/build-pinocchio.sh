#!/usr/bin/env bash

RUSTFLAGS="-Cstrip=symbols \
           -Copt-level=z \
           -Cpanic=abort \
           -Zlocation-detail=none \
           -Zunstable-options" \
  cargo +nightly build-sbf --manifest-path pinocchio/escrow/Cargo.toml
