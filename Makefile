.PHONY: build test check install

build:
	cliamp plugins build .

test:
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked

check: test build
	cliamp plugins check hack-the-gibson.wasm
	cliamp plugins test hack-the-gibson.wasm

install: check
	cliamp plugins install ./hack-the-gibson.wasm
