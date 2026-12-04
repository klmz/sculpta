# sculpta script

Soft clay, not CAD. Shapes are signed distance fields that blend; the mesh is made at the end and is always a closed, manifold solid. Chains carry bones, so models come out rigged.

## Frame and units
Z up, +X is the model's front (a creature looks toward +X), +Y its left. Ground at z = 0. Default unit metres (`units("mm")` etc. only changes export scale). glb export converts to Y-up.

## Syntax
```
name = expr                 # a named shape not used to build another shape becomes a part
_name = expr                # leading _ : never a part
def f(a, b=1) = expr        # macro
shape | op(args)            # pipe: shape becomes op's first argument; a line may start with |
[e for i in range(n) if c]  # comprehension      if c then a else b      # conditional
(x, y, z) + (1, 0, 0)       # tuples are vectors: + - * / work element-wise (or with a number)
# comment
```
Math: `sin cos tan asin acos atan atan2 sqrt abs exp log floor ceil round sign pow min max clamp lerp radians degrees pi`. Lists: `range len sum concat reverse dot cross length normalize`.

## Curves (lists of points, for strokes and chains)
`bezier(points, segs=24)` · `smooth_path(points, segs=8)` (through the points) · `line(a, b, segs=8)` · `arc(center, r, start=0, end=180, axis=y, segs=24)`

## Primitives
`rot=` is in degrees, applied X then Y then Z.
- `sphere(r, at=(0,0,0))`
- `ellipsoid(rx, ry, rz, at=, rot=)` · `blob(at, size=(rx,ry,rz), rot=)` (same thing)
- `capsule(a, b, r0, r1=r0)`: round cone between two points
- `box(sx, sy, sz, r=0, at=, rot=)`: rounded box · `torus(R, r, at=, rot=)`
- `loft(path, [(t, w, h, n=2, dz=0), ...], up=(0,0,1), cap=1)`: sections swept along a path (heads, muzzles, beaks, hooves, torsos). Each section sits at path fraction `t` (0 = first point, 1 = last, by length) with half-width `w` (sideways), half-height `h` (toward `up`), exponent `n` (2 = ellipse, 3-4 = soft box, 8+ = box) and `dz`, a shift along `up` (a jaw hanging below the skull line; keep `|dz| < h`). Sections blend smoothly in between. The frame follows the path without twisting, starting from `up`. Ends get a rounded cap `cap * min(w, h)` deep, past the end points.
- `chain([(x,y,z,r), ...], name="leg_l", parent="spine", k=0)`: round cones through joints with radii. With a `name`, every segment becomes a bone (`leg_1_l`, `leg_2_l`, ...; a single segment keeps the bare name).

## Combining
- `blend(k, a, b, ...)`: smooth union; `k` is the fillet size in model units (0 = hard). Lists of shapes are fine.
- `a | add(b, k=0)` · `a | carve(b, k=0)` (subtract) · `a | keep(b, k=0)` (intersect)
- `mirror(axis)`: union with the reflection across x=0 / y=0 / z=0.
- `fold(axis)`: copy the + side onto the - side (the - side is ignored); half the cost of mirror. Build a creature on +y, then `| fold(y)`: legs, strokes and bones appear on both sides.
- Bones off the plane get mirrored with swapped side suffixes (`_l`<->`_r`, `.L`<->`.R`).

## Transforms
`move(x, y, z)` · `rot(rx, ry, rz, about=(0,0,0))` · `scale(s, about=)` (uniform; use ellipsoids for squash) · `offset(d)` (grow/shrink)

## Sculpt strokes
Applied in order, in world coordinates where the stroke is written. `at` may be one point or a list (one stroke each). Optional `falloff="smooth"|"sharp"|"flat"`.
- `inflate(at, r, amt)` / `deflate(at, r, amt)`: push the surface out / in (muscle, fat, hollows)
- `crease(path, r, depth)` / `ridge(path, r, height)`: groove / ridge along a path (lips, nostrils, muscle lines, a crest). Sharp falloff by default.
- `flatten(at, r, normal, amt=1)`: plane the surface toward a plane through `at` facing `normal`
- `pinch(path, r, amt=0.5)`: pull the surface toward a path
- `grab(at, r, delta)`: move clay by `delta`
- `smooth(at, r, amt=1, iters=6)`: relax the mesh there (done after meshing)

