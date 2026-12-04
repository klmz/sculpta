//! Integration tests: language behaviour, robustness fuzzing, examples, exports.

use sculpta::{eval, BuildOpts};

fn quick() -> BuildOpts {
    BuildOpts { strict: true, voxel_scale: 1.0, ..Default::default() }
}

#[test]
fn pipes_defs_and_comprehensions() {
    let src = r#"
def bump(s, x) = s | inflate(at=(x, 0.5, 0), r=0.2, amt=0.05)
base = capsule((-1, 0, 0), (1, 0, 0), 0.5)
xs = [i * 0.5 - 0.75 for i in range(4)]
body = base | bump(xs[0]) | bump(xs[3])
  | mat("skin", color=(0.8, 0.6, 0.5))
resolution(0.05)
"#;
    let s = eval(src, &quick()).unwrap();
    assert_eq!(s.parts.len(), 1, "ingredients must not become parts");
    assert_eq!(s.parts[0].name, "body");
    assert!(s.parts[0].inv.valid_solid());
}

#[test]
fn ingredients_are_not_parts_but_unused_shapes_are() {
    let src = "resolution(0.05)\na = sphere(0.5)\nb = sphere(0.5, at=(0.6,0,0))\nbody = blend(0.1, a, b)\nlone = sphere(0.3, at=(3,0,0))\n";
    let s = eval(src, &quick()).unwrap();
    let names: Vec<&str> = s.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["body", "lone"]);
}

#[test]
fn errors_name_the_line() {
    let e = eval("resolution(0.05)\nbody = sphere(1)\nx = nope(3)\n", &quick()).err().unwrap();
    assert!(e.starts_with("line 3"), "{e}");
    let e = eval("body = sphere(1, wat=3)\n", &quick()).err().unwrap();
    assert!(e.contains("unknown argument 'wat'"), "{e}");
}

#[test]
fn chains_make_bones_and_mirror_swaps_sides() {
    let src = r#"
resolution(0.04)
torso = chain([(-1, 0, 1, 0.3), (1, 0, 1, 0.3)], name="spine")
leg = chain([(0.8, 0.2, 1.0, 0.1), (0.8, 0.2, 0.0, 0.08)], name="leg_l", parent="spine")
body = blend(0.05, torso, leg) | mirror(y)
"#;
    let s = eval(src, &quick()).unwrap();
    let names: Vec<&str> = s.bones.iter().map(|b| b.name.as_str()).collect();
    assert!(names.contains(&"spine"));
    assert!(names.contains(&"leg_l"));
    assert!(names.contains(&"leg_r"));
    let r = s.bones.iter().find(|b| b.name == "leg_r").unwrap();
    assert!(r.head.y < 0.0);
    assert_eq!(r.parent.as_deref(), Some("spine"));
    let w = s.parts[0].weights.as_ref().unwrap();
    for ws in w {
        let sum: f32 = ws.iter().map(|x| x.1).sum();
        assert!((sum - 1.0).abs() < 1e-4);
    }
}

/// Tiny deterministic PRNG for the fuzz test.
struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn r(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
}

