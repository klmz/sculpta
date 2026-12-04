//! Built-in functions: math, curves, primitives, blending, transforms, strokes, rigging, settings.

use super::interp::*;
use crate::field::{self, Falloff, Kind, Node, Path, Stroke};
use crate::math::*;
use crate::rig::{self, Bone};
use std::rc::Rc;

type R = Result<Val, String>;

/// Positional + named argument access by (name, position).
struct A {
    pos: Vec<Val>,
    named: Vec<(String, Val)>,
    used: Vec<bool>,
}

impl A {
    fn new(pos: Vec<Val>, named: Vec<(String, Val)>) -> A {
        let n = named.len();
        A { pos, named, used: vec![false; n] }
    }
    fn get(&mut self, name: &str, idx: usize) -> Option<Val> {
        if let Some(k) = self.named.iter().position(|(n, _)| n == name) {
            self.used[k] = true;
            return Some(self.named[k].1.clone());
        }
        self.pos.get(idx).cloned()
    }
    fn named(&mut self, name: &str) -> Option<Val> {
        let k = self.named.iter().position(|(n, _)| n == name)?;
        self.used[k] = true;
        Some(self.named[k].1.clone())
    }
    fn num(&mut self, name: &str, idx: usize) -> Result<f64, String> {
        self.get(name, idx).ok_or_else(|| format!("missing '{name}'"))?.num().map_err(|e| format!("'{name}': {e}"))
    }
    fn num_or(&mut self, name: &str, idx: usize, d: f64) -> Result<f64, String> {
        match self.get(name, idx) {
            Some(v) => v.num().map_err(|e| format!("'{name}': {e}")),
            None => Ok(d),
        }
    }
    fn v3(&mut self, name: &str, idx: usize) -> Result<V3, String> {
        self.get(name, idx).ok_or_else(|| format!("missing '{name}'"))?.vec3().map_err(|e| format!("'{name}': {e}"))
    }
    fn v3_or(&mut self, name: &str, idx: usize, d: V3) -> Result<V3, String> {
        match self.get(name, idx) {
            Some(v) => v.vec3().map_err(|e| format!("'{name}': {e}")),
            None => Ok(d),
        }
    }
    fn str_or(&mut self, name: &str, idx: usize, d: &str) -> Result<String, String> {
        match self.get(name, idx) {
            Some(v) => Ok(v.str().map_err(|e| format!("'{name}': {e}"))?.to_string()),
            None => Ok(d.to_string()),
        }
    }
    fn shape(&mut self, idx: usize) -> Result<Rc<Shape>, String> {
        self.pos.get(idx).ok_or("missing the shape (use it as `shape | op(...)`)")?.shape()
    }
    fn finish(&self) -> Result<(), String> {
        for (k, (n, _)) in self.named.iter().enumerate() {
            if !self.used[k] {
                return Err(format!("unknown argument '{n}'"));
            }
        }
        Ok(())
    }
}

macro_rules! b {
    ($name:ident, |$it:ident, $a:ident| $body:block) => {
        fn $name($it: &mut Interp, pos: Vec<Val>, named: Vec<(String, Val)>) -> R {
            #[allow(unused_mut)]
            let mut $a = A::new(pos, named);
            let _ = &$it;
            let r: R = (|| $body)();
            let v = r?;
            $a.finish()?;
            Ok(v)
        }
    };
}

pub fn table() -> Vec<(&'static str, Builtin)> {
    vec![
        // math
        ("sin", f_sin),
        ("cos", f_cos),
        ("tan", f_tan),
        ("asin", f_asin),
        ("acos", f_acos),
        ("atan", f_atan),
        ("atan2", f_atan2),
        ("sqrt", f_sqrt),
        ("abs", f_abs),
        ("exp", f_exp),
        ("log", f_log),
        ("floor", f_floor),
        ("ceil", f_ceil),
        ("round", f_round),
        ("sign", f_sign),
        ("pow", f_pow),
        ("min", f_min),
        ("max", f_max),
        ("clamp", f_clamp),
        ("lerp", f_lerp),
        ("radians", f_radians),
        ("degrees", f_degrees),
        // lists and vectors
        ("range", f_range),
        ("len", f_len),
        ("sum", f_sum),
        ("dot", f_dot),
        ("cross", f_cross),
        ("length", f_length),
        ("normalize", f_normalize),
        ("reverse", f_reverse),
        ("concat", f_concat),
        // curves
        ("bezier", f_bezier),
        ("line", f_line),
        ("arc", f_arc),
        ("smooth_path", f_smooth_path),
        // primitives
        ("sphere", f_sphere),
        ("ellipsoid", f_ellipsoid),
        ("blob", f_ellipsoid),
        ("capsule", f_capsule),
        ("box", f_box),
        ("torus", f_torus),
        ("chain", f_chain),
        ("loft", f_loft),
        // combining
        ("blend", f_blend),
        ("add", f_add),
        ("carve", f_carve),
        ("keep", f_keep),
        // transforms
        ("move", f_move),
        ("rot", f_rot),
        ("scale", f_scale),
        ("mirror", f_mirror),
        ("fold", f_fold),
        ("offset", f_offset),
        // strokes
        ("inflate", f_inflate),
        ("deflate", f_deflate),
        ("crease", f_crease),
        ("ridge", f_ridge),
        ("flatten", f_flatten),
        ("pinch", f_pinch),
        ("grab", f_grab),
        ("smooth", f_smooth),
        // look and meshing
        ("mat", f_mat),
        ("color", f_color),
        ("mesh", f_mesh),
        // rigging
        ("bone", f_bone),
        ("attach", f_attach),
        ("pose", f_pose),
        // scene settings
        ("units", f_units),
        ("resolution", f_resolution),
        ("reference", f_reference),
        ("print", f_print),
        // rigging settings and skeleton templates
        ("rig", f_rig),
        ("quadruped", super::templates::f_quadruped),
    ]
}

