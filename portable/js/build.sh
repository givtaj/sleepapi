#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo build --manifest-path Cargo.toml --locked --target-dir target --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir js/pkg target/wasm32-unknown-unknown/release/sleepapi_sim.wasm
