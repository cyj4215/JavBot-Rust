.PHONY: build check test fmt clippy run healthcheck

build:
	cargo build --workspace

check:
	cargo check --workspace --all-targets

test:
	cargo test --workspace

fmt:
	cargo fmt --all

clippy:
	cargo clippy --workspace --all-targets -- -D warnings

run:
	cargo run -- serve

healthcheck:
	cargo run -- healthcheck