macro_rules! m1 {
    ($name:ident, $f:expr) => {
        b!($name, |_i, a| {
            let x = a.num("x", 0)?;
            let f: fn(f64) -> f64 = $f;
            Ok(Val::Num(f(x)))
        });
    };
}

m1!(f_sin, |x| x.sin());
m1!(f_cos, |x| x.cos());
m1!(f_tan, |x| x.tan());
m1!(f_asin, |x| x.asin());
m1!(f_acos, |x| x.acos());
m1!(f_atan, |x| x.atan());
m1!(f_sqrt, |x| x.sqrt());
m1!(f_abs, |x| x.abs());
m1!(f_exp, |x| x.exp());
m1!(f_log, |x| x.ln());
m1!(f_floor, |x| x.floor());
m1!(f_ceil, |x| x.ceil());
m1!(f_round, |x| x.round());
m1!(f_sign, |x| if x > 0.0 {
    1.0
} else if x < 0.0 {
    -1.0
} else {
    0.0
});
m1!(f_radians, |x| x.to_radians());
m1!(f_degrees, |x| x.to_degrees());

b!(f_atan2, |_i, a| { Ok(Val::Num(a.num("y", 0)?.atan2(a.num("x", 1)?))) });
b!(f_pow, |_i, a| { Ok(Val::Num(a.num("x", 0)?.powf(a.num("y", 1)?))) });
b!(f_clamp, |_i, a| { Ok(Val::Num(clamp(a.num("x", 0)?, a.num("lo", 1)?, a.num("hi", 2)?,))) });
b!(f_lerp, |_i, a| {
    let t = a.num("t", 2)?;
    let x = a.get("a", 0).ok_or("missing 'a'")?;
    let y = a.get("b", 1).ok_or("missing 'b'")?;
    let d = arith("-", &y, &x)?;
    arith("+", &x, &arith("*", &d, &Val::Num(t))?)
});

fn fold_nums(pos: &[Val], f: fn(f64, f64) -> f64) -> R {
    let items: Vec<Val> = if pos.len() == 1 { pos[0].list()?.to_vec() } else { pos.to_vec() };
    if items.is_empty() {
        return Err("needs at least one number".into());
    }
    let mut acc = items[0].num()?;
    for v in &items[1..] {
        acc = f(acc, v.num()?);
    }
    Ok(Val::Num(acc))
}
fn f_min(_i: &mut Interp, pos: Vec<Val>, _n: Vec<(String, Val)>) -> R {
    fold_nums(&pos, f64::min)
}
fn f_max(_i: &mut Interp, pos: Vec<Val>, _n: Vec<(String, Val)>) -> R {
    fold_nums(&pos, f64::max)
}
fn f_sum(_i: &mut Interp, pos: Vec<Val>, _n: Vec<(String, Val)>) -> R {
    let l = pos.first().ok_or("missing list")?.list()?;
    let mut acc = Val::Num(0.0);
    for (k, v) in l.iter().enumerate() {
        acc = if k == 0 { v.clone() } else { arith("+", &acc, v)? };
    }
    Ok(acc)
}