#[test]
fn fuzz_random_clay_is_always_a_closed_manifold() {
    let mut rng = Rng(0x5eed_1234_abcd_9876);
    for case in 0..32 {
        let mut s = String::from("resolution(0.045)\n");
        let n = 2 + (rng.f() * 5.0) as usize;
        let mut names = Vec::new();
        for i in 0..n {
            let (x, y, z) = (rng.r(-0.6, 0.6), rng.r(-0.6, 0.6), rng.r(-0.6, 0.6));
            let line = match (rng.f() * 5.0) as usize {
                0 => format!("_s{i} = sphere({:.3}, at=({x:.3},{y:.3},{z:.3}))", rng.r(0.15, 0.5)),
                1 => format!(
                    "_s{i} = capsule(({x:.3},{y:.3},{z:.3}), ({:.3},{:.3},{:.3}), {:.3}, {:.3})",
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(0.08, 0.3),
                    rng.r(0.04, 0.3)
                ),
                2 => format!(
                    "_s{i} = ellipsoid({:.3}, {:.3}, {:.3}, at=({x:.3},{y:.3},{z:.3}), rot=({:.1},{:.1},{:.1}))",
                    rng.r(0.1, 0.5),
                    rng.r(0.1, 0.5),
                    rng.r(0.1, 0.5),
                    rng.r(0.0, 90.0),
                    rng.r(0.0, 90.0),
                    rng.r(0.0, 90.0)
                ),
                3 => format!(
                    "_s{i} = loft(bezier([({x:.3},{y:.3},{z:.3}), ({:.3},{:.3},{:.3}), ({:.3},{:.3},{:.3})]), [(0, {:.3}, {:.3}, {:.2}, 0), ({:.2}, {:.3}, {:.3}, {:.2}, {:.3}), (1, {:.3}, {:.3}, 2)], up=({:.2},{:.2},1), cap={:.2})",
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(0.05, 0.3),
                    rng.r(0.05, 0.3),
                    rng.r(1.0, 8.0),
                    rng.r(0.2, 0.8),
                    rng.r(0.05, 0.3),
                    rng.r(0.05, 0.3),
                    rng.r(1.5, 6.0),
                    rng.r(-0.04, 0.04),
                    rng.r(0.03, 0.2),
                    rng.r(0.03, 0.2),
                    rng.r(-1.0, 1.0),
                    rng.r(-1.0, 1.0),
                    rng.r(0.3, 1.5)
                ),
                _ => format!(
                    "_s{i} = box({:.3}, {:.3}, {:.3}, r={:.3}, at=({x:.3},{y:.3},{z:.3}))",
                    rng.r(0.2, 0.8),
                    rng.r(0.2, 0.8),
                    rng.r(0.2, 0.8),
                    rng.r(0.0, 0.1)
                ),
            };
            s += &line;
            s.push('\n');
            names.push(format!("_s{i}"));
        }
        let k = if rng.f() < 0.3 { 0.0 } else { rng.r(0.01, 0.2) };
        s += &format!("body = blend({k:.3}, {})", names.join(", "));
        // a few strokes, sometimes deep enough to tear the clay apart
        for _ in 0..(rng.f() * 4.0) as usize {
            let p = (rng.r(-0.6, 0.6), rng.r(-0.6, 0.6), rng.r(-0.6, 0.6));
            s += &match (rng.f() * 4.0) as usize {
                0 => format!(" | inflate(at=({:.3},{:.3},{:.3}), r={:.3}, amt={:.3})", p.0, p.1, p.2, rng.r(0.05, 0.4), rng.r(-0.1, 0.1)),
                1 => format!(
                    " | crease(path=[({:.3},{:.3},{:.3}), ({:.3},{:.3},{:.3})], r={:.3}, depth={:.3})",
                    p.0,
                    p.1,
                    p.2,
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(-0.6, 0.6),
                    rng.r(0.02, 0.1),
                    rng.r(-0.05, 0.05)
                ),
                2 => format!(" | grab(at=({:.3},{:.3},{:.3}), r={:.3}, delta=(0.05, 0.02, -0.03))", p.0, p.1, p.2, rng.r(0.1, 0.4)),
                _ => format!(" | flatten(at=({:.3},{:.3},{:.3}), r={:.3}, normal=(0,0,1))", p.0, p.1, p.2, rng.r(0.1, 0.4)),
            };
        }
        if rng.f() < 0.5 {
            s += if rng.f() < 0.5 { " | mirror(x)" } else { " | fold(x)" };
        }
        s.push('\n');
        let scene = match eval(&s, &BuildOpts { strict: false, ..Default::default() }) {
            Ok(sc) => sc,
            Err(e) if e.contains("no surface") => continue,
            Err(e) => panic!("case {case}: {e}\n{s}"),
        };
        for p in &scene.parts {
            let i = &p.inv;
            assert_eq!(i.non_manifold_edges, 0, "case {case} non-manifold\n{s}");
            assert_eq!(i.boundary_edges, 0, "case {case} open edges\n{s}");
            assert_eq!(i.inconsistent_winding, 0, "case {case} flipped faces\n{s}");
            assert!(i.volume > 0.0, "case {case} inside out\n{s}");
        }
    }
}

