//! Skeleton templates: correctly proportioned, rigged starting bodies built from chains.

use super::interp::*;
use crate::field::{self, Kind, Node, NodeRef};
use crate::math::*;
use crate::rig::{self, Bone};
use std::rc::Rc;

struct Rig {
    nodes: Vec<NodeRef>,
    bones: Vec<Bone>,
}

impl Rig {
    /// Round cones through `joints`; segment i becomes bone `names[i]` (parent: the previous
    /// segment's bone, or `parent` for the first).
    fn chain(&mut self, joints: &[(V3, f64)], names: &[&str], parent: Option<&str>, k: f64) {
        let mut kids = Vec::new();
        for i in 0..joints.len() - 1 {
            let ((p, rp), (q, rq)) = (joints[i], joints[i + 1]);
            kids.push(field::round_cone(p, q, rp, rq));
            let par = if i == 0 { parent.map(str::to_string) } else { Some(names[i - 1].to_string()) };
            self.bones.push(Bone { name: names[i].to_string(), head: p, tail: q, parent: par, r_head: rp, r_tail: rq });
        }
        self.nodes.push(if kids.len() == 1 { kids.pop().unwrap() } else { field::blend(k, kids) });
    }
}

fn dir(deg: f64) -> V3 {
    let a = deg.to_radians();
    v3(a.cos(), 0.0, a.sin())
}

