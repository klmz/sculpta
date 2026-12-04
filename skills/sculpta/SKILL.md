---
name: sculpta
description: Sculpt organic, rig-ready 3D models (creatures, characters, animals, plants, soft props) as sculpta scripts: bone chains, blended clay shapes and sculpt strokes that become watertight, skinned meshes (.glb). Use for any living or soft 3D model; use forma instead for hard-surface CAD parts.
---

# sculpta: organic, rigged 3D models from a script

sculpta (github.com/klmz/sculpta) is a headless sculpting engine. A short script of bone chains, soft shapes that blend like clay, and sculpt strokes becomes closed, manifold meshes with a skeleton and skin weights. You write the script, run it, look at the render, fix, repeat.

## 1. Setup (silently, once per chat)

- **MCP tools present** (`sculpta_spec`, `sculpta_eval`, `sculpta_export`)? Use them; that is the whole setup.
- **Shell, no tools:** use the CLI. If `sculpta --version` fails, install it once with `cargo install --git https://github.com/klmz/sculpta sculpta-cli` (needs Rust). The MCP server installs the same way (`... sculpta-mcp`) and is registered with `claude mcp add sculpta -- sculpta-mcp`.
- Read the language reference once per chat: `sculpta_spec`, or `sculpta spec`. It is short; this skill only adds the workflow and habits.

## 2. The loop

1. **Scope.** Ask only what you can't sensibly assume: what it is, rough size, style (realistic, cartoon, low detail), whether it must be animated. Otherwise assume and say so.
2. **Write the whole script.** Every version is complete, never a diff. Comment each section.
3. **Eval.** `sculpta_eval {source, coarse: 2}` while blocking out (fast), full resolution once the forms are right. CLI: `sculpta eval model.sculpta --coarse 2 --render out.png` (add `--poses poses.png`, `--out model.glb`).
4. **Look at the render** (side, front, top, iso) before changing anything. Check the stats: every part `watertight`, `pieces=1`, sizes in the bbox match the intent, no `WARN:` lines you can't explain.
5. **Fix** the biggest problem first: proportions and silhouette, then masses, then strokes. Re-eval after each round.
6. **Check the rig:** add one or two `pose(...)` lines and eval with `poses: true` (`--poses`). Joints should bend without collapsing or tearing off flesh. Only then call it rig-ready.
7. **Hand over:** `sculpta_export {source, format: "glb", path}` (or `--out model.glb`), give the path, a one-line summary of the model and the skeleton, and the assumptions you made.

A script error comes back with its line number (`line 7: ...`): fix that line and re-run. Strict mode (default) also fails if a part is not a closed solid; read the message rather than turning strict off.

## 3. Frame

Z up, ground at z = 0, the model looks toward **+X**, its left is **+Y**. Default unit metres; `units("cm")` only changes export scale. Design at real size: a horse is ~2.3 m long, a cat ~0.45 m.

## 4. Modelling habits

- **Skeleton first.** Lay the spine, neck, head, legs and tail as `chain([(x,y,z,r), ...], name=..., parent=...)` with honest radii (the radius is the flesh thickness at that joint). Every named chain segment becomes a bone (`leg_1_l`, `leg_2_l`, ...), so the shape you build on is the rig you export. Give legs a slight bend at knee and hock; perfectly straight chains pose badly.
- **Masses as ellipsoids.** Add bone-less `ellipsoid(...)` / `blob(...)` for rump, chest, belly, thigh, jowl, cheeks. If your version has `loft`, use it for long tapering masses with changing cross-sections.
- **One blend.** `blend(k, ...)` everything that is one body of flesh; `k` about 5-10% of the body width. Use smaller `k` for small features (ears, lips).
- **Strokes for detail, after the masses are right:** `inflate`/`deflate` for muscle and hollows, `crease`/`ridge` along a `smooth_path`/`bezier` for lips, nostrils, eyelids, muscle lines, crests, `flatten` for cheeks and planes, `grab` to move clay, `smooth` to soften. Strokes smaller than ~2 voxels vanish: raise `resolution(...)` or use `mesh(voxel=...)` on that part.
- **Creatures: build one side, then `| fold(y)`.** Put the left legs, ears and strokes on +Y and fold; chains, strokes and bones appear on both sides with `_l`/`_r` names. Anything on the -Y side before the fold is ignored. Use `mirror(y)` only when both sides already exist and should merge.
- **Separate parts for separate things.** Eyes, teeth, claws, hooves, hair, armour: each its own named part (`eye_l = ...`), rigid ones with `| attach("head_1")`. A part made of disconnected pieces gets a warning; blend it or split it.
- **Colour every part** with `mat("name", color=(r,g,b), roughness=)`, so renders and reviewers can tell parts apart.
- **Helpers** start with `_` (`_leg = ...`) and macros (`def hoof(x, y, bone) = ...`) keep repeated features consistent.
- **Speed:** block out with `coarse: 2`; keep `resolution` around body size / 200-250 for the final; many tiny strokes cost time.

