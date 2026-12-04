# sculpta

A headless, deterministic sculpting engine in Rust. A short script of bones, soft shapes and sculpt strokes becomes clean, watertight, **rigged** meshes. It's built for LLM agents and steered by people who review the model. It's a sibling of [forma](https://github.com/wrong-nebula/forma): forma does hard-surface CAD, sculpta does living things.

![horse](docs/horse.png)

![horse poses](docs/horse-poses.png)

```sculpta
units("m")
torso = chain([(-0.74, 0, 1.24, 0.25), (0.0, 0, 1.13, 0.32), (0.62, 0, 1.20, 0.23)], name="torso", k=0.1)
fleg  = chain([(0.50, 0.15, 1.08, 0.12), (0.50, 0.16, 0.52, 0.056), (0.51, 0.16, 0.17, 0.05)], name="fleg_l", parent="torso_2")
body  = blend(0.07, torso, fleg)
  | inflate(at=(0.56, 0.20, 1.24), r=0.16, amt=0.02)     # shoulder muscle
  | fold(y)                                              # build one side, get both
  | mat("coat", color=(0.42, 0.25, 0.13))
pose("step", fleg_1_l=(0, -20, 0))
```

## How it works
- **Clay.** Every shape is a signed distance field. `blend(k, ...)` melts shapes together with a fillet of size `k`, so there are no seams.
- **Skeleton first.** `chain(...)` lays round cones through joints with radii and makes one bone per segment. `fold(y)` / `mirror(y)` copy them to the other side with `_l`/`_r` names.
- **Sculpt strokes.** `inflate`, `deflate`, `crease`, `ridge`, `flatten`, `pinch`, `grab` and `smooth` are ordinary, replayable lines in the script. Each is anchored at a point or along a curve, which is exactly what a reviewer's pin gives.
- **Always a valid solid.** Meshing is marching tetrahedra on a Kuhn split, so closed fields always give closed, manifold, consistently wound meshes. That's checked in strict mode and by a fuzz test. QEM decimation keeps the meshes that way.
- **Rig included.** Bones from chains, automatic weights (scaled by each bone's flesh radius), weights copied from the body onto hair and accessories, rigid `attach` for eyes and hooves, and test `pose`s rendered side by side. Exports a skinned `.glb` that passes the Khronos validator.

## Use
```sh
cargo build --release
./target/release/sculpta spec                      # language reference
./target/release/sculpta eval examples/horse.sculpta --render horse.png --poses poses.png --out horse.glb
```

In the browser: `crates/sculpta-wasm` builds a 360 KB `sculpta.wasm` with a plain C ABI, plus `js/sculpta.mjs` (`loadSculpta`, `eval`, `glb`, `render`, `poses`).

## Use from Claude
`crates/sculpta-mcp` is a stdio [MCP](https://modelcontextprotocol.io) server with three tools: `sculpta_spec` (the language reference), `sculpta_eval` (stats plus the 4-view render, and optionally the pose render, as images) and `sculpta_export` (writes `.glb`/`.obj`/`.stl` to a path).

```sh
cargo install --git https://github.com/klmz/sculpta sculpta-mcp
claude mcp add sculpta -- sculpta-mcp
```

Other MCP clients: run the `sculpta-mcp` binary with no arguments over stdio. The Claude skill in [`skills/sculpta/SKILL.md`](skills/sculpta/SKILL.md) teaches the modelling loop (scope, write the whole script, eval, look at the render, fix, hand over); copy it to `~/.claude/skills/sculpta/` or add it to your skills.

## Status
v0. See [PLAN.md](PLAN.md) for the roadmap and [SPEC.md](SPEC.md) for the language. Licensed MIT OR Apache-2.0.