/// `quadruped(height=1.6, ...)`: a four-legged body on a standard skeleton (horse-like defaults).
/// Returns both sides (already folded); blend extra masses onto it and end with `| fold(y)` as usual.
pub fn f_quadruped(_it: &mut Interp, pos: Vec<Val>, named: Vec<(String, Val)>) -> Result<Val, String> {
    let mut h = 1.6;
    if let Some(v) = pos.first() {
        h = v.num().map_err(|e| format!("'height': {e}"))?;
    }
    if pos.len() > 1 {
        return Err("quadruped takes named arguments after height".into());
    }
    let mut opt: Vec<(&str, Option<f64>)> =
        ["height", "length", "girth", "neck", "neck_angle", "head", "head_angle", "tail", "tail_angle", "leg", "width", "ears", "k"]
            .iter()
            .map(|n| (*n, None))
            .collect();
    for (n, v) in &named {
        let slot = opt.iter_mut().find(|(k, _)| k == n).ok_or_else(|| format!("unknown argument '{n}'"))?;
        slot.1 = Some(v.num().map_err(|e| format!("'{n}': {e}"))?);
    }
    let get = |n: &str| opt.iter().find(|(k, _)| *k == n).and_then(|x| x.1);
    if let Some(v) = get("height") {
        h = v;
    }
    let l = get("length").unwrap_or(1.0 * h);
    let g = get("girth").unwrap_or(0.19 * h);
    let neck = get("neck").unwrap_or(0.45 * h);
    let neck_a = get("neck_angle").unwrap_or(50.0);
    let head = get("head").unwrap_or(0.36 * h);
    let head_a = get("head_angle").unwrap_or(-60.0);
    let tail = get("tail").unwrap_or(0.45 * h);
    let tail_a = get("tail_angle").unwrap_or(-70.0);
    let lr = get("leg").unwrap_or(0.03 * h);
    let w = get("width").unwrap_or(0.5 * g);
    let ears = get("ears").unwrap_or(0.08 * h);
    let k = get("k").unwrap_or(0.25 * g);
    for (n, v) in [("height", h), ("length", l), ("girth", g), ("neck", neck), ("head", head), ("leg", lr), ("width", w)] {
        if v <= 0.0 || !v.is_finite() {
            return Err(format!("quadruped: '{n}' must be > 0"));
        }
    }
    if tail < 0.0 || ears < 0.0 || k < 0.0 {
        return Err("quadruped: 'tail', 'ears' and 'k' must be >= 0".into());
    }
    if 2.25 * g >= 0.8 * h {
        return Err("quadruped: 'girth' is too big for this height (no room for legs)".into());
    }

    let mut r = Rig { nodes: vec![], bones: vec![] };
    let zc = h - 1.25 * g; // barrel centre: the back sits a quarter girth under the withers
    let p = |x: f64, y: f64, z: f64| v3(x, y, z);

    // spine, rear to front
    let s0 = p(-0.5 * l + 0.8 * g, 0.0, zc + 0.05 * g);
    let s1 = p(-0.17 * l, 0.0, zc);
    let s2 = p(0.17 * l, 0.0, zc - 0.03 * g);
    let s3 = p(0.5 * l - 0.75 * g, 0.0, zc + 0.1 * g);
    r.chain(&[(s0, 0.82 * g), (s1, 0.95 * g), (s2, g), (s3, 0.78 * g)], &["spine_1", "spine_2", "spine_3"], None, 0.4 * g);

    // neck: rises at neck_angle from the top of the chest, slightly arched
    let nd = dir(neck_a);
    let up = v3(-nd.z, 0.0, nd.x);
    let n0 = p(s3.x + 0.15 * g, 0.0, zc + 0.45 * g);
    let n2 = n0 + nd * neck;
    let n1 = n0.lerp(n2, 0.5) + up * (0.06 * neck);
    r.chain(&[(n0, 0.7 * g), (n1, 0.5 * g), (n2, 0.36 * g)], &["neck_1", "neck_2"], Some("spine_3"), 0.25 * g);

    // head: one bone from the poll to the muzzle
    let hd = dir(head_a);
    let muzzle = n2 + hd * head;
    let hj = [(n2, 0.34 * g), (n2 + hd * (0.3 * head), 0.33 * g), (n2 + hd * (0.82 * head), 0.21 * g), (muzzle, 0.22 * g)];
    let mut kids = Vec::new();
    for i in 0..3 {
        kids.push(field::round_cone(hj[i].0, hj[i + 1].0, hj[i].1, hj[i + 1].1));
    }
    r.nodes.push(field::blend(0.2 * g, kids));
    r.bones.push(Bone { name: "head".into(), head: n2, tail: muzzle, parent: Some("neck_2".into()), r_head: 0.34 * g, r_tail: 0.22 * g });

    if ears > 0.0 {
        let base = n2 - hd * (0.05 * head) + v3(0.0, 0.22 * g, 0.22 * g);
        let tip = base + v3(-0.15, 0.3, 0.95).norm() * ears;
        r.chain(&[(base, 0.11 * g), (tip, 0.045 * g)], &["ear_l"], Some("head"), 0.0);
    }
    if tail > 0.0 {
        let t0 = p(s0.x - 0.55 * g, 0.0, zc + 0.55 * g);
        let back = |a: f64| {
            let d = dir(a);
            v3(-d.x, 0.0, d.z)
        };
        let t1 = t0 + back(0.5 * tail_a) * (tail / 3.0);
        let t2 = t1 + back(0.85 * tail_a) * (tail / 3.0);
        let t3 = t2 + back(tail_a) * (tail / 3.0);
        r.chain(
            &[(t0, 0.13 * g), (t1, 0.1 * g), (t2, 0.075 * g), (t3, 0.05 * g)],
            &["tail_1", "tail_2", "tail_3"],
            Some("spine_1"),
            0.05 * g,
        );
    }

    // front leg: scapula, upper arm (shoulder -> elbow), forearm (-> knee), cannon (-> fetlock), pastern (-> toe)
    let lk = 0.1 * g;
    let sh = p(0.5 * l - 0.45 * g, 0.85 * w, zc - 0.3 * g);
    let el = p(sh.x - 0.4 * g, w, zc - 0.95 * g);
    let le = el.z; // elbow height = leg length below the body
    let kn = p(el.x + 0.02 * le, w, 0.52 * le);
    let fz = 0.14 * le;
    let ff = p(kn.x, w, fz);
    let ft = p(ff.x + 0.07 * le, w, 1.05 * lr);
    r.chain(
        &[
            (p(s3.x - 0.35 * g, 0.55 * w, zc + 0.6 * g), 0.3 * g),
            (sh, 0.28 * g),
            (el, 0.25 * g),
            (kn, 1.3 * lr),
            (ff, 1.2 * lr),
            (ft, 1.05 * lr),
        ],
        &["scapula_l", "upperarm_l", "forearm_l", "fcannon_l", "fpastern_l"],
        Some("spine_3"),
        lk,
    );

    // hind leg: pelvis (point of hip -> hip joint), thigh (-> stifle), shin (-> hock), cannon (-> fetlock), pastern (-> toe)
    let hip = p(s0.x - 0.05 * g, w, zc - 0.15 * g);
    let st = p(hip.x + 0.55 * g, w, zc - 1.0 * g);
    let ho = p(hip.x - 0.35 * g, w, 0.62 * st.z);
    let hf = p(ho.x + 0.04 * st.z, w, fz);
    let ht = p(hf.x + 0.07 * le, w, 1.05 * lr);
    r.chain(
        &[
            (p(s0.x + 0.35 * g, 0.55 * w, zc + 0.5 * g), 0.38 * g),
            (hip, 0.48 * g),
            (st, 0.3 * g),
            (ho, 1.6 * lr),
            (hf, 1.2 * lr),
            (ht, 1.05 * lr),
        ],
        &["pelvis_l", "thigh_l", "shin_l", "hcannon_l", "hpastern_l"],
        Some("spine_1"),
        lk,
    );

    let node = Node::new(Kind::Fold { axis: 1, kid: field::blend(k, r.nodes) });
    let mut s = Shape::of(node);
    s.bones = rig::mirror_bones(&r.bones, 1);
    Ok(Val::Shape(Rc::new(s)))
}
