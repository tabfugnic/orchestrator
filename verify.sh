#!/usr/bin/env bash
set -euo pipefail

case "${1-}" in
  --local) ;;
  --review)
    base=$(git rev-parse --verify "${2:?missing trusted base}^{commit}")
    protected=(
      verify.sh README.md .github .cargo .gitattributes
      ':(glob)**/AGENTS.md' ':(glob)**/clippy.toml' ':(glob)**/.clippy.toml'
      Cargo.toml Cargo.lock build.rs rust-toolchain rust-toolchain.toml
      ':(glob)**/rustfmt.toml' ':(glob)**/.rustfmt.toml' tests
    )
    # Require a fresh checkout so untracked configuration cannot affect Cargo.
    dirty=$(git status --porcelain --ignored --untracked-files=all)
    if [[ -n "$dirty" ]]; then
      echo 'Review requires a clean checkout without ignored files.' >&2
      exit 1
    fi
    if ! git diff --exit-code --name-status --no-renames "$base" HEAD -- "${protected[@]}"; then
      echo 'Cannot verify protected files unchanged. Human review required.' >&2
      exit 1
    fi
    ;;
  *) echo 'Usage: bash verify.sh --local | --review BASE_COMMIT' >&2; exit 2 ;;
esac

cargo fmt --all -- --check
cargo build --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
