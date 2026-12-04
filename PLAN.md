# sculpta — plan

A headless, deterministic sculpting engine in Rust: a short script (bones, soft shapes, sculpt strokes) becomes a clean, watertight, **rigged** mesh. Built so an LLM can sculpt organic models and people can steer them by pinning comments. A sibling of forma, not a fork: forma does hard-surface CAD, sculpta does living things.

## Status (v0, engine-v0 branch)
Done: M0, M1, M2, most of M3 and M4. Clay primitives and chains, smooth blend/carve/keep, mirror (union) and fold (one-sided), all strokes, marching tetrahedra (always manifold, fuzz-tested), QEM decimation, strict validation, automatic + transferred + rigid weights, poses, skinned glb (passes the Khronos validator), obj/stl, CPU renderer with reference overlay and silhouette score, CLI, C-ABI WASM build (358 KB) with JS loader, CI.

Differences from the original plan:
- Fewer crates: `sculpta` holds core, language, mesh, rig, io and render as modules; plus `sculpta-cli` and `sculpta-wasm`. Split later if a module grows a reason to stand alone.
- WASM uses a plain C ABI and a 60-line JS loader instead of wasm-bindgen (no dependency, smaller).
- `mirror` is a union with the reflection (what people expect); `fold` is the fast keep-the-+side version for creatures.
- Mesher is marching tetrahedra, not marching cubes: no ambiguous cases, so manifold by construction.
- Weights: bone heat (surface diffusion from the closest visible bone, patch-level CG + Gauss-Seidel, ~0.3 s for the horse) for parts that carry bones, radius-scaled distance as `rig(weights="distance")`, nearest-point transfer for everything else. `quadruped()` skeleton template.

Open next: speed (horse: ~2 s native, ~3.7 s WASM; decimation and projection dominate), heat weights, MCP server, Forma Review integration, quad remesh, skeleton templates.

Decisions taken while Joost was offline (easy to reverse): MIT OR Apache-2.0, own pipe grammar in the style of forma-pipe, Z-up scripts with Y-up glb, file extension `.sculpta`.

## Goals
- Organic shapes that read as sculpted, not assembled: no seams, no boolean creases.
- Ready to rig by construction: the skeleton the body is built on is exported as the armature, with skin weights.
- Same agent ergonomics as forma: tiny token-cheap spec, script in, mesh + 4-view PNG + stats out, strict validity checks, a CLI, WASM, and MCP.
- Fast and small: native horse in < 1 s, browser (WASM) in < 3 s, WASM < 1.5 MB.
- Deterministic: same script, same mesh, bit for bit, on native and WASM.

## Non-goals (for now)
- Interactive brush sculpting with a mouse (the review app can add that later on top of the same strokes).
- Hard-surface CAD (use forma), textures/UV painting, simulation, hair cards.

## Core idea: two layers, both in the script

**1. Field layer (base form).** The model is a signed distance field built from soft primitives that blend like clay:
- Primitives: `sphere`, `ellipsoid`, `capsule(a, b, r0, r1)` (round cone), `rbox`, `torus`, `blob` (ellipsoid with squash/taper).
- `chain([(x,y,z,r), ...])`: a run of round cones through joints with radii. Creates named bones as a side effect. This is the backbone of a creature: spine, neck, legs, tail.
- Blending: `blend(k, a, b, ...)` (smooth union), `carve(k, a, b)` (smooth subtract), `keep(k, a, b)` (smooth intersect). `k` is the fillet size in model units.
- Domain ops: `mirror(y)` (symmetric creatures for free), `bend`, `twist`, `taper`, `move/rot/scale`.

**2. Stroke layer (sculpting).** Ordered, replayable brush strokes applied to the field, each anchored at a point or along a curve, with a radius and falloff:
- `inflate(at, r, amt)` / `deflate`: push the surface out or in along its normal (muscle, fat, hollows).
- `crease(path, r, depth)`: sharp groove along a curve (lips, nostrils, eyelids, muscle separations).
- `ridge(path, r, height)`: the opposite (crest of the neck, spine of the shin).
- `flatten(at, r, normal)`: plane the surface (forehead, flat of the cannon bone).
- `pinch(path, r, amt)`: tighten around a curve.
- `grab(at, r, delta)`: move a region, like dragging clay.
- `smooth(at, r, amt)`: done on the mesh after meshing (not a pure field op).
- `mirror` applies to strokes too, so one stroke sculpts both sides.

