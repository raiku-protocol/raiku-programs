#!/usr/bin/env bash
set -e

# Usage: ./scripts/deploy-escrow-v3.sh
#
# Builds the Pinocchio escrow program from ESCROW_V3_DEPLOY_REF and deploys it
# to the private devnet. The build is pinned to a release tag instead of the
# current checkout: newer escrow builds require the marketplace co-signer on
# settle_payment, which deployed clients do not send yet. Bump the pin when
# the client side ships.
ESCROW_V3_DEPLOY_REF="v0.3.0"

# Check required environment variables
if [ -z "$RAIKU_DEPLOY_PAYER" ]; then
  echo "Error: RAIKU_DEPLOY_PAYER environment variable is not set"
  exit 1
fi

if [ -z "$RAIKU_RPC_URL" ]; then
  echo "Error: RAIKU_RPC_URL environment variable is not set"
  exit 1
fi

# Check that program keypair exists (created by CI / make sync-secrets)
PROGRAM_KEYPAIR="target/deploy/escrow-keypair.json"
if [ ! -f "$PROGRAM_KEYPAIR" ]; then
  echo "Error: $PROGRAM_KEYPAIR not found"
  echo "Program keypair should be created before running this script"
  exit 1
fi
PROGRAM_KEYPAIR="$(pwd)/$PROGRAM_KEYPAIR"

echo "Deploying escrow v3 ($ESCROW_V3_DEPLOY_REF) to private devnet..."

# Build the pinned ref in a temporary worktree (the CI checkout is shallow
# and has no tags, so fetch the tag explicitly).
BUILD_ROOT="$(mktemp -d)"
BUILD_DIR="$BUILD_ROOT/src"
cleanup() {
  git worktree remove --force "$BUILD_DIR" 2>/dev/null || true
  rm -rf "$BUILD_ROOT"
  rm -f /tmp/payer-keypair.json
}
trap cleanup EXIT

git fetch --force origin "refs/tags/$ESCROW_V3_DEPLOY_REF:refs/tags/$ESCROW_V3_DEPLOY_REF"
git worktree add --detach "$BUILD_DIR" "$ESCROW_V3_DEPLOY_REF"

(cd "$BUILD_DIR" && SBF_OUT_DIR="$BUILD_DIR/target/deploy" ./scripts/build-pinocchio.sh)

# Write payer keypair to temporary location
echo "$RAIKU_DEPLOY_PAYER" > /tmp/payer-keypair.json

solana program deploy "$BUILD_DIR/target/deploy/escrow.so" \
  --program-id "$PROGRAM_KEYPAIR" \
  --url "$RAIKU_RPC_URL" \
  --keypair /tmp/payer-keypair.json \
  --use-rpc

echo "Deployment of escrow v3 completed successfully!"