#[test]
fn lofts_mesh_to_closed_manifolds() {
    // a horse-like head, a hoof and a sharply bent tube, each strict on its own and blended
    let src = r#"
resolution(0.012)
head = loft(bezier([(0, 0, 0.6), (0.2, 0, 0.45), (0.42, 0, 0.18)]), [(0, 0.1, 0.13, 2.5, -0.02), (0.35, 0.085, 0.1, 3, -0.03), (0.8, 0.06, 0.07, 3.5, 0), (1, 0.065, 0.06, 2.5, -0.01)])
hoof = loft(line((1, 0, 0.12), (1.01, 0, 0.0), 4), [(0, 0.05, 0.05, 2), (1, 0.065, 0.06, 3)], up=(1, 0, 0), cap=0.3)
bent = loft([(0, 1, 0), (0.3, 1, 0), (0.3, 1.3, 0), (0.3, 1.3, 0.3)], [(0, 0.06, 0.04, 4), (1, 0.03, 0.05, 2)])
both = blend(0.05, loft(smooth_path([(2, 0, 0), (2.3, 0, 0.2), (2.6, 0, 0)]), [(0, 0.08, 0.08), (1, 0.04, 0.06, 4)]), sphere(0.12, at=(2.3, 0, 0.1)))
"#;
    let s = eval(src, &quick()).unwrap();
    assert_eq!(s.parts.len(), 4);
    for p in &s.parts {
        assert!(p.inv.valid_solid(), "{} is not a closed manifold", p.name);
        assert_eq!(p.inv.components, 1, "{} fell apart", p.name);
    }
    let e = eval("body = loft([(0,0,0)], [(0, 0.1, 0.1)])\n", &quick()).err().unwrap();
    assert!(e.contains("2 distinct points"), "{e}");
    let e = eval("body = loft([(0,0,0), (1,0,0)], [(0, 0.1)])\n", &quick()).err().unwrap();
    assert!(e.contains("(t, w, h"), "{e}");
}

#[test]
fn examples_build_strictly() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    let mut count = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("sculpta") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        // coarse voxels keep the test fast; the topology rules are the same
        let s = eval(&src, &BuildOpts { strict: true, voxel_scale: 2.5, ..Default::default() })
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(!s.parts.is_empty());
        count += 1;
    }
    assert!(count >= 2);
}

#[test]
fn glb_has_header_and_skin() {
    let src = r#"
resolution(0.05)
body = chain([(0,0,0,0.3), (0,0,1,0.2), (0,0,1.8,0.1)], name="spine")
pose("bend", spine_2=(30, 0, 0))
"#;
    let s = eval(src, &quick()).unwrap();
    let g = sculpta::export::glb(&s);
    assert_eq!(&g[0..4], b"glTF");
    let jl = u32::from_le_bytes(g[12..16].try_into().unwrap()) as usize;
    let json = std::str::from_utf8(&g[20..20 + jl]).unwrap();
    assert!(json.contains("\"skins\""));
    assert!(json.contains("\"JOINTS_0\""));
    assert!(json.contains("\"spine_2\""));
    // posing moves the tip
    let rest = s.posed(None);
    let bent = s.posed(Some(&s.poses[0]));
    let top = |set: &Vec<(Vec<sculpta::math::V3>, Vec<sculpta::math::V3>)>| set[0].0.iter().map(|p| p.y.abs()).fold(0.0, f64::max);
    assert!(top(&bent) > top(&rest) + 0.1);
}