Reviewer pins give a point and a surface normal in this same frame: feed them straight into `at=` and `normal=`.

## Look, meshing, rigging
- `mat(name, color=(r,g,b), metallic=0, roughness=0.5)`: material, also paints vertex colours. `color(r, g, b)` paints only; colours blend where shapes blend.
- `mesh(voxel=, smooth=2, tris=)`: per-part resolution, smoothing rounds, target triangles (default: a third of the raw count). `resolution(voxel)` sets the scene default (otherwise scene size / 250).
- `bone(name, head, tail, parent=, r=)`: extra bone without flesh.
- `attach(bone)`: the whole part follows one bone rigidly (eyes, hooves, armour plates).
- Weights: parts that carry bones get automatic weights, max 4 per vertex. Default `heat` (like Blender's automatic weights): each vertex is tied to its closest visible bone of that part (distance over flesh radius, the segment must stay inside the solid), and heat diffuses over the surface, so weights follow the skin and never jump across a gap (inner thighs, leg vs belly). `shape | rig(weights="distance")` (or `rig(weights="distance")` for the whole scene) uses the older distance-to-bone weights. Other parts copy weights from the nearest point of the biggest skinned part.
- `pose("walk", bone=(rx, ry, rz), ...)`: a test pose (degrees, about the bone's head); `--poses` renders rest + every pose.
- `reference(view, "file.png", height, center=0, ground=0, opacity=0.45)`: draw a picture behind a view (`side`, `front`, `back`, `top`); `height` model units span the image height, its bottom edge sits at `ground`. The CLI then reports a silhouette match per view.

## Templates
`quadruped(height=1.6, length=height, girth=0.19*height, neck=0.45*height, neck_angle=50, head=0.36*height, head_angle=-60, tail=0.45*height, tail_angle=-70, leg=0.03*height, width=girth/2, ears=0.08*height, k=girth/4)`: a rigged four-legged body, horse proportions by default. `height` is at the withers, `length` from chest to buttock, `girth` the barrel radius, `leg` the cannon radius, `width` half the distance between left and right legs, angles in degrees from horizontal (`tail_angle` measured backwards), `tail=0` / `ears=0` leave them out. Bones: `spine_1..3` (rear to front), `neck_1..2`, `head`, `ear_l`, `tail_1..3`; front `scapula_l upperarm_l forearm_l fcannon_l fpastern_l` (shoulder, elbow, knee, fetlock), hind `pelvis_l thigh_l shin_l hcannon_l hpastern_l` (hip, stifle, hock, fetlock), and the `_r` mirrors. It comes folded (both sides); blend masses onto it, add strokes on +y and end with `| fold(y)` as usual. See `examples/quadruped.sculpta`.

## Output
`sculpta eval [--no-strict] [--render p.png] [--views side,front,top,iso] [--size 800] [--poses poses.png] [--out m.glb|.obj|.stl] [--coarse 2] file.sculpta`
Strict (default) fails unless every part is a closed, manifold, consistently wound solid. `--coarse 2` doubles the voxel size for a quick check. Stats list each part (vertices, faces, genus, pieces, volume, bbox) and the skeleton.

## Habits
- Non-round masses (a wedge-shaped head, a flat-sided muzzle, a deep chest) are one `loft`, not a pile of ellipsoids. Put a thin bone chain inside a loft to rig it.
- Start from the skeleton: chains for spine, neck, head, legs, tail, with honest radii. Add bone-less ellipsoids for big masses (rump, chest, jowl, thigh). Then strokes for detail.
- One blend `k` (5-10% of the body width) for the main body; smaller `k` inside small features.
- Strokes smaller than about 2 voxels vanish: raise the resolution, or use a part-level `mesh(voxel=)`.
- Keep separate things (eyes, hooves, hair) as separate parts and `attach` rigid ones to a bone.
- Check `--poses` before calling a model rig-ready.
