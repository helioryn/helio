# Helio development tasks. Generated vaults live under bench/ and are not committed.

CARGO ?= cargo
BENCH := $(CARGO) run --release -p helio-bench --
VAULTS := bench/vaults
OUT := bench/out

.PHONY: all test fmt lint check gen-1k gen-10k gen-50k bench gate clean-vaults

all: test

test:
	$(CARGO) test --workspace

fmt:
	$(CARGO) fmt --all

lint:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

check: fmt lint test

$(VAULTS):
	mkdir -p $(VAULTS)

gen-1k: | $(VAULTS)
	$(BENCH) gen --out $(VAULTS)/1k --notes 1000 --seed 42 --force

gen-10k: | $(VAULTS)
	$(BENCH) gen --out $(VAULTS)/10k --notes 10000 --seed 42 --force

gen-50k: | $(VAULTS)
	$(BENCH) gen --out $(VAULTS)/50k --notes 50000 --seed 42 --force

# Full report for the 50k vault. Requires `make gen-50k`.
bench:
	mkdir -p $(OUT)
	$(BENCH) suite --vault $(VAULTS)/50k --repeat 5 --json $(OUT)/50k-suite.json

# The strategy gate. Exits non-zero if a threshold is missed.
gate:
	mkdir -p $(OUT)
	$(BENCH) gate --vault $(VAULTS)/50k --repeat 3 --json $(OUT)/50k-gate.json

# Generated fixtures are large; remove them when you need the disk back.
clean-vaults:
	rm -rf $(VAULTS) $(OUT)
