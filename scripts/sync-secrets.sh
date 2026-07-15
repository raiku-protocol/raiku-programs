#!/usr/bin/env bash
set -e

# Syncs secrets from Google Cloud Secret Manager to local .env and target/deploy/

RED='\033[0;31m'
GREEN='\033[0;32m'
NC='\033[0m'

GCP_PROJECT="${GCP_PROJECT:-}"

while [[ $# -gt 0 ]]; do
  case $1 in
    --project)
      GCP_PROJECT="$2"
      shift 2
      ;;
    *)
      echo -e "${RED}Unknown argument: $1${NC}"
      exit 1
      ;;
  esac
done

if ! command -v gcloud &> /dev/null; then
  echo -e "${RED}Error: gcloud CLI not installed${NC}"
  exit 1
fi

if ! gcloud auth list --filter=status:ACTIVE --format="value(account)" | head -n1 | grep -q .; then
  echo -e "${RED}Error: Not authenticated. Run: gcloud auth login${NC}"
  exit 1
fi

if [ -z "$GCP_PROJECT" ]; then
  GCP_PROJECT=$(gcloud config get-value project 2>/dev/null)
  if [ -z "$GCP_PROJECT" ]; then
    echo -e "${RED}Error: No GCP project. Set GCP_PROJECT or use --project${NC}"
    exit 1
  fi
fi

echo -e "${GREEN}Using project: ${GCP_PROJECT}${NC}"

mkdir -p target/deploy

fetch_secret() {
  gcloud secrets versions access latest --secret="$1" --project="$GCP_PROJECT"
}

echo ""
echo "=== Syncing Secrets ==="

# Program keypairs
value=$(fetch_secret "devnet-programs-escrow-contract-keypair")
echo "$value" > target/deploy/escrow_contract-keypair.json
echo -e "${GREEN}✓ escrow_contract-keypair.json${NC}"

value=$(fetch_secret "devnet-programs-escrow-v3-keypair")
echo "$value" > target/deploy/escrow-keypair.json
echo -e "${GREEN}✓ escrow-keypair.json${NC}"

value=$(fetch_secret "devnet-programs-tip-payment-keypair")
echo "$value" > target/deploy/tip_payment-keypair.json
echo -e "${GREEN}✓ tip_payment-keypair.json${NC}"

value=$(fetch_secret "devnet-programs-tip-distribution-keypair")
echo "$value" > target/deploy/tip_distribution-keypair.json
echo -e "${GREEN}✓ tip_distribution-keypair.json${NC}"

echo ""
echo -e "${GREEN}Done.${NC}"
