default: build

PWD := $(shell pwd)

# We dont set a toolchain because we want to use the one specified in the workspace rust-toolchain.toml file
CARGO = cargo
CARGO_SORT = cargo-sort
CARGO_NIGHTLY = cargo +nightly
ANCHOR = anchor

# Add color support for better readability
BOLD := $(shell tput bold 2>/dev/null || echo '')
GREEN := $(shell tput setaf 2 2>/dev/null || echo '')
RED := $(shell tput setaf 1 2>/dev/null || echo '')
RESET := $(shell tput sgr0 2>/dev/null || echo '')

# Add build optimization flags
CARGO_BUILD_FLAGS := --jobs $(shell nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4) $(if $(CARGO_PROFILE),--profile $(CARGO_PROFILE))
RUSTFLAGS ?= -C target-cpu=native

# Add error handling support
SHELL := bash
.SHELLFLAGS := -euo pipefail -c

################################################################################
# UTILITIES SECTION
#
# This section contains targets for general-purpose tasks unrelated to the
# codebase itself (e.g., installing dependencies, printing system specific
# information, etc).
################################################################################

.PHONY: help install sync-secrets init-programs \
 		check-stable-toolchain check-nightly-toolchain \
 		check-cargo-sort check-unused-deps

help:
	@echo "$(BOLD)Usage:$(RESET) make $(GREEN)<target>$(RESET)" ;\
	echo ;\
	echo "$(BOLD)Available targets:$(RESET)" ;\
	awk 'BEGIN {FS = ":.*?# |##"} \
		/^[a-zA-Z0-9%_-]+:.*?#/ {printf "  $(GREEN)%-30s$(RESET) %s\n", $$1, $$2} \
		/^##@/ {printf "\n$(BOLD)%s$(RESET)\n", substr($$0, 5)}' \
		$(MAKEFILE_LIST)

install: # Install all dependencies
	@chmod +x ./scripts/install-anchor.sh
	@./scripts/install-anchor.sh || { echo "$(RED)Failed to install anchor$(RESET)"; exit 1; }

setup: install # Set up the dev environment
	@echo "Setting up git hooks..."
	@chmod +x .githooks/*
	@git config --local core.hooksPath .githooks/

sync-secrets: # Sync secrets from GCloud to .env and target/deploy/
	@chmod +x ./scripts/sync-secrets.sh
	@./scripts/sync-secrets.sh

check-stable-toolchain: # Check if the stable toolchain is installed
	@if ! which rustup; then \
		echo "rustup not available, i hope you know what you're doing!"; \
	elif ! rustup toolchain list | grep -q stable; then \
		echo "Stable toolchain not found. Installing..."; \
		rustup toolchain install stable; \
	else \
		echo "Stable toolchain already installed."; \
	fi

check-nightly-toolchain: # Check if the nightly toolchain is installed
	@if ! which rustup; then \
		echo "rustup not available, i hope you know what you're doing!"; \
	elif ! rustup toolchain list | grep -q nightly; then \
		echo "Nightly toolchain not found. Installing..."; \
		rustup toolchain install nightly; \
	else \
		echo "Nightly toolchain already installed."; \
	fi

check-cargo-sort: # Check if cargo-sort is installed
	@if ! command -v cargo-sort &> /dev/null; then \
		echo "cargo-sort not found in PATH. Installing the binary"; \
			cargo install cargo-sort --force; 	else \
		echo "cargo-sort already installed in PATH."; \
	fi

check-unused-deps: # Check for unused dependencies in the project
	@echo "Checking for unused dependencies..."
	@./scripts/check-unused-dependencies.sh

init-programs: # Initialize tip-payment and tip-distribution programs on-chain
	npx tsx scripts/init-programs.ts \
		--authority $(AUTHORITY) \
		--expired-funds-account $(EXPIRED_FUNDS_ACCOUNT) \
		--num-epochs-valid $(NUM_EPOCHS_VALID) \
		--max-validator-commission-bps $(MAX_VALIDATOR_COMMISSION_BPS)

################################################################################
# CODE QUALITY SECTION
#
# This section contains targets for maintaining and improving the quality of the
# codebase.
################################################################################

.PHONY: clippy fmt sort-deps

clippy: check-stable-toolchain # Run clippy on the codebase
	$(CARGO) clippy --all-targets --all-features -- -D warnings

fmt: check-nightly-toolchain # Run rustfmt on the codebase
	$(CARGO_NIGHTLY) fmt -- --check

sort-deps: check-cargo-sort # Sort dependencies in Cargo.toml files
	$(CARGO_SORT) -w -c -g

################################################################################
# BUILD SECTION
#
# This section contains targets related to building the codebase.
################################################################################

.PHONY: clean build

clean: # Clean up the project
	$(ANCHOR) clean

build:
	$(ANCHOR) build

################################################################################
# TESTING SECTION
#
# This section contains targets for running tests to validate the functionality
# and reliability of the project.
################################################################################

.PHONY: test test-doc build-doc

test-mollusk: export SBF_OUT_DIR=../../target/deploy
test-mollusk: build # Run mollusk tests
	$(CARGO) test

test-anchor: install test-doc
	$(ANCHOR) test --validator legacy -- --features testing

test: test-doc test-anchor test-mollusk

test-doc: # Run all documentation tests
	$(CARGO) test --doc

build-doc: # Build documentation
	RUSTDOCFLAGS="-D warnings" $(CARGO) doc --no-deps --all-features