b!(f_range, |_i, a| {
    let p0 = a.num("a", 0)?;
    let (start, end) = match a.get("b", 1) {
        Some(v) => (p0, v.num()?),
        None => (0.0, p0),
    };
    let step = a.num_or("step", 2, 1.0)?;
    if step == 0.0 {
        return Err("step cannot be 0".into());
    }
    let n = ((end - start) / step).ceil().max(0.0) as usize;
    if n > 1_000_000 {
        return Err("range too large".into());
    }
    Ok(Val::List(Rc::new((0..n).map(|k| Val::Num(start + k as f64 * step)).collect())))
});
b!(f_len, |_i, a| {
    Ok(Val::Num(match a.get("x", 0).ok_or("missing argument")? {
        Val::List(l) => l.len() as f64,
        Val::Str(s) => s.chars().count() as f64,
        o => return Err(format!("len of a {}", o.type_name())),
    }))
});
b!(f_dot, |_i, a| { Ok(Val::Num(a.v3("a", 0)?.dot(a.v3("b", 1)?))) });
b!(f_cross, |_i, a| { Ok(Val::from_v3(a.v3("a", 0)?.cross(a.v3("b", 1)?))) });
b!(f_length, |_i, a| { Ok(Val::Num(a.v3("v", 0)?.len())) });
b!(f_normalize, |_i, a| { Ok(Val::from_v3(a.v3("v", 0)?.norm())) });
b!(f_reverse, |_i, a| {
    let mut l = a.get("list", 0).ok_or("missing list")?.list()?.to_vec();
    l.reverse();
    Ok(Val::List(Rc::new(l)))
});
fn f_concat(_i: &mut Interp, pos: Vec<Val>, _n: Vec<(String, Val)>) -> R {
    let mut out = Vec::new();
    for p in pos {
        out.extend(p.list()?.iter().cloned());
    }
    Ok(Val::List(Rc::new(out)))
}

// ---------- curves ----------

fn pts_of(v: &Val) -> Result<Vec<V3>, String> {
    let l = v.list()?;
    if l.len() >= 2 && l.iter().all(|x| matches!(x, Val::Num(_))) && l.len() <= 4 {
        // a single point
        return Ok(vec![v.vec3()?]);
    }
    l.iter().map(|p| p.vec3()).collect()
}

fn pts_val(p: &[V3]) -> Val {
    Val::List(Rc::new(p.iter().map(|q| Val::from_v3(*q)).collect()))
}

b!(f_bezier, |_i, a| {
    let ctl = pts_of(&a.get("points", 0).ok_or("missing points")?)?;
    let segs = a.num_or("segs", 1, 24.0)?.max(1.0) as usize;
    if ctl.len() < 2 {
        return Err("needs at least 2 points".into());
    }
    let n = ctl.len() - 1;
    let mut out = Vec::with_capacity(segs + 1);
    for s in 0..=segs {
        let t = s as f64 / segs as f64;
        // de Casteljau
        let mut tmp = ctl.clone();
        for k in 1..=n {
            for j in 0..=n - k {
                tmp[j] = tmp[j].lerp(tmp[j + 1], t);
            }
        }
        out.push(tmp[0]);
    }
    Ok(pts_val(&out))
});
b!(f_line, |_i, a| {
    let p = a.v3("a", 0)?;
    let q = a.v3("b", 1)?;
    let segs = a.num_or("segs", 2, 8.0)?.max(1.0) as usize;
    Ok(pts_val(&(0..=segs).map(|s| p.lerp(q, s as f64 / segs as f64)).collect::<Vec<_>>()))
});
b!(f_arc, |_i, a| {
    // arc in a plane: center, radius, start/end degrees, plane normal axis
    let c = a.v3("center", 0)?;
    let r = a.num("r", 1)?;
    let s0 = a.num_or("start", 2, 0.0)?.to_radians();
    let s1 = a.num_or("end", 3, 180.0)?.to_radians();
    let axis = a.str_or("axis", 4, "y")?;
    let segs = a.num_or("segs", 5, 24.0)?.max(1.0) as usize;
    let pts: Vec<V3> = (0..=segs)
        .map(|k| {
            let t = s0 + (s1 - s0) * k as f64 / segs as f64;
            let (s, co) = t.sin_cos();
            c + match axis.as_str() {
                "x" => v3(0.0, co * r, s * r),
                "z" => v3(co * r, s * r, 0.0),
                _ => v3(co * r, 0.0, s * r),
            }
        })
        .collect();
    Ok(pts_val(&pts))
});
b!(f_smooth_path, |_i, a| {
    // Catmull-Rom through the given points
    let p = pts_of(&a.get("points", 0).ok_or("missing points")?)?;
    let per = a.num_or("segs", 1, 8.0)?.max(1.0) as usize;
    if p.len() < 2 {
        return Ok(pts_val(&p));
    }
    let mut out = Vec::new();
    for i in 0..p.len() - 1 {
        let p0 = if i == 0 { p[0] } else { p[i - 1] };
        let (p1, p2) = (p[i], p[i + 1]);
        let p3 = if i + 2 < p.len() { p[i + 2] } else { p[i + 1] };
        for s in 0..per {
            let t = s as f64 / per as f64;
            let (t2, t3) = (t * t, t * t * t);
            out.push((p1 * 2.0 + (p2 - p0) * t + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2 + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3) * 0.5);
        }
    }
    out.push(*p.last().unwrap());
    Ok(pts_val(&out))
});

