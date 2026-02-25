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
PROGRAM_FILE_NAME="${PROGRAM_NAME//-/_}"

echo "==========================================="
echo "DEPLOYMENT DEBUG INFORMATION"
echo "==========================================="
echo "Program: $PROGRAM_NAME"
echo "File name: $PROGRAM_FILE_NAME"
echo "Timestamp: $(date -u +"%Y-%m-%d %H:%M:%S UTC")"
echo ""

if [ -z "$RAIKU_DEPLOY_PAYER" ]; then
  echo "Error: RAIKU_DEPLOY_PAYER environment variable is not set"
  exit 1
fi

if [ -z "$RAIKU_RPC_URL" ]; then
  echo "Error: RAIKU_RPC_URL environment variable is not set"
  exit 1
fi

echo "Deploying $PROGRAM_NAME to private devnet..."
echo ""

KEYPAIR_PATH="target/deploy/${PROGRAM_FILE_NAME}-keypair.json"
if [ ! -f "$KEYPAIR_PATH" ]; then
  echo "Error: $KEYPAIR_PATH not found"
  echo "Program keypair should be created before running anchor build"
  exit 1
fi

echo "Writing payer keypair to temporary location..."
echo "$RAIKU_DEPLOY_PAYER" > /tmp/payer-keypair.json
echo "Payer keypair written successfully"
echo ""

echo "==========================================="
echo "PROGRAM INFORMATION"
echo "==========================================="
PROGRAM_PATH="target/deploy/${PROGRAM_FILE_NAME}.so"
if [ -f "$PROGRAM_PATH" ]; then
  PROGRAM_SIZE=$(wc -c < "$PROGRAM_PATH")
  echo "Program path: $PROGRAM_PATH"
  PROGRAM_SIZE_MB=$(awk "BEGIN {printf \"%.2f\", $PROGRAM_SIZE/1024/1024}")
  echo "Program size: $PROGRAM_SIZE bytes ($PROGRAM_SIZE_MB MB)"
else
  echo "Error: Program binary not found at $PROGRAM_PATH"
  exit 1
fi

PROGRAM_ID=$(solana-keygen pubkey "$KEYPAIR_PATH" 2>&1)
echo "Program ID: $PROGRAM_ID"
echo ""

echo "==========================================="
echo "RPC INFORMATION"
echo "==========================================="
echo "RPC URL: $RAIKU_RPC_URL"
echo ""
echo "Testing RPC connectivity..."
if ! RPC_VERSION=$(solana cluster-version --url "$RAIKU_RPC_URL" 2>&1); then
  echo "Warning: Unable to get cluster version"
  echo "Error output: $RPC_VERSION"
else
  echo "Cluster version: $RPC_VERSION"
fi
echo ""

if ! TX_COUNT=$(solana transaction-count --url "$RAIKU_RPC_URL" 2>&1); then
  echo "Warning: Unable to get transaction count"
  echo "Error output: $TX_COUNT"
else
  echo "Transaction count: $TX_COUNT"
fi
echo ""

echo "Testing RPC with curl..."
CURL_RESPONSE=$(curl -s -X POST -H "Content-Type: application/json" -d '{"jsonrpc":"2.0","id":1,"method":"getHealth"}' "$RAIKU_RPC_URL" 2>&1 || echo "curl failed")
echo "RPC health check response: $CURL_RESPONSE"
echo ""

echo "==========================================="
echo "PAYER ACCOUNT INFORMATION"
echo "==========================================="
PAYER_PUBKEY=$(solana-keygen pubkey /tmp/payer-keypair.json 2>&1)
if [ $? -eq 0 ]; then
  echo "Payer public key: $PAYER_PUBKEY"
else
  echo "Error getting payer pubkey: $PAYER_PUBKEY"
  rm -f /tmp/payer-keypair.json
  exit 1
fi
echo ""

echo "Checking payer balance..."
PAYER_BALANCE_OUTPUT=$(solana balance /tmp/payer-keypair.json --url "$RAIKU_RPC_URL" 2>&1)
BALANCE_EXIT_CODE=$?
echo "Balance command output: $PAYER_BALANCE_OUTPUT"
echo "Balance command exit code: $BALANCE_EXIT_CODE"

if [ $BALANCE_EXIT_CODE -eq 0 ]; then
  PAYER_BALANCE=$(echo "$PAYER_BALANCE_OUTPUT" | grep -oE '[0-9]+\.[0-9]+' | head -1)
  if [ -n "$PAYER_BALANCE" ]; then
    echo "Payer balance: $PAYER_BALANCE SOL"
    if awk "BEGIN {exit !($PAYER_BALANCE < 1.0)}"; then
      echo "WARNING: Payer balance is critically low (< 1 SOL)"
      echo "Deployment will likely fail due to insufficient funds"
    fi
  else
    echo "Warning: Could not parse balance from output"
  fi
else
  echo "Warning: Unable to check payer balance (non-zero exit code)"
fi
echo ""

