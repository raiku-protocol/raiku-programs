# Raiku Programs

This repo contains all Raiku smart-contracts.

## Development

### Prerequisites

```
    export RAIKU_MINT_KEYPAIR='<keypair from 1PASS>'
```

It requires [yarn](https://yarnpkg.com/getting-started/install) and [anchor](https://www.anchor-lang.com/docs/installation).
Anchor should be automatically installed when running `make setup`.

On the first pull make sure to run:
```
    make setup
```
On subsequent pulls:
```
    make build
    make test
```

