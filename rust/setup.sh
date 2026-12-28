#!/usr/bin/env bash
# Installs Rust from conda-forge. Use: source setup.sh   (Linux x86_64)
# On a machine that already has rustup/cargo this is unnecessary.
if [ ! -x "$HOME/rust-env/bin/cargo" ]; then
  curl -sSL https://conda.anaconda.org/conda-forge/linux-64/micromamba-2.3.2-0.tar.bz2 -o /tmp/mm.tar.bz2 &&
  mkdir -p /tmp/mm && tar -xjf /tmp/mm.tar.bz2 -C /tmp/mm bin/micromamba &&
  /tmp/mm/bin/micromamba create -y -r "$HOME/mm-root" -p "$HOME/rust-env" -c conda-forge rust gcc_linux-64
fi
export PATH="$HOME/rust-env/bin:$PATH"
# Point Cargo's linker and the cc crate at the conda gcc when there is no system compiler.
_caius_gcc="$HOME/rust-env/bin/x86_64-conda-linux-gnu-gcc"
if [ -x "$_caius_gcc" ] && ! command -v cc >/dev/null 2>&1; then
  export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$_caius_gcc"
  export CC="$_caius_gcc"
  export AR="$HOME/rust-env/bin/x86_64-conda-linux-gnu-ar"
fi
unset _caius_gcc