echo "Checking if program already exists on-chain..."
EXISTING_PROGRAM=$(solana program show "$PROGRAM_ID" --url "$RAIKU_RPC_URL" 2>&1)
if echo "$EXISTING_PROGRAM" | grep -q "ProgramId:"; then
  echo "Program already exists on-chain:"
  echo "$EXISTING_PROGRAM"
  echo ""
  echo "This will be an UPGRADE, not a fresh deployment"
  
  EXISTING_SIZE=$(echo "$EXISTING_PROGRAM" | grep -oP "Data Length: \K[0-9]+" || echo "unknown")
  echo "Existing program size: $EXISTING_SIZE bytes"
  echo "New program size: $PROGRAM_SIZE bytes"
  
  if [ "$EXISTING_SIZE" != "unknown" ] && [ "$PROGRAM_SIZE" -gt "$EXISTING_SIZE" ]; then
    SIZE_DIFF=$((PROGRAM_SIZE - EXISTING_SIZE))
    echo "Size increase: $SIZE_DIFF bytes"
    ESTIMATED_COST=$(awk "BEGIN {printf \"%.4f\", $SIZE_DIFF / 1024 * 0.00069}")
    echo "Estimated additional cost: ~$ESTIMATED_COST SOL"
  fi
else
  echo "Program does not exist on-chain yet (fresh deployment)"
  ESTIMATED_COST=$(awk "BEGIN {printf \"%.4f\", $PROGRAM_SIZE / 1024 * 0.00069}")
  echo "Estimated deployment cost: ~$ESTIMATED_COST SOL"
fi
echo ""

echo "==========================================="
echo "ANCHOR CONFIGURATION"
echo "==========================================="
echo "Anchor version:"
anchor --version
echo ""

echo "Solana CLI version:"
solana --version
echo ""

echo "==========================================="
echo "DEPLOYING PROGRAM"
echo "==========================================="
echo "Command: anchor deploy \\"
echo "  --program-name $PROGRAM_NAME \\"
echo "  --program-keypair $KEYPAIR_PATH \\"
echo "  --provider.cluster $RAIKU_RPC_URL \\"
echo "  --provider.wallet /tmp/payer-keypair.json \\"
echo "  -- --use-rpc --commitment confirmed --max-sign-attempts 50"
echo ""
echo "Starting deployment at $(date -u +"%Y-%m-%d %H:%M:%S UTC")..."
echo ""

set +e
DEPLOY_OUTPUT=$(anchor deploy \
  --program-name "$PROGRAM_NAME" \
  --program-keypair "$KEYPAIR_PATH" \
  --provider.cluster "$RAIKU_RPC_URL" \
  --provider.wallet /tmp/payer-keypair.json \
  -- --use-rpc --commitment confirmed --max-sign-attempts 50 2>&1)
DEPLOY_EXIT_CODE=$?
set -e

echo "Deployment finished at $(date -u +"%Y-%m-%d %H:%M:%S UTC")"
echo "Exit code: $DEPLOY_EXIT_CODE"
echo ""
echo "Full deployment output:"
echo "-------------------------------------------"
echo "$DEPLOY_OUTPUT"
echo "-------------------------------------------"
echo ""

if [ $DEPLOY_EXIT_CODE -ne 0 ]; then
  echo "==========================================="
  echo "DEPLOYMENT FAILED - POST-MORTEM"
  echo "==========================================="
  
  echo "Checking payer balance after failed deployment..."
  POST_BALANCE=$(solana balance /tmp/payer-keypair.json --url "$RAIKU_RPC_URL" 2>&1 || echo "Unable to check")
  echo "Post-deployment balance: $POST_BALANCE"
  echo ""
  
  echo "Checking program state after failed deployment..."
  POST_PROGRAM=$(solana program show "$PROGRAM_ID" --url "$RAIKU_RPC_URL" 2>&1 || echo "Unable to check program state")
  echo "$POST_PROGRAM"
  echo ""
  
  echo "Checking recent transactions for payer..."
  RECENT_TXS=$(solana transaction-history "$PAYER_PUBKEY" --url "$RAIKU_RPC_URL" --limit 5 2>&1 || echo "Unable to get transaction history")
  echo "$RECENT_TXS"
  echo ""
  
  if echo "$DEPLOY_OUTPUT" | grep -qi "insufficient"; then
    echo "DIAGNOSIS: Insufficient funds detected in error message"
  elif echo "$DEPLOY_OUTPUT" | grep -qi "timeout\|expired"; then
    echo "DIAGNOSIS: Transaction timeout or expiration detected"
  elif echo "$DEPLOY_OUTPUT" | grep -qi "unable to confirm"; then
    echo "DIAGNOSIS: Transaction confirmation failure"
    echo "Possible causes:"
    echo "  - RPC node not catching up with the network"
    echo "  - Network congestion"
    echo "  - Transaction dropped from mempool"
  else
    echo "DIAGNOSIS: Unknown error - check deployment output above"
  fi
  
  rm -f /tmp/payer-keypair.json
  exit $DEPLOY_EXIT_CODE
fi

echo "==========================================="
echo "DEPLOYMENT SUCCESSFUL"
echo "==========================================="
echo "Verifying deployed program..."
FINAL_PROGRAM=$(solana program show "$PROGRAM_ID" --url "$RAIKU_RPC_URL" 2>&1)
echo "$FINAL_PROGRAM"
echo ""

FINAL_BALANCE=$(solana balance /tmp/payer-keypair.json --url "$RAIKU_RPC_URL" 2>&1)
echo "Final payer balance: $FINAL_BALANCE"

rm -f /tmp/payer-keypair.json

echo ""
echo "Deployment of $PROGRAM_NAME completed successfully!"
echo "==========================================="
