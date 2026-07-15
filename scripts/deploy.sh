#!/usr/bin/env bash
set -e

# Usage: ./scripts/deploy.sh <program-name>
# Example: ./scripts/deploy.sh escrow-contract

if [ -z "$1" ]; then
  echo "Usage: $0 <program-name>"
  echo "Example: $0 escrow-contract"
  exit 1
fi

PROGRAM_NAME="$1"
# Convert program-name to program_name for file paths
PROGRAM_FILE_NAME="${PROGRAM_NAME//-/_}"
# The Pinocchio escrow lives outside the Anchor workspace; its build artifacts
# are named after the crate's lib name.
if [ "$PROGRAM_NAME" = "escrow-v3" ]; then
  PROGRAM_FILE_NAME="escrow"
fi

# Check required environment variables
if [ -z "$RAIKU_DEPLOY_PAYER" ]; then
  echo "Error: RAIKU_DEPLOY_PAYER environment variable is not set"
  exit 1
fi

if [ -z "$RAIKU_RPC_URL" ]; then
  echo "Error: RAIKU_RPC_URL environment variable is not set"
  exit 1
fi

echo "Deploying $PROGRAM_NAME to private devnet..."

# Check that program keypair exists (should have been created before build)
KEYPAIR_PATH="target/deploy/${PROGRAM_FILE_NAME}-keypair.json"
if [ ! -f "$KEYPAIR_PATH" ]; then
  echo "Error: $KEYPAIR_PATH not found"
  echo "Program keypair should be created before running anchor build"
  exit 1
fi

# Write payer keypair to temporary location
echo "$RAIKU_DEPLOY_PAYER" > /tmp/payer-keypair.json

if [ "$PROGRAM_NAME" = "escrow-v3" ]; then
  # Not an Anchor program: deploy the cargo-build-sbf artifact directly.
  solana program deploy "target/deploy/${PROGRAM_FILE_NAME}.so" \
    --program-id "$KEYPAIR_PATH" \
    --url "$RAIKU_RPC_URL" \
    --keypair /tmp/payer-keypair.json \
    --use-rpc
else
  # Deploy using anchor deploy with explicit parameters
  anchor deploy \
    --program-name "$PROGRAM_NAME" \
    --program-keypair "$KEYPAIR_PATH" \
    --provider.cluster "$RAIKU_RPC_URL" \
    --provider.wallet /tmp/payer-keypair.json \
    --no-idl -- --use-rpc
fi

# Clean up temporary payer keypair
rm -f /tmp/payer-keypair.json

echo "Deployment of $PROGRAM_NAME completed successfully!"