// ---------- primitives ----------

fn shape_val(n: field::NodeRef) -> Val {
    Val::Shape(Rc::new(Shape::of(n)))
}

b!(f_sphere, |_i, a| {
    let r = a.num("r", 0)?;
    let at = a.v3_or("at", 1, V3::ZERO)?;
    if r <= 0.0 {
        return Err("radius must be > 0".into());
    }
    Ok(shape_val(field::sphere(at, r)))
});
b!(f_ellipsoid, |_i, a| {
    // ellipsoid(rx, ry, rz, at=, rot=) or ellipsoid((rx, ry, rz), at=, rot=); blob(at, size=, rot=)
    let first = a.get("radii", 0).ok_or("missing radii")?;
    let (radii, next) = match &first {
        Val::List(_) => (first.vec3()?, 1),
        _ => (v3(first.num()?, a.num("ry", 1)?, a.num("rz", 2)?), 3),
    };
    let size = a.named("size");
    let (radii, at) = match size {
        // blob style: first positional is the centre
        Some(s) => (s.vec3()?, radii),
        None => (radii, a.v3_or("at", next, V3::ZERO)?),
    };
    let at = match a.named("at") {
        Some(v) => v.vec3()?,
        None => at,
    };
    let rot = a.v3_or("rot", next + 1, V3::ZERO)?;
    if radii.min_elem() <= 0.0 {
        return Err("radii must be > 0".into());
    }
    Ok(shape_val(field::ellipsoid(at, radii, rot)))
});
b!(f_capsule, |_i, a| {
    let p = a.v3("a", 0)?;
    let q = a.v3("b", 1)?;
    let r0 = a.num("r0", 2)?;
    let r1 = a.num_or("r1", 3, r0)?;
    Ok(shape_val(field::round_cone(p, q, r0, r1)))
});
b!(f_box, |_i, a| {
    let first = a.get("size", 0).ok_or("missing size")?;
    let (size, next) = match &first {
        Val::List(_) => (first.vec3()?, 1),
        _ => (v3(first.num()?, a.num("sy", 1)?, a.num("sz", 2)?), 3),
    };
    let r = a.num_or("r", next, 0.0)?;
    let at = a.v3_or("at", next + 1, V3::ZERO)?;
    let rot = a.v3_or("rot", next + 2, V3::ZERO)?;
    Ok(shape_val(field::rbox(at, size, r, rot)))
});
b!(f_torus, |_i, a| {
    let big = a.num("R", 0)?;
    let small = a.num("r", 1)?;
    let at = a.v3_or("at", 2, V3::ZERO)?;
    let rot = a.v3_or("rot", 3, V3::ZERO)?;
    Ok(shape_val(field::torus(at, big, small, rot)))
});

b!(f_chain, |_i, a| {
    // chain([(x,y,z,r), ...], name=, parent=, k=): round cones through joints, one bone per segment
    let joints = a.get("joints", 0).ok_or("missing joints")?.list()?;
    let name = a.str_or("name", 1, "")?;
    let parent = a.str_or("parent", 2, "")?;
    let k = a.num_or("k", 3, 0.0)?;
    let bones_on = a.named("bones").map(|v| v.truthy()).unwrap_or(true);
    let mut js = Vec::new();
    for j in joints.iter() {
        let l = j.list()?;
        if l.len() < 4 {
            return Err("each joint is (x, y, z, radius)".into());
        }
        js.push((v3(l[0].num()?, l[1].num()?, l[2].num()?), l[3].num()?));
    }
    if js.len() < 2 {
        return Err("needs at least 2 joints".into());
    }
    let mut kids = Vec::new();
    let mut bones = Vec::new();
    let n = js.len() - 1;
    for i in 0..n {
        let (p, rp) = js[i];
        let (q, rq) = js[i + 1];
        kids.push(field::round_cone(p, q, rp, rq));
        if bones_on && !name.is_empty() {
            let bname = side_name(&name, i, n);
            let par = if i == 0 {
                if parent.is_empty() {
                    None
                } else {
                    Some(parent.clone())
                }
            } else {
                Some(side_name(&name, i - 1, n))
            };
            bones.push(Bone { name: bname, head: p, tail: q, parent: par, r_head: rp, r_tail: rq });
        }
    }
    let node = if kids.len() == 1 { kids.pop().unwrap() } else { field::blend(k, kids) };
    let mut s = Shape::of(node);
    s.bones = bones;
    Ok(Val::Shape(Rc::new(s)))
});

