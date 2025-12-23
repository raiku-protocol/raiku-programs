# Raiku Programs

Solana smart contracts for the Raiku protocol, built using the Anchor framework. Currently includes the escrow contract for managing SOL escrow deposits in the marketplace.

## Prerequisites

- [Anchor CLI](https://www.anchor-lang.com/docs/installation) (installed via `make setup`)
- [Yarn](https://yarnpkg.com/getting-started/install)
- Rust toolchain 1.89.0 (specified in `rust-toolchain.toml`)
- [Solana CLI](https://solana.com/docs/intro/installation)
- [Google Cloud CLI](https://cloud.google.com/sdk/docs/install) (for secrets management)

## Development

### Initial Setup

```bash
gcloud auth login     # Authenticate with GCloud
make setup            # Installs Anchor, sets up git hooks
make sync-secrets     # Syncs secrets from GCloud to .env
```

### Build & Test

```bash
make build            # Builds all Anchor programs
make test             # Runs all tests (doc tests + Anchor tests)
```

### Code Quality

```bash
make fmt              # Check Rust formatting
make clippy           # Run Clippy linter
yarn lint             # Check TypeScript formatting
```

## Programs

| Program | Address | Description |
|---------|---------|-------------|
| `escrow-contract` | `FMAiZQbHWMKtXQfvYfMzswQH5AmBggPFXYhSFnZTSqUS` | Manages SOL escrow deposits for the marketplace |
