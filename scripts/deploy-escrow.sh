#!/bin/bash
set -e

# Check required environment variables
if [ -z "$RAIKU_ESCROW_CONTRACT_PAYER" ]; then
  echo "Error: RAIKU_ESCROW_CONTRACT_PAYER environment variable is not set"
  exit 1
fi

if [ -z "$RAIKU_DEVNET_RPC_URL" ]; then
  echo "Error: RAIKU_DEVNET_RPC_URL environment variable is not set"
  exit 1
fi

echo "Deploying escrow-contract to private devnet..."

# Check that program keypair exists (should have been created before build)
if [ ! -f "target/deploy/escrow_contract-keypair.json" ]; then
  echo "Error: target/deploy/escrow_contract-keypair.json not found"
  echo "Program keypair should be created before running anchor build"
  exit 1
fi

# Write payer keypair to temporary location
echo "$RAIKU_ESCROW_CONTRACT_PAYER" > /tmp/payer-keypair.json

# Deploy using anchor deploy with explicit parameters
anchor deploy \
  --program-name escrow-contract \
  --program-keypair target/deploy/escrow_contract-keypair.json \
  --provider.cluster "$RAIKU_DEVNET_RPC_URL" \
  --provider.wallet /tmp/payer-keypair.json

# Clean up temporary payer keypair
rm -f /tmp/payer-keypair.json

echo "Deployment completed successfully!"