Every stroke takes `at=` / `dir=` in model coordinates, which is exactly what a Forma Review pin gives: "#3 more muscle here" becomes `inflate(at=pin3, r=0.08, amt=0.01)`.

## Pipeline
1. **Parse** the script into a node graph (scalars, `def` macros, comprehensions, `bezier`/`nurbs` paths, like forma-pipe).
2. **Bound**: every node gets a bounding box (primitives grown by blend `k` and stroke radius) and goes into a BVH, so evaluating a point only touches nearby nodes.
3. **Evaluate** on a sparse octree: subdivide only cells the surface can pass through (bounds + Lipschitz check), down to the target voxel size.
4. **Mesh** with marching cubes using consistent ambiguity resolution, so closed fields always give manifold, watertight meshes (the remesh trouble forma had this evening must be impossible by design). Snap vertices onto the surface with a few Newton steps along the gradient.
5. **Clean**: weld, Taubin smoothing (keeps volume), mesh-space `smooth` strokes, QEM decimation to a target triangle count, normals.
6. **Rig**: bones from `chain`s plus explicit `bone(...)`; skin weights by bone heat (Laplacian diffusion on the mesh), max 4 per vertex, normalised.
7. **Validate** (strict mode fails the eval): watertight, manifold, 1 component per part, no self-intersections, no degenerate faces, thin features above 2× voxel size, weights sum to 1 and every vertex is weighted.
8. **Output**: `.glb` (skinned, glTF Y-up), `.obj`/`.stl`, 4-view PNG from a CPU rasteriser (no GPU, like forma), optional **pose renders** (`pose("walk")` or per-bone rotations) to prove it deforms well, and stats.

## Separate parts
Like forma: every named top-level field is its own part (`body`, `eye_l`, `hoof_fl`, `mane`). Each is meshed separately and can be parented to a bone (`attach(hoof_fl, "cannon_fl")`) instead of skinned.

## References and scoring
- `reference("side", "horse_side.png", height=1.6, offset=(...))` draws a reference image behind the matching view in renders.
- With a reference set, eval reports a **silhouette score** (IoU of the model outline against the reference outline per view). Gives the agent a number to climb, not just a vibe.

## Language sketch
Pipe syntax that feels like forma-pipe, but its own grammar (no shared code).

```sculpta
units("m")
spine = chain([(-0.85,0,1.32,0.20), (-0.45,0,1.28,0.30), (0.05,0,1.18,0.33), (0.45,0,1.30,0.26)], name="spine")
neck  = chain([(0.45,0,1.30,0.24), (0.70,0,1.62,0.16), (0.95,0,1.92,0.11)], name="neck", parent="spine")
head  = blob((1.12,0,1.75), size=(0.32,0.12,0.14), rot=(0,-50,0), taper=0.5)
fleg  = chain([(0.50,0.16,1.05,0.12), (0.50,0.16,0.50,0.06), (0.51,0.16,0.15,0.055), (0.55,0.16,0.05,0.05)], name="fleg_l", parent="spine")
hleg  = chain([(-0.55,0.15,1.10,0.18), (-0.66,0.15,0.62,0.08), (-0.62,0.15,0.15,0.055), (-0.59,0.15,0.05,0.05)], name="hleg_l", parent="spine")

body = blend(0.08, spine, neck, head, fleg | mirror(y), hleg | mirror(y))
  | inflate(at=(-0.6,0.22,1.2), r=0.18, amt=0.03) | mirror(y)      # hindquarter mass
  | crease(path=bezier([(1.30,0.06,1.48), (1.33,0.07,1.42)]), r=0.012, depth=0.01) | mirror(y)  # nostril
  | mesh(voxel=0.008, tris=20000)
  | rig(weights="heat")
  | mat("coat", color=(0.42,0.25,0.13), roughness=0.7)
```

