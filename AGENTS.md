# Working on sculpta

- Rust workspace: `crates/sculpta` (engine + language), `crates/sculpta-cli` (`sculpta` binary), `crates/sculpta-mcp` (`sculpta-mcp` stdio MCP server, own tiny JSON in `json.rs`), `crates/sculpta-wasm` (C-ABI WebAssembly build + `js/sculpta.mjs` loader). The Claude skill is `skills/sculpta/SKILL.md`; keep it in step with `SPEC.md`.
- Build and check: `cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test --release`.
- Try a model: `cargo run --release -p sculpta-cli -- eval examples/horse.sculpta --render out.png --poses poses.png --out out.glb`.
- The language reference is `SPEC.md` (also `sculpta spec`); keep it short and update it with every language change.
- Design rules:
  - Every mesh must be closed, manifold and consistently wound. The mesher is marching tetrahedra on a Kuhn split for that reason; do not swap it for surface nets or plain marching cubes.
  - Field evaluation takes a limit `lim`; anything that can be skipped beyond `lim` must be. Keep node bounds conservative.
  - No new dependencies without a good reason (today: `miniz_oxide` only). The engine must keep building for `wasm32-unknown-unknown`.
  - Same script, same mesh: no hash-map iteration order, randomness or threads in anything that affects output.
- Tests: unit tests next to the code, integration tests in `crates/sculpta/tests/engine.rs` (language, a fuzz test that every random clay scene meshes to a closed manifold, every example builds strictly, glb skin checks).