b!(f_loft, |_i, a| {
    // loft(path, [(t, w, h, n=2, dz=0), ...], up=(0,0,1), cap=1)
    let path = pts_of(&a.get("path", 0).ok_or("missing path (a list of points, e.g. bezier([...]))")?)?;
    let secs = a.get("sections", 1).ok_or("missing sections: [(t, w, h, n, dz), ...]")?;
    let up = a.v3_or("up", 2, v3(0.0, 0.0, 1.0))?;
    let cap = a.num_or("cap", 3, 1.0)?;
    let mut st = Vec::new();
    for s in secs.list()?.iter() {
        let l = s.list().map_err(|_| "each section is (t, w, h, n=2, dz=0)")?;
        if l.len() < 3 || l.len() > 5 {
            return Err("each section is (t, w, h, n=2, dz=0)".into());
        }
        let g = |k: usize, d: f64| -> Result<f64, String> { l.get(k).map(|v| v.num()).unwrap_or(Ok(d)) };
        st.push(field::Station { t: g(0, 0.0)?, w: g(1, 0.0)?, h: g(2, 0.0)?, n: g(3, 2.0)?, dz: g(4, 0.0)? });
    }
    Ok(shape_val(field::loft(&path, st, up, cap)?))
});

/// Bone name for segment i of a chain: "leg_l" -> "leg_1_l" (side suffix stays last).
fn side_name(name: &str, i: usize, n: usize) -> String {
    if n == 1 {
        return name.to_string();
    }
    for suf in ["_l", "_r", "_L", "_R", ".l", ".r", ".L", ".R"] {
        if let Some(stem) = name.strip_suffix(suf) {
            return format!("{stem}_{}{suf}", i + 1);
        }
    }
    format!("{name}_{}", i + 1)
}

// ---------- combining ----------

fn collect_shapes(v: &Val, out: &mut Vec<Rc<Shape>>) -> Result<(), String> {
    match v {
        Val::Shape(s) => {
            out.push(s.clone());
            Ok(())
        }
        Val::List(l) => {
            for x in l.iter() {
                collect_shapes(x, out)?;
            }
            Ok(())
        }
        o => Err(format!("expected shapes, got a {}", o.type_name())),
    }
}

fn combine_meta(shapes: &[Rc<Shape>], node: field::NodeRef) -> Shape {
    let mut s = Shape::of(node);
    for sh in shapes {
        rig::merge_bones(&mut s.bones, &sh.bones);
        if s.mat.is_none() {
            s.mat = sh.mat.clone();
        }
        s.voxel = match (s.voxel, sh.voxel) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        s.smooth = s.smooth.or(sh.smooth);
        s.tris = s.tris.or(sh.tris);
        s.mesh_strokes.extend(sh.mesh_strokes.iter().cloned());
        s.weights = s.weights.or(sh.weights);
    }
    s
}

fn f_blend(_i: &mut Interp, pos: Vec<Val>, named: Vec<(String, Val)>) -> R {
    let mut k = None;
    let mut shapes = Vec::new();
    for p in &pos {
        match p {
            Val::Num(v) if k.is_none() => k = Some(*v),
            other => collect_shapes(other, &mut shapes)?,
        }
    }
    for (n, v) in &named {
        match n.as_str() {
            "k" => k = Some(v.num()?),
            _ => return Err(format!("unknown argument '{n}'")),
        }
    }
    if shapes.is_empty() {
        return Err("needs at least one shape".into());
    }
    let k = k.unwrap_or(0.0).max(0.0);
    let node = field::blend(k, shapes.iter().map(|s| s.node.clone()).collect());
    Ok(Val::Shape(Rc::new(combine_meta(&shapes, node))))
}

b!(f_add, |_i, a| {
    let base = a.shape(0)?;
    let other = a.get("other", 1).ok_or("missing the shape to add")?;
    let k = a.num_or("k", 2, 0.0)?;
    let mut shapes = vec![base];
    collect_shapes(&other, &mut shapes)?;
    let node = field::blend(k, shapes.iter().map(|s| s.node.clone()).collect());
    Ok(Val::Shape(Rc::new(combine_meta(&shapes, node))))
});
b!(f_carve, |_i, a| {
    let base = a.shape(0)?;
    let other = a.get("other", 1).ok_or("missing the shape to carve away")?.shape()?;
    let k = a.num_or("k", 2, 0.0)?;
    Ok(Val::Shape(Rc::new(base.with_node(Node::new(Kind::Carve { k, a: base.node.clone(), b: other.node.clone() })))))
});
b!(f_keep, |_i, a| {
    let base = a.shape(0)?;
    let other = a.get("other", 1).ok_or("missing the shape to intersect with")?.shape()?;
    let k = a.num_or("k", 2, 0.0)?;
    Ok(Val::Shape(Rc::new(base.with_node(Node::new(Kind::Keep { k, a: base.node.clone(), b: other.node.clone() })))))
});

