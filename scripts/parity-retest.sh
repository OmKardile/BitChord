#!/usr/bin/env bash
# Rebuild + rerun the native-rs parity harness from a cold sandbox.
# Pattern proven in the original session (commit e8be3f1..9a1ad1a era).
set -euo pipefail
export RUSTUP_HOME=/home/z/my-project/bitchord/.tools/rustup
export CARGO_HOME=/home/z/my-project/bitchord/.tools/cargo
export PATH="/home/z/my-project/bitchord/.tools/cargo/bin:$PATH"
cd /home/z/my-project/bitchord/native-rs

echo "== 1. host cdylibs (debug, for dlopen) =="
cargo build 2>&1 | tail -2

echo "== 2. compile parity harness with the original C++ =="
# Original C++ sources (unmodified, in-tree) + harness
g++ -std=c++17 -O2 -Iparity -Iparity/jni \
    parity/parity.cpp \
    ../app/src/main/cpp/dsd/dsd_decimator.cpp \
    ../app/src/main/cpp/dsd/dst/decoder.c \
    ../app/src/main/cpp/dsd/dst/jni.cpp \
    -o parity/run_harness -ldl 2>&1 | head -20 || true
ls -la parity/run_harness 2>/dev/null || { echo "harness compile failed"; exit 1; }
echo "== 3. run =="
./parity/run_harness