## Repo layout (Cargo workspace)
| Crate | Does |
|---|---|
| `sculpta-core` | math, SDF nodes, bounds, BVH, evaluation, gradients |
| `sculpta-lang` | lexer/parser, interpreter, macros, comprehensions, curves |
| `sculpta-mesh` | sparse octree, marching cubes, projection, cleanup, decimation, validation |
| `sculpta-rig` | bones, heat weights, poses |
| `sculpta-io` | glb (with skin), obj, stl |
| `sculpta-render` | CPU rasteriser, quad view, pose renders, reference overlay, silhouette score |
| `sculpta-cli` | `sculpta eval --strict --scene --render p.png --out m.glb file.sculpta`, `sculpta spec` |
| `sculpta-wasm` | wasm-bindgen API + npm package |
| `sculpta-mcp` | stdio MCP server: eval, inspect, export |

Dependencies kept small: `glam` (math), `rayon` behind a feature (native only), a hand-written parser, no heavy mesh libraries. Single-threaded WASM first.

## Where it runs
- **CLI/native** for agents with a shell.
- **Browser (WASM in a worker)** in the review app, because hyad's server CPU limit already chokes on forma. The server only parses and does a coarse check (big voxels), the browser builds the full mesh.
- **MCP** for agents without a shell.

## Review app
Extend Forma Review instead of building a second one: each model gets an `engine` (`forma` | `sculpta`), the viewer loads the matching WASM, publish runs the coarse server check. Pins already give point + normal, which map straight onto stroke anchors. Add a toggle for pose renders and the reference overlay.

## Milestones
- **M0 — repo**: workspace, CI (fmt, clippy, tests, WASM build + size budget), golden-file test harness (script → mesh hash + PNG), license, README, SPEC.md stub.
- **M1 — clay**: primitives, `blend/carve/keep`, `mirror`, dense-grid marching cubes, glb/obj export, CPU quad render, CLI. Demo: a smooth blob creature, watertight every time.
- **M2 — language + chains**: scalars, `def`, comprehensions, `bezier`, `chain` with radii, transforms, materials (vertex colours), multiple parts. Demo: rebuild tonight's horse and compare side by side.
- **M3 — sculpting**: strokes (inflate, deflate, crease, ridge, flatten, pinch, grab, mesh smooth), mirrored strokes, sparse octree + BVH for speed, decimation, strict validation, lint. Demo: horse with muscle, nostrils, eyes, a real head.
- **M4 — rigging**: bones from chains, `bone`/`attach`, heat weights, skinned glb, pose renders, Blender import test in CI (headless). Demo: horse in 3–4 walk poses without candy-wrapper joints.
- **M5 — ship**: WASM + npm, MCP server, Forma Review integration, a sculpta Claude skill (same shape as the forma skill).
- **M6 — polish**: reference overlay + silhouette score, skeleton templates (quadruped, biped, bird), quad remesh (field-aligned, the hard one), detail strokes at finer voxel sizes.

## Performance budget (horse, ~2.3 m long)
| Step | Native | WASM |
|---|---|---|
| Parse + bounds | < 5 ms | < 10 ms |
| Field eval + mesh at 8 mm | < 400 ms | < 1.5 s |
| Clean + decimate to 20k tris | < 150 ms | < 600 ms |
| Heat weights | < 300 ms | < 1 s |

## Risks
- **Sculpting blind from numbers.** Mitigation: skeleton templates, reference overlay, silhouette score, pin-anchored strokes from reviewers.
- **Field evaluation cost** grows with many strokes. Mitigation: BVH so each point touches few nodes, sparse octree, caching unchanged subtrees between versions.
- **Smooth-min distorts distances**, which hurts octree pruning and stroke falloff. Mitigation: conservative bounds and a final Newton projection.
- **Quad remesh** is research-grade. Until M6: clean triangles plus Blender's quad remesher.

## Decisions needed from Joost
1. **License.** forma is GPL-3.0. sculpta is written from scratch (no forma code), so it's open: MIT/Apache-2.0 (permissive) or GPL (like forma)?
2. **Syntax.** Recommended: forma-pipe feel, own grammar. Alternative: strictly forma-compatible superset.
3. **Axes.** Recommended: Z-up in the script like forma, converted to Y-up in glb.
4. **Names.** crate `sculpta`, npm `sculpta-3d`, file extension `.sculpta` (to check availability).