// ---------- transforms ----------

fn transform_shape(s: &Shape, fwd: Affine) -> Shape {
    let mut out = s.with_node(field::xform(s.node.clone(), fwd));
    out.bones = s.bones.iter().map(|b| b.transformed(&fwd)).collect();
    let sc = fwd.m.r[0].len();
    for m in out.mesh_strokes.iter_mut() {
        m.at = fwd.apply(m.at);
        m.r *= sc;
    }
    out
}

fn vec_or_xyz(a: &mut A, start: usize) -> Result<V3, String> {
    match a.get("v", start) {
        Some(Val::List(l)) => Val::List(l).vec3(),
        Some(Val::Num(x)) => Ok(v3(x, a.num_or("y", start + 1, 0.0)?, a.num_or("z", start + 2, 0.0)?)),
        Some(o) => Err(format!("expected numbers, got a {}", o.type_name())),
        None => Ok(V3::ZERO),
    }
}

b!(f_move, |_i, a| {
    let s = a.shape(0)?;
    let d = vec_or_xyz(&mut a, 1)?;
    Ok(Val::Shape(Rc::new(transform_shape(&s, Affine { m: M3::IDENTITY, t: d }))))
});
b!(f_rot, |_i, a| {
    let s = a.shape(0)?;
    let r = vec_or_xyz(&mut a, 1)?;
    let about = a.v3_or("about", 99, V3::ZERO)?;
    let m = M3::euler_deg(r);
    Ok(Val::Shape(Rc::new(transform_shape(&s, Affine { m, t: about - m.mul_v(about) }))))
});
b!(f_scale, |_i, a| {
    let s = a.shape(0)?;
    let f = a.num("s", 1)?;
    let about = a.v3_or("about", 2, V3::ZERO)?;
    if f <= 0.0 {
        return Err("scale must be > 0 (use an ellipsoid for squashed shapes)".into());
    }
    let m = M3 { r: [v3(f, 0.0, 0.0), v3(0.0, f, 0.0), v3(0.0, 0.0, f)] };
    Ok(Val::Shape(Rc::new(transform_shape(&s, Affine { m, t: about - m.mul_v(about) }))))
});

fn axis_of(v: Option<Val>) -> Result<usize, String> {
    match v {
        None => Ok(1),
        Some(v) => match v.str()?.as_ref() {
            "x" => Ok(0),
            "y" => Ok(1),
            "z" => Ok(2),
            o => Err(format!("axis must be x, y or z, not '{o}'")),
        },
    }
}

fn mirror_impl(a: &mut A, fold: bool) -> R {
    let s = a.shape(0)?;
    let axis = axis_of(a.get("axis", 1))?;
    let kid = s.node.clone();
    let node = if fold { Node::new(Kind::Fold { axis, kid }) } else { Node::new(Kind::Mirror { axis, kid }) };
    let mut out = s.with_node(node);
    out.bones = rig::mirror_bones(&s.bones, axis);
    let mirrored: Vec<MeshStroke> =
        s.mesh_strokes.iter().map(|m| MeshStroke { at: m.at.with(axis, -m.at.get(axis)), ..m.clone() }).collect();
    out.mesh_strokes.extend(mirrored);
    Ok(Val::Shape(Rc::new(out)))
}
b!(f_mirror, |_i, a| { mirror_impl(&mut a, false) });
b!(f_fold, |_i, a| { mirror_impl(&mut a, true) });
b!(f_offset, |_i, a| {
    let s = a.shape(0)?;
    let d = a.num("d", 1)?;
    Ok(Val::Shape(Rc::new(s.with_node(Node::new(Kind::Offset { d, kid: s.node.clone() })))))
});

// ---------- strokes ----------

fn falloff(a: &mut A, d: Falloff) -> Result<Falloff, String> {
    match a.named("falloff") {
        None => Ok(d),
        Some(v) => match v.str()?.as_ref() {
            "smooth" => Ok(Falloff::Smooth),
            "sharp" => Ok(Falloff::Sharp),
            "flat" => Ok(Falloff::Flat),
            o => Err(format!("falloff must be smooth, sharp or flat, not '{o}'")),
        },
    }
}

