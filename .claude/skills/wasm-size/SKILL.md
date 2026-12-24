---
name: wasm-size
description: Build the wasm artifact and report its size against the 15 MiB Phase 1 budget.
allowed-tools: Bash
user-invocable: true
---

Build the release wasm artifact and report size. Use this when a heavy crate
gets added to verify the budget hasn't been blown.

```bash
set -e
export PATH="/home/linuxbrew/.linuxbrew/bin:$HOME/.cargo/bin:$PATH"

wasm-pack build --target web --release crates/engine-wasm 2>&1 | grep -vE "rust-lld: warning|Compiling|Checking" | tail -4

node tools/lib/wasm-size.mjs crates/engine-wasm/pkg/engine_wasm_bg.wasm
```

Who takes the room (by crate, by generic function, the largest functions; the
release build again, with its names):

```bash
node tools/lib/wasm-size.mjs --build --top 40
node tools/lib/wasm-size.mjs target/wasm-size/engine_wasm_bg.wasm --crate engine
```

Phase 1 trajectory (informational):

| Milestone | KiB | % of budget |
| --- | --- | --- |
| Week 4 — bridge only | 93 | 0.6 |
| Week 6 — + swash + read-fonts | 687 | 4.5 |
| Week 9 — + rustybuzz + ttf-parser | 1185 | 7.7 |
| Week 14 — + icu_segmenter + unicode-bidi | 1607 | 10.5 |
| Week 24 — + engine + zip + xml | 1862 | 12.1 |
| 2026-12-24, before the size work | 14899 | 97.0 |
| 2026-12-24, after it | 10314 | 67.1 |
