#!/usr/bin/env bash
# 전체 빌드: 증명 서버, 브라우저 검증기(WASM), 화면, 결제대행사와 은행 서버
set -euo pipefail
cd "$(dirname "$0")/.."
command -v wasm-bindgen >/dev/null || { echo "wasm-bindgen이 필요함: cargo install wasm-bindgen-cli --version 0.2.130"; exit 1; }
cargo build --release -p settle-prover
RUSTFLAGS="" cargo build --release -p settle-wasm --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir web/src/wasm target/wasm32-unknown-unknown/release/settle_wasm.wasm
(cd web && npm ci --silent && npm run build)
(cd server && mvn -q -DskipTests package)