fn stroke(s: &Shape, st: Stroke) -> Val {
    let region = field::stroke_region(&st);
    Val::Shape(Rc::new(s.with_node(Node::new(Kind::Stroke { s: Box::new(st), region, kid: s.node.clone() }))))
}

/// `at` may be one point or a list of points (one stroke per point).
fn points_arg(a: &mut A, name: &str, idx: usize) -> Result<Vec<V3>, String> {
    let v = a.get(name, idx).ok_or_else(|| format!("missing '{name}'"))?;
    pts_of(&v)
}

fn inflate_impl(a: &mut A, sign: f64) -> R {
    let s = a.shape(0)?;
    let pts = points_arg(a, "at", 1)?;
    let r = a.num("r", 2)?;
    let amt = a.num("amt", 3)? * sign;
    let fall = falloff(a, Falloff::Smooth)?;
    let mut cur = Val::Shape(s);
    for at in pts {
        cur = stroke(&*cur.shape()?, Stroke::Inflate { at, r, amt, fall });
    }
    Ok(cur)
}
b!(f_inflate, |_i, a| { inflate_impl(&mut a, 1.0) });
b!(f_deflate, |_i, a| { inflate_impl(&mut a, -1.0) });

fn crease_impl(a: &mut A, sign: f64, amt_name: &str) -> R {
    let s = a.shape(0)?;
    let path = Path::new(points_arg(a, "path", 1)?);
    let r = a.num("r", 2)?;
    let depth = a.num(amt_name, 3)? * sign;
    let fall = falloff(a, Falloff::Sharp)?;
    Ok(stroke(&s, Stroke::Crease { path, r, depth, fall }))
}
b!(f_crease, |_i, a| { crease_impl(&mut a, 1.0, "depth") });
b!(f_ridge, |_i, a| { crease_impl(&mut a, -1.0, "height") });

b!(f_flatten, |_i, a| {
    let s = a.shape(0)?;
    let at = a.v3("at", 1)?;
    let r = a.num("r", 2)?;
    let n = a.v3("normal", 3)?.norm();
    let amt = a.num_or("amt", 4, 1.0)?;
    Ok(stroke(&s, Stroke::Flatten { at, r, n, amt }))
});
b!(f_pinch, |_i, a| {
    let s = a.shape(0)?;
    let path = Path::new(points_arg(&mut a, "path", 1)?);
    let r = a.num("r", 2)?;
    let amt = a.num_or("amt", 3, 0.5)?;
    Ok(stroke(&s, Stroke::Pinch { path, r, amt }))
});
b!(f_grab, |_i, a| {
    let s = a.shape(0)?;
    let at = a.v3("at", 1)?;
    let r = a.num("r", 2)?;
    let delta = a.v3("delta", 3)?;
    Ok(stroke(&s, Stroke::Grab { at, r, delta }))
});
b!(f_smooth, |_i, a| {
    let s = a.shape(0)?;
    let pts = points_arg(&mut a, "at", 1)?;
    let r = a.num("r", 2)?;
    let amt = a.num_or("amt", 3, 1.0)?;
    let iters = a.num_or("iters", 4, 6.0)? as usize;
    let mut out = (*s).clone();
    for at in pts {
        out.mesh_strokes.push(MeshStroke { at, r, amt, iters });
    }
    Ok(Val::Shape(Rc::new(out)))
});

// ---------- look / meshing ----------

b!(f_mat, |_i, a| {
    let s = a.shape(0)?;
    let name = a.str_or("name", 1, "default")?;
    let color = a.v3_or("color", 2, V3::splat(0.7))?;
    let metallic = a.num_or("metallic", 3, 0.0)?;
    let roughness = a.num_or("roughness", 4, 0.5)?;
    let mut out = s.with_node(Node::new(Kind::Paint { color, kid: s.node.clone() }));
    out.mat = Some(Material { name, color, metallic, roughness });
    Ok(Val::Shape(Rc::new(out)))
});
b!(f_color, |_i, a| {
    let s = a.shape(0)?;
    let c = match a.get("r", 1).ok_or("missing colour")? {
        Val::List(l) => Val::List(l).vec3()?,
        Val::Num(r) => v3(r, a.num("g", 2)?, a.num("b", 3)?),
        o => return Err(format!("expected a colour, got a {}", o.type_name())),
    };
    Ok(Val::Shape(Rc::new(s.with_node(Node::new(Kind::Paint { color: c, kid: s.node.clone() })))))
});
b!(f_mesh, |_i, a| {
    let s = a.shape(0)?;
    let mut out = (*s).clone();
    if let Some(v) = a.named("voxel") {
        let v = v.num()?;
        if v <= 0.0 {
            return Err("voxel must be > 0".into());
        }
        out.voxel = Some(v);
    }
    if let Some(v) = a.named("smooth") {
        out.smooth = Some(v.num()?.max(0.0) as usize);
    }
    if let Some(v) = a.named("tris") {
        out.tris = Some(v.num()?.max(100.0) as usize);
    }
    Ok(Val::Shape(Rc::new(out)))
});

