#!/bin/bash
set -e

# Usage: ./scripts/validate-idl.sh <program-name>
# Example: ./scripts/validate-idl.sh escrow

if [ -z "$1" ]; then
  echo "Usage: $0 <program-name>"
  echo "Example: $0 escrow"
  exit 1
fi

PROGRAM_NAME="$1"
# Convert program-name to program_name for file paths
PROGRAM_FILE_NAME="${PROGRAM_NAME//-/_}"

diff target/idl/$PROGRAM_FILE_NAME.json idl/$PROGRAM_FILE_NAME.json

echo "Validate-Idl of $PROGRAM_NAME completed successfully!"
