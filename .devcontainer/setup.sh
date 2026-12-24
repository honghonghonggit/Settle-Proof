#!/usr/bin/env bash
set -euo pipefail
sudo apt-get update -q
sudo apt-get install -yq postgresql build-essential
sudo service postgresql start
sudo -u postgres psql -qc "create role settle login password 'settle' createdb"
for d in settle_pg settle_bank settle_pg_test settle_bank_test; do sudo -u postgres createdb -O settle "$d"; done
cargo install wasm-bindgen-cli --version 0.2.130 --locked
bash scripts/build.sh