// ---------- rigging ----------

b!(f_bone, |it, a| {
    let name = a.get("name", 0).ok_or("missing name")?.str()?.to_string();
    let head = a.v3("head", 1)?;
    let tail = a.v3("tail", 2)?;
    let parent = a.get("parent", 3).map(|v| v.str().map(|s| s.to_string())).transpose()?;
    let r = a.num_or("r", 4, (tail - head).len() * 0.25)?;
    let b = Bone { name, head, tail, parent, r_head: r, r_tail: r };
    if !it.prog.bones.iter().any(|x| x.name == b.name) {
        it.prog.bones.push(b);
    }
    Ok(Val::None)
});
b!(f_attach, |_i, a| {
    let s = a.shape(0)?;
    let bone = a.get("bone", 1).ok_or("missing bone name")?.str()?.to_string();
    let mut out = (*s).clone();
    out.attach = Some(bone);
    Ok(Val::Shape(Rc::new(out)))
});
fn f_pose(it: &mut Interp, pos: Vec<Val>, named: Vec<(String, Val)>) -> R {
    let name = pos.first().ok_or("missing pose name")?.str()?.to_string();
    let mut rots = Vec::new();
    for (bone, v) in named {
        rots.push((bone, v.vec3()?));
    }
    it.prog.poses.retain(|p| p.name != name);
    it.prog.poses.push(PoseDecl { name, rots });
    Ok(Val::None)
}

// ---------- settings ----------

b!(f_units, |it, a| {
    let u = a.get("unit", 0).ok_or("missing unit")?.str()?.to_string();
    if !matches!(u.as_str(), "m" | "cm" | "mm" | "in" | "ft") {
        return Err(format!("unknown unit '{u}' (m, cm, mm, in, ft)"));
    }
    it.prog.unit = Some(u);
    Ok(Val::None)
});
b!(f_resolution, |it, a| {
    let v = a.num("voxel", 0)?;
    if v <= 0.0 {
        return Err("voxel must be > 0".into());
    }
    it.prog.voxel = Some(v);
    Ok(Val::None)
});
b!(f_reference, |it, a| {
    let view = a.str_or("view", 0, "side")?;
    let file = a.get("file", 1).ok_or("missing file")?.str()?.to_string();
    let height = a.num("height", 2)?;
    let center = a.num_or("center", 3, 0.0)?;
    let ground = a.num_or("ground", 4, 0.0)?;
    let opacity = a.num_or("opacity", 5, 0.45)?;
    it.prog.references.push(RefDecl { view, file, height, center, ground, opacity });
    Ok(Val::None)
});
/// `shape | rig(weights="heat"|"distance")` for one part, or `rig(weights=...)` as the scene default.
fn f_rig(it: &mut Interp, pos: Vec<Val>, named: Vec<(String, Val)>) -> R {
    let shape = match pos.first() {
        Some(Val::Shape(s)) => Some(s.clone()),
        Some(o) => return Err(format!("rig: expected a shape, got a {}", o.type_name())),
        None => None,
    };
    let mut mode = None;
    for (n, v) in &named {
        match n.as_str() {
            "weights" => mode = Some(rig::WeightMode::parse(&v.str()?)?),
            _ => return Err(format!("unknown argument '{n}'")),
        }
    }
    match shape {
        Some(s) => {
            let mut out = (*s).clone();
            out.weights = mode.or(out.weights);
            Ok(Val::Shape(Rc::new(out)))
        }
        None => {
            it.prog.weights = mode.or(it.prog.weights);
            Ok(Val::None)
        }
    }
}

fn f_print(_i: &mut Interp, pos: Vec<Val>, _n: Vec<(String, Val)>) -> R {
    let s: Vec<String> = pos.iter().map(show).collect();
    eprintln!("{}", s.join(" "));
    Ok(Val::None)
}

pub fn show(v: &Val) -> String {
    match v {
        Val::None => "none".into(),
        Val::Num(x) => format!("{x}"),
        Val::Bool(b) => format!("{b}"),
        Val::Str(s) => s.to_string(),
        Val::List(l) => format!("({})", l.iter().map(show).collect::<Vec<_>>().join(", ")),
        Val::Shape(s) => format!("<shape bounds {:?}>", s.node.bounds),
        Val::Func(f) => format!("<fn {}>", f.name),
        Val::Builtin(n, _) => format!("<builtin {n}>"),
    }
}