## 5. Reviewer pins

Pins from a review app give a part name, a 3D point and a surface normal in this same frame (Z up, +X front). Feed them straight into strokes:

| Comment at pin P with normal N | Stroke |
|---|---|
| "more muscle / fuller here" | `inflate(at=P, r=..., amt=...)` |
| "hollow / sunken here" | `deflate(at=P, r=..., amt=...)` |
| "flatter here" | `flatten(at=P, r=..., normal=N)` |
| "pull this out / push in" | `grab(at=P, r=..., delta=N * d)` (or `-d`) |
| "a groove / line here" | `crease(path=line(P, Q), r=..., depth=...)` |
| "softer here" | `smooth(at=P, r=...)` |

Pick `r` from the size of the feature in the comment (or a tenth of the part's bbox), and a clear step for `amt`. On a folded creature, pins on the -Y side: flip y and place the stroke before `fold(y)`. Map every pin to a change in your note: "#1 shoulder inflate r 0.12 · #2 cheek flattened".

## 6. Example

```sculpta
# Little lizard, 1 m long, looking toward +X. Built on +y, folded.
units("m")
spine = chain([(-0.30,0,0.45,0.13), (0.00,0,0.42,0.16), (0.25,0,0.47,0.12)], name="spine", k=0.06)
neck  = chain([(0.25,0,0.47,0.09), (0.38,0,0.62,0.06), (0.45,0,0.70,0.055)], name="neck", parent="spine_2")
head  = chain([(0.45,0,0.70,0.07), (0.60,0,0.68,0.045)], name="head", parent="neck_2")
tail  = chain([(-0.30,0,0.45,0.10), (-0.60,0,0.35,0.06), (-0.90,0,0.30,0.02)], name="tail", parent="spine_1")
leg   = chain([(0.15,0.10,0.40,0.07), (0.17,0.13,0.22,0.04), (0.15,0.13,0.04,0.035)], name="fleg_l", parent="spine_2")
hleg  = chain([(-0.22,0.10,0.42,0.09), (-0.16,0.13,0.22,0.045), (-0.22,0.13,0.04,0.035)], name="hleg_l", parent="spine_1")
belly = ellipsoid(0.22, 0.14, 0.12, at=(0.0,0,0.36))
body = blend(0.05, spine, neck, head, tail, leg, hleg, belly)
  | ridge(path=smooth_path([(-0.6,0,0.42), (0.0,0,0.59), (0.4,0,0.67)]), r=0.03, height=0.02)
  | deflate(at=(0.52,0.05,0.73), r=0.025, amt=0.01)                 # eye socket
  | fold(y)
  | mat("scales", color=(0.25,0.5,0.3), roughness=0.6)
eye_l = sphere(0.018, at=(0.525,0.045,0.73)) | mat("eye", color=(0.9,0.7,0.1)) | attach("head")
eye_r = sphere(0.018, at=(0.525,-0.045,0.73)) | mat("eye", color=(0.9,0.7,0.1)) | attach("head")
pose("step", fleg_1_l=(0,-25,0), hleg_1_r=(0,20,0), tail_1=(0,0,20))
```

## 7. Output to people

- Show the render (and the pose render when the rig matters) and say what changed in one or two lines. Don't paste the script unless asked.
- Exports: `.glb` for animation and game engines (skinned, Y-up, bones included), `.obj`/`.stl` for static use and printing.
