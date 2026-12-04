//! Skeleton, automatic skin weights and posing (linear blend skinning).

use crate::math::*;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub head: V3,
    pub tail: V3,
    pub parent: Option<String>,
    /// flesh radius at head and tail, used to scale weight falloff
    pub r_head: f64,
    pub r_tail: f64,
}

impl Bone {
    pub fn transformed(&self, a: &Affine) -> Bone {
        let s = a.m.r[0].len();
        Bone { head: a.apply(self.head), tail: a.apply(self.tail), r_head: self.r_head * s, r_tail: self.r_tail * s, ..self.clone() }
    }
}

/// Swap a side suffix: thigh_l <-> thigh_r, Arm.L <-> Arm.R. None if the name has no side.
pub fn swap_side(name: &str) -> Option<String> {
    for (a, b) in [("_l", "_r"), ("_L", "_R"), (".l", ".r"), (".L", ".R")] {
        if let Some(stem) = name.strip_suffix(a) {
            return Some(format!("{stem}{b}"));
        }
        if let Some(stem) = name.strip_suffix(b) {
            return Some(format!("{stem}{a}"));
        }
    }
    None
}

/// Bones of a mirrored shape: originals plus reflections of every bone off the mirror plane.
pub fn mirror_bones(bones: &[Bone], axis: usize) -> Vec<Bone> {
    let mut out = bones.to_vec();
    let on_plane = |b: &Bone| b.head.get(axis).abs() < 1e-9 && b.tail.get(axis).abs() < 1e-9;
    let mut renamed: HashMap<String, String> = HashMap::new();
    for b in bones {
        if on_plane(b) {
            continue;
        }
        let new = swap_side(&b.name).unwrap_or_else(|| format!("{}_m", b.name));
        renamed.insert(b.name.clone(), new);
    }
    for b in bones {
        if let Some(n) = renamed.get(&b.name) {
            // already symmetric (e.g. a template that folds itself, folded again): keep the existing bone
            if bones.iter().any(|x| &x.name == n) {
                continue;
            }
            let refl = |p: V3| p.with(axis, -p.get(axis));
            out.push(Bone {
                name: n.clone(),
                head: refl(b.head),
                tail: refl(b.tail),
                parent: b.parent.as_ref().map(|p| renamed.get(p).cloned().unwrap_or_else(|| p.clone())),
                r_head: b.r_head,
                r_tail: b.r_tail,
            });
        }
    }
    out
}

/// Merge bone lists, keeping the first bone of each name.
pub fn merge_bones(into: &mut Vec<Bone>, more: &[Bone]) {
    for b in more {
        if !into.iter().any(|x| x.name == b.name) {
            into.push(b.clone());
        }
    }
}

/// Order bones so parents come before children; unknown parents become roots.
pub fn sort_bones(bones: &[Bone]) -> Vec<Bone> {
    let names: HashMap<&str, usize> = bones.iter().enumerate().map(|(i, b)| (b.name.as_str(), i)).collect();
    let mut done = vec![false; bones.len()];
    let mut out = Vec::with_capacity(bones.len());
    fn visit(i: usize, bones: &[Bone], names: &HashMap<&str, usize>, done: &mut [bool], out: &mut Vec<Bone>, depth: usize) {
        if done[i] || depth > bones.len() {
            return;
        }
        if let Some(p) = &bones[i].parent {
            if let Some(&pi) = names.get(p.as_str()) {
                if pi != i {
                    visit(pi, bones, names, done, out, depth + 1);
                }
            }
        }
        if !done[i] {
            done[i] = true;
            let mut b = bones[i].clone();
            if b.parent.as_ref().is_some_and(|p| !names.contains_key(p.as_str())) {
                b.parent = None;
            }
            out.push(b);
        }
    }
    for i in 0..bones.len() {
        visit(i, bones, &names, &mut done, &mut out, 0);
    }
    out
}

pub type Weights = Vec<[(u16, f32); 4]>;

/// How a skinned part gets its weights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightMode {
    /// Bone heat: diffusion over the surface from each vertex's closest visible bone.
    Heat,
    /// Radius-scaled distance to every bone (fast, ignores the surface).
    Distance,
}

impl WeightMode {
    pub fn parse(s: &str) -> Result<WeightMode, String> {
        match s {
            "heat" => Ok(WeightMode::Heat),
            "distance" => Ok(WeightMode::Distance),
            o => Err(format!("weights must be \"heat\" or \"distance\", not '{o}'")),
        }
    }
}

/// Insert (bone, w) into a top-N list sorted by weight (descending); ties keep the earlier bone.
fn push_top<const N: usize>(best: &mut [(u16, f64); N], bone: u16, w: f64) {
    for k in 0..N {
        if w > best[k].1 {
            for j in (k + 1..N).rev() {
                best[j] = best[j - 1];
            }
            best[k] = (bone, w);
            return;
        }
    }
}

/// Keep the top 4 of a top-5 list continuously: subtract the 5th weight, so a bone that drops out of
/// the top 4 between neighbouring vertices fades to 0 instead of jumping (no creases from truncation).
/// Small influences (under HEAT_CUT) are cut the same continuous way: far from its joint a few percent
/// of a rotating bone only adds ripples.
fn finish_top5(best: &[(u16, f64); 5]) -> [(u16, f32); 4] {
    let sum: f64 = best.iter().map(|e| e.1).sum();
    let cut = best[4].1.max(HEAT_CUT * sum);
    let mut b4 = [(0u16, 0f64); 4];
    for k in 0..4 {
        b4[k] = (best[k].0, (best[k].1 - cut).max(0.0));
    }
    finish_top4(&b4)
}

/// Normalise a top-4 list, drop influences under 1 %, normalise again.
fn finish_top4(best: &[(u16, f64); 4]) -> [(u16, f32); 4] {
    let sum: f64 = best.iter().map(|e| e.1).sum();
    let mut out = [(0u16, 0f32); 4];
    for k in 0..4 {
        out[k] = (
            best[k].0,
            if sum > 0.0 {
                (best[k].1 / sum) as f32
            } else if k == 0 {
                1.0
            } else {
                0.0
            },
        );
    }
    let mut s = 0.0;
    for e in out.iter_mut() {
        if e.1 < 0.01 {
            e.1 = 0.0;
        }
        s += e.1;
    }
    for e in out.iter_mut() {
        e.1 /= s;
    }
    out
}

fn distance_top4(p: V3, bones: &[Bone]) -> [(u16, f64); 4] {
    let mut best: [(u16, f64); 4] = [(0, 0.0); 4];
    for (i, b) in bones.iter().enumerate() {
        let (d, t) = seg_dist(p, b.head, b.tail);
        let r = (b.r_head + (b.r_tail - b.r_head) * t).max(1e-4);
        let n = (d / r).max(0.05);
        push_top(&mut best, i as u16, 1.0 / (n * n * n * n * n * n));
    }
    best
}

/// Automatic weights: distance to each bone segment, divided by the bone's flesh radius at that
/// point, so a thick torso bone beats a thin leg bone at the same distance. Top 4, normalised.
pub fn auto_weights(pos: &[V3], bones: &[Bone]) -> Weights {
    pos.iter().map(|&p| finish_top4(&distance_top4(p, bones))).collect()
}

/// Statistics of the last heat solve, for profiling and tests.
#[derive(Clone, Debug, Default)]
pub struct HeatStats {
    pub verts: usize,
    pub bones_solved: usize,
    /// sum over bones of the vertices in each bone's solve region
    pub region_verts: usize,
    pub max_iters: usize,
    pub total_iters: usize,
    /// vertices that saw no bone (weighted by diffusion only)
    pub hidden: usize,
}

/// Ordered f64 key for the Dijkstra heap (costs are never negative).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key(u64, u32);

/// Bone-heat weights (Baran & Popovic 2007, as in Blender's automatic weights).
///
/// Only bones with `active[b]` (the part's own bones) act as heat sources.
/// Every vertex is tied to its closest *visible* bone (by distance over flesh radius): the segment from the vertex to the bone
/// must stay inside the solid (`inside`) and leave the surface inward. Then, per bone b,
/// `(K + M H) w_b = M H p_b` is solved on the surface, where K is the (clamped) cotangent
/// Laplacian, M the lumped vertex area, H = 1/d^2 for the distance d to the closest visible bone
/// and p_b = 1 where b is that bone. Heat flows along the skin, so it does not jump across gaps
/// (inner thighs, leg vs belly). Each bone is solved only where its weight can reach (a Dijkstra
/// front scaled by the local bone distance), with Jacobi-preconditioned conjugate gradients.
/// Deterministic: fixed orders everywhere, no threads.
pub fn heat_weights(
    pos: &[V3],
    tri: &[[u32; 3]],
    nrm: &[V3],
    bones: &[Bone],
    active: &[bool],
    inside: &dyn Fn(V3) -> bool,
) -> (Weights, HeatStats) {
    heat_weights_with(pos, tri, nrm, bones, active, inside, DIRECT_MAX)
}

/// `heat_weights` with the size up to which the surface is solved directly (no patches).
fn heat_weights_with(
    pos: &[V3],
    tri: &[[u32; 3]],
    nrm: &[V3],
    bones: &[Bone],
    active: &[bool],
    inside: &dyn Fn(V3) -> bool,
    direct_max: usize,
) -> (Weights, HeatStats) {
    let n = pos.len();
    let mut stats = HeatStats { verts: n, ..Default::default() };
    if n == 0 || bones.is_empty() {
        return (auto_weights(pos, bones), stats);
    }
    let nb = bones.len();
    let mut bb = Aabb::EMPTY;
    for p in pos {
        bb.lo = bb.lo.min(*p);
        bb.hi = bb.hi.max(*p);
    }
    let dmin = (bb.size().len() * 1e-3).max(1e-9);

    // 1. closest visible bone(s) per vertex
    const NONE: u16 = u16::MAX;
    let mut src: Vec<[u16; 2]> = vec![[NONE, NONE]; n];
    let mut dist = vec![0f64; n]; // length scale for region growth: distance to the source bone (or the nearest)
    let mut h = vec![0f64; n];
    // (distance / flesh radius, bone, closest point, distance)
    let mut cand: Vec<(f64, u16, V3, f64)> = Vec::with_capacity(nb);
    for i in 0..n {
        let p = pos[i];
        cand.clear();
        for (bi, b) in bones.iter().enumerate() {
            if !active[bi] {
                continue;
            }
            let (d, t) = seg_dist(p, b.head, b.tail);
            let r = (b.r_head + (b.r_tail - b.r_head) * t).max(1e-6);
            cand.push((d / r, bi as u16, b.head.lerp(b.tail, t), d));
        }
        if cand.is_empty() {
            dist[i] = dmin;
            stats.hidden += 1;
            continue;
        }
        cand.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        dist[i] = cand.iter().map(|c| c.3).fold(f64::INFINITY, f64::min).max(dmin);
        let visible = |&(_, _, q, d): &(f64, u16, V3, f64)| -> bool {
            if d < 1e-12 {
                return true;
            }
            let dir = (q - p) / d;
            if nrm[i].dot(dir) > 0.3 {
                return false; // the bone is behind the surface
            }
            [0.2, 0.4, 0.6, 0.8].iter().all(|&t| inside(p.lerp(q, t)))
        };
        let mut found = None;
        for (k, c) in cand.iter().enumerate().take(6) {
            if visible(c) {
                found = Some(k);
                break;
            }
        }
        if let Some(k) = found {
            let d0 = cand[k].0;
            src[i][0] = cand[k].1;
            // an (almost) equally close visible bone shares the source: keeps left/right symmetry on the midline
            for c in cand.iter().skip(k + 1).take(3) {
                if c.0 <= d0 * (1.0 + 1e-6) + 1e-12 {
                    if visible(c) {
                        src[i][1] = c.1;
                        break;
                    }
                } else {
                    break;
                }
            }
            let d = cand[k].3.max(dmin);
            // the region growth must use the same length scale as H, or it cuts the heat off too early
            dist[i] = d;
            h[i] = HEAT_C / (d * d);
        } else {
            stats.hidden += 1;
        }
    }

    // 2. clamped cotangent Laplacian and lumped areas, then a coarse level for the solves
    let fine = Sys::cotan(pos, tri, &h, &dist);
    let pv = |i: usize, bi: u16| -> f64 {
        let s = src[i];
        if s[0] == bi || s[1] == bi {
            if s[1] == NONE {
                1.0
            } else {
                0.5
            }
        } else {
            0.0
        }
    };
    let mut best: Vec<[(u16, f64); 5]> = vec![[(0, 0.0); 5]; n];
    let mut scratch = Scratch::new(n);
    if n <= direct_max {
        // small mesh: solve on the surface itself
        for b in 0..nb {
            let bi = b as u16;
            let p: Vec<f64> = (0..n).map(|i| pv(i, bi)).collect();
            let rhs: Vec<f64> = (0..n).map(|i| fine.mh[i] * p[i]).collect();
            let region = fine.region(&p, &mut scratch);
            if region.is_empty() {
                continue;
            }
            let (x, it) = fine.pcg(&region, &rhs, &p, SOLVE_TOL, 2000, &mut scratch);
            stats.note(region.len(), it);
            for (li, &g) in region.iter().enumerate() {
                if x[li] > 1e-4 {
                    push_top(&mut best[g as usize], bi, x[li].min(1.0));
                }
            }
        }
    } else {
        // big mesh: solve on surface patches (aggregates), then refine on the surface
        let (agg, coarse) = fine.coarsen(pos);
        let nc = coarse.n;
        let mut cmass = vec![0f64; nc];
        for i in 0..n {
            cmass[agg[i] as usize] += fine.mass[i];
        }
        let mut cs = Scratch::new(nc);
        let mut x0 = vec![0f64; n];
        let mut rhs = vec![0f64; n];
        for b in 0..nb {
            let bi = b as u16;
            let mut rhs_c = vec![0f64; nc];
            let mut x0_c = vec![0f64; nc];
            for i in 0..n {
                let pi = pv(i, bi);
                if pi > 0.0 {
                    let a = agg[i] as usize;
                    rhs_c[a] += fine.mh[i] * pi;
                    x0_c[a] += fine.mass[i] * pi;
                }
            }
            for a in 0..nc {
                x0_c[a] /= cmass[a].max(1e-300);
            }
            // where the heat reaches is decided on the surface (patches can be wider than a thin limb's
            // decay length); the patch solve covers every patch touched
            let pf: Vec<f64> = (0..n).map(|i| pv(i, bi)).collect();
            let mut region_c: Vec<u32> = fine.region(&pf, &mut scratch).iter().map(|&g| agg[g as usize]).collect();
            region_c.sort_unstable();
            region_c.dedup();
            if region_c.is_empty() {
                continue;
            }
            let (xc, it) = coarse.pcg(&region_c, &rhs_c, &x0_c, SOLVE_TOL, 2000, &mut cs);
            // prolong (piecewise constant) onto the fine vertices of those patches
            let mut val_c = vec![f64::NAN; nc];
            for (li, &a) in region_c.iter().enumerate() {
                val_c[a as usize] = xc[li];
            }
            let region: Vec<u32> = (0..n as u32).filter(|&i| !val_c[agg[i as usize] as usize].is_nan()).collect();
            // refine on the surface, starting from the patch solution: only the patch-sized error is left,
            // which conjugate gradients removes in a few iterations
            for &g in &region {
                let g = g as usize;
                x0[g] = val_c[agg[g] as usize];
                rhs[g] = fine.mh[g] * pv(g, bi);
            }
            let (x, it_f) = fine.pcg(&region, &rhs, &x0, FINE_TOL, FINE_IT, &mut scratch);
            stats.note(region.len(), it + it_f);
            for (li, &g) in region.iter().enumerate() {
                if x[li] > 1e-4 {
                    push_top(&mut best[g as usize], bi, x[li].min(1.0));
                }
                x0[g as usize] = 0.0;
                rhs[g as usize] = 0.0;
            }
        }
    }

    // 5. top 4, normalised; a vertex no bone reached falls back to distance weights
    let w = (0..n)
        .map(|i| if best[i][0].1 > best[i][4].1 { finish_top5(&best[i]) } else { finish_top4(&distance_top4(pos[i], bones)) })
        .collect();
    (w, stats)
}

/// Meshes up to this many vertices are solved directly; bigger ones on patches of ~10 vertices.
const DIRECT_MAX: usize = 6000;
/// Relative residual for full solves, and for the surface refinement after a patch solve.
const SOLVE_TOL: f64 = 1e-5;
const FINE_TOL: f64 = 1e-3;
/// At most this many refinement iterations on the surface.
const FINE_IT: usize = 20;
/// Weights below ~1 % are dropped anyway; a bone's solve stops where its heat has decayed by e^-REACH.
const REACH: f64 = 5.0;

/// Heat source strength: H = HEAT_C / d^2. Baran uses 1, which spreads every bone over about its
/// own flesh radius; with only 4 influences per vertex that overlap leaves ripples, so joints are
/// kept a bit tighter (transition width ~ d / sqrt(HEAT_C)).
const HEAT_C: f64 = 3.0;
/// Influences below this share are faded out (continuously).
const HEAT_CUT: f64 = 0.03;

impl HeatStats {
    fn note(&mut self, region: usize, iters: usize) {
        self.bones_solved += 1;
        self.region_verts += region;
        self.max_iters = self.max_iters.max(iters);
        self.total_iters += iters;
    }
}

/// Reusable per-solve buffers.
struct Scratch {
    local: Vec<u32>,
    cost: Vec<f64>,
}

impl Scratch {
    fn new(n: usize) -> Scratch {
        Scratch { local: vec![u32::MAX; n], cost: vec![f64::INFINITY; n] }
    }
}

/// A screened Laplace system `(K + M H) x = rhs` on a graph: K as CSR off-diagonal weights (>= 0).
struct Sys {
    n: usize,
    start: Vec<u32>,
    col: Vec<u32>,
    val: Vec<f64>,
    /// edge length (for region growth)
    len: Vec<f64>,
    /// K's diagonal plus M H
    diag: Vec<f64>,
    mass: Vec<f64>,
    mh: Vec<f64>,
    /// distance to the nearest bone (region growth scale)
    dist: Vec<f64>,
}

impl Sys {
    fn from_rows(rows: Vec<Vec<(u32, f64, f64)>>, mass: Vec<f64>, mh: Vec<f64>, dist: Vec<f64>, kscale: f64) -> Sys {
        let n = rows.len();
        let mut start = Vec::with_capacity(n + 1);
        let (mut col, mut val, mut len) = (Vec::new(), Vec::new(), Vec::new());
        let mut diag = vec![0f64; n];
        start.push(0u32);
        for (i, mut r) in rows.into_iter().enumerate() {
            r.sort_by_key(|e| e.0);
            let mut k = 0;
            while k < r.len() {
                let (j, mut w, l) = (r[k].0, 0.0, r[k].2);
                while k < r.len() && r[k].0 == j {
                    w += r[k].1;
                    k += 1;
                }
                if j as usize == i {
                    continue;
                }
                let w = w * kscale;
                col.push(j);
                val.push(w);
                len.push(l);
                diag[i] += w;
            }
            start.push(col.len() as u32);
        }
        let avg = diag.iter().sum::<f64>() / n.max(1) as f64;
        for i in 0..n {
            // tiny regulariser: an isolated vertex that sees no bone stays solvable
            diag[i] += mh[i] + 1e-9 * avg.max(1e-30);
        }
        Sys { n, start, col, val, len, diag, mass, mh, dist }
    }

    /// Clamped cotangent Laplacian with lumped (one third of the triangle) vertex areas.
    fn cotan(pos: &[V3], tri: &[[u32; 3]], h: &[f64], dist: &[f64]) -> Sys {
        let n = pos.len();
        let mut mass = vec![0f64; n];
        let mut rows: Vec<Vec<(u32, f64, f64)>> = vec![Vec::new(); n];
        for t in tri {
            let v = [t[0] as usize, t[1] as usize, t[2] as usize];
            let area2 = (pos[v[1]] - pos[v[0]]).cross(pos[v[2]] - pos[v[0]]).len();
            for &k in &v {
                mass[k] += area2 / 6.0;
            }
            for e in 0..3 {
                // edge (v[e], v[e+1]) is opposite v[e+2]
                let (i, j, o) = (v[e], v[(e + 1) % 3], v[(e + 2) % 3]);
                let (u, w) = (pos[i] - pos[o], pos[j] - pos[o]);
                let cr = u.cross(w).len();
                let cot = if cr > 1e-30 { u.dot(w) / cr } else { 0.0 };
                let l = (pos[j] - pos[i]).len();
                rows[i].push((j as u32, 0.5 * cot, l));
                rows[j].push((i as u32, 0.5 * cot, l));
            }
        }
        let mut s = Sys::from_rows(rows, mass, vec![0.0; n], dist.to_vec(), 1.0);
        // clamp each edge to >= 0 (keeps K positive semi-definite on poor triangles), rebuild the diagonal
        for i in 0..n {
            let mut d = 0.0;
            for e in s.start[i] as usize..s.start[i + 1] as usize {
                s.val[e] = s.val[e].clamp(0.0, 50.0);
                d += s.val[e];
            }
            s.mh[i] = s.mass[i] * h[i];
            s.diag[i] = d + s.mh[i];
        }
        let avg = s.diag.iter().sum::<f64>() / n.max(1) as f64;
        for d in s.diag.iter_mut() {
            *d += 1e-9 * avg.max(1e-30);
        }
        s
    }

    /// Surface patches of about 2 rings (greedy, in vertex order) and the Galerkin system on them.
    /// Piecewise-constant aggregation makes K too stiff by about the patch size, so K is rescaled
    /// to give linear functions the same energy as on the fine mesh.
    fn coarsen(&self, pos: &[V3]) -> (Vec<u32>, Sys) {
        let n = self.n;
        let mut agg = vec![u32::MAX; n];
        let mut na = 0u32;
        let mut front = Vec::new();
        for s in 0..n {
            if agg[s] != u32::MAX {
                continue;
            }
            // only seed where no neighbour is taken yet, so patches stay roundish
            if (self.start[s]..self.start[s + 1]).any(|e| agg[self.col[e as usize] as usize] != u32::MAX) {
                continue;
            }
            agg[s] = na;
            front.clear();
            front.push(s);
            for _ring in 0..2 {
                let cur = std::mem::take(&mut front);
                for &i in &cur {
                    for e in self.start[i] as usize..self.start[i + 1] as usize {
                        let j = self.col[e] as usize;
                        if agg[j] == u32::MAX {
                            agg[j] = na;
                            front.push(j);
                        }
                    }
                }
            }
            na += 1;
        }
        // leftovers join the neighbouring patch with the strongest connection
        loop {
            let mut changed = false;
            let mut any = false;
            for i in 0..n {
                if agg[i] != u32::MAX {
                    continue;
                }
                any = true;
                let mut bestw = (-1.0, u32::MAX);
                for e in self.start[i] as usize..self.start[i + 1] as usize {
                    let a = agg[self.col[e] as usize];
                    if a != u32::MAX && self.val[e] > bestw.0 {
                        bestw = (self.val[e], a);
                    }
                }
                if bestw.1 != u32::MAX {
                    agg[i] = bestw.1;
                    changed = true;
                }
            }
            if !any {
                break;
            }
            if !changed {
                // a vertex with no neighbours at all: its own patch
                for a in agg.iter_mut() {
                    if *a == u32::MAX {
                        *a = na;
                        na += 1;
                    }
                }
                break;
            }
        }
        let nc = na as usize;
        let mut mass = vec![0f64; nc];
        let mut mh = vec![0f64; nc];
        let mut cen = vec![V3::ZERO; nc];
        let mut dsum = vec![0f64; nc];
        for i in 0..n {
            let a = agg[i] as usize;
            mass[a] += self.mass[i];
            mh[a] += self.mh[i];
            cen[a] += pos[i] * self.mass[i];
            dsum[a] += self.dist[i] * self.mass[i];
        }
        for a in 0..nc {
            let m = mass[a].max(1e-300);
            cen[a] = cen[a] / m;
            dsum[a] /= m;
        }
        let mut rows: Vec<Vec<(u32, f64, f64)>> = vec![Vec::new(); nc];
        for i in 0..n {
            let a = agg[i];
            for e in self.start[i] as usize..self.start[i + 1] as usize {
                let b = agg[self.col[e] as usize];
                if a != b {
                    rows[a as usize].push((b, self.val[e], (cen[b as usize] - cen[a as usize]).len()));
                }
            }
        }
        // energy of x, y and z on both levels
        let (mut ef, mut ec) = (0.0, 0.0);
        for i in 0..n {
            for e in self.start[i] as usize..self.start[i + 1] as usize {
                ef += self.val[e] * (pos[self.col[e] as usize] - pos[i]).len2();
            }
        }
        for (a, r) in rows.iter().enumerate() {
            for &(b, w, _) in r {
                ec += w * (cen[b as usize] - cen[a]).len2();
            }
        }
        let kscale = if ec > 0.0 { ef / ec } else { 1.0 };
        (agg, Sys::from_rows(rows, mass, mh, dsum, kscale))
    }

    /// Vertices a bone's heat can reach: Dijkstra from its sources (x0 > 0), cost = length / bone distance.
    fn region(&self, x0: &[f64], s: &mut Scratch) -> Vec<u32> {
        let mut heap = std::collections::BinaryHeap::new();
        for i in 0..self.n {
            if x0[i] > 0.0 {
                s.cost[i] = 0.0;
                heap.push(std::cmp::Reverse(Key(0f64.to_bits(), i as u32)));
            }
        }
        let mut region = Vec::new();
        let mut touched = Vec::new();
        while let Some(std::cmp::Reverse(Key(cb, i))) = heap.pop() {
            let i = i as usize;
            let c = f64::from_bits(cb);
            if s.local[i] != u32::MAX || c > s.cost[i] {
                continue;
            }
            s.local[i] = 0;
            region.push(i as u32);
            for e in self.start[i] as usize..self.start[i + 1] as usize {
                let j = self.col[e] as usize;
                let nc = c + self.len[e] * 2.0 * HEAT_C.sqrt() / (self.dist[i] + self.dist[j]);
                if nc <= REACH && nc < s.cost[j] {
                    if s.cost[j].is_infinite() {
                        touched.push(j as u32);
                    }
                    s.cost[j] = nc;
                    heap.push(std::cmp::Reverse(Key(nc.to_bits(), j as u32)));
                }
            }
        }
        for &i in region.iter().chain(touched.iter()) {
            s.local[i as usize] = u32::MAX;
            s.cost[i as usize] = f64::INFINITY;
        }
        region.sort_unstable();
        region
    }

    /// Jacobi-preconditioned conjugate gradients on a region (x = 0 outside). Returns x and iterations.
    fn pcg(&self, region: &[u32], rhs_all: &[f64], x0_all: &[f64], tol: f64, max_it: usize, s: &mut Scratch) -> (Vec<f64>, usize) {
        let m = region.len();
        for (li, &g) in region.iter().enumerate() {
            s.local[g as usize] = li as u32;
        }
        let mut lstart = Vec::with_capacity(m + 1);
        let (mut lcol, mut lval) = (Vec::new(), Vec::new());
        lstart.push(0u32);
        for &g in region {
            let g = g as usize;
            for e in self.start[g] as usize..self.start[g + 1] as usize {
                let l = s.local[self.col[e] as usize];
                if l != u32::MAX && self.val[e] != 0.0 {
                    lcol.push(l);
                    lval.push(self.val[e]);
                }
            }
            lstart.push(lcol.len() as u32);
        }
        for &g in region {
            s.local[g as usize] = u32::MAX;
        }
        let ldiag: Vec<f64> = region.iter().map(|&g| self.diag[g as usize]).collect();
        let rhs: Vec<f64> = region.iter().map(|&g| rhs_all[g as usize]).collect();
        let mut x: Vec<f64> = region.iter().map(|&g| x0_all[g as usize]).collect();
        let matvec = |x: &[f64], y: &mut [f64]| {
            for i in 0..m {
                let mut acc = ldiag[i] * x[i];
                for k in lstart[i] as usize..lstart[i + 1] as usize {
                    acc -= lval[k] * x[lcol[k] as usize];
                }
                y[i] = acc;
            }
        };
        let mut r = vec![0f64; m];
        matvec(&x, &mut r);
        for i in 0..m {
            r[i] = rhs[i] - r[i];
        }
        let bnorm2 = rhs.iter().map(|v| v * v).sum::<f64>().max(1e-300);
        let mut z: Vec<f64> = (0..m).map(|i| r[i] / ldiag[i]).collect();
        let mut pd = z.clone();
        let mut ap = vec![0f64; m];
        let mut rz: f64 = (0..m).map(|i| r[i] * z[i]).sum();
        let mut it = 0;
        while it < max_it {
            let rn2: f64 = r.iter().map(|v| v * v).sum();
            if rn2 <= tol * tol * bnorm2 {
                break;
            }
            matvec(&pd, &mut ap);
            let pap: f64 = (0..m).map(|i| pd[i] * ap[i]).sum();
            if pap <= 0.0 {
                break;
            }
            let alpha = rz / pap;
            for i in 0..m {
                x[i] += alpha * pd[i];
                r[i] -= alpha * ap[i];
                z[i] = r[i] / ldiag[i];
            }
            let rz_new: f64 = (0..m).map(|i| r[i] * z[i]).sum();
            let beta = rz_new / rz;
            rz = rz_new;
            for i in 0..m {
                pd[i] = z[i] + beta * pd[i];
            }
            it += 1;
        }
        (x, it)
    }
}

/// Copy weights from the nearest vertex of a skinned source mesh (uniform grid lookup).
pub fn transfer_weights(pos: &[V3], src_pos: &[V3], src_w: &Weights) -> Weights {
    if src_pos.is_empty() {
        return vec![[(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]; pos.len()];
    }
    let mut b = Aabb::EMPTY;
    for p in src_pos {
        b.lo = b.lo.min(*p);
        b.hi = b.hi.max(*p);
    }
    let cell = (b.size().max_elem() / 64.0).max(1e-6);
    let dims = |s: f64| ((s / cell) as usize + 1).min(512);
    let (nx, ny, nz) = (dims(b.size().x), dims(b.size().y), dims(b.size().z));
    let key = |p: V3| -> (usize, usize, usize) {
        let q = (p - b.lo) / cell;
        ((q.x.max(0.0) as usize).min(nx - 1), (q.y.max(0.0) as usize).min(ny - 1), (q.z.max(0.0) as usize).min(nz - 1))
    };
    let mut grid: HashMap<(usize, usize, usize), Vec<u32>> = HashMap::new();
    for (i, p) in src_pos.iter().enumerate() {
        grid.entry(key(*p)).or_default().push(i as u32);
    }
    pos.iter()
        .map(|&p| {
            let (cx, cy, cz) = key(p);
            let mut best = (f64::INFINITY, 0usize);
            let mut r = 0usize;
            loop {
                for x in cx.saturating_sub(r)..=(cx + r).min(nx - 1) {
                    for y in cy.saturating_sub(r)..=(cy + r).min(ny - 1) {
                        for z in cz.saturating_sub(r)..=(cz + r).min(nz - 1) {
                            let on_shell = x + r == cx || x == cx + r || y + r == cy || y == cy + r || z + r == cz || z == cz + r;
                            if r > 0 && !on_shell {
                                continue;
                            }
                            if let Some(l) = grid.get(&(x, y, z)) {
                                for &i in l {
                                    let d = (src_pos[i as usize] - p).len2();
                                    if d < best.0 {
                                        best = (d, i as usize);
                                    }
                                }
                            }
                        }
                    }
                }
                // a hit within r cells is exact once the shell distance exceeds it
                if best.0.is_finite() && best.0.sqrt() <= r as f64 * cell {
                    break;
                }
                r += 1;
                if r > nx.max(ny).max(nz) {
                    break;
                }
            }
            src_w[best.1]
        })
        .collect()
}

pub fn rigid_weights(n: usize, bone: u16) -> Weights {
    vec![[(bone, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]; n]
}

/// World transform of every bone for a set of local rotations (degrees, about the bone head).
pub fn pose_transforms(bones: &[Bone], rots: &[(String, V3)]) -> Vec<Affine> {
    let idx: HashMap<&str, usize> = bones.iter().enumerate().map(|(i, b)| (b.name.as_str(), i)).collect();
    let mut out: Vec<Option<Affine>> = vec![None; bones.len()];
    fn get(i: usize, bones: &[Bone], idx: &HashMap<&str, usize>, rots: &[(String, V3)], out: &mut Vec<Option<Affine>>) -> Affine {
        if let Some(a) = out[i] {
            return a;
        }
        let b = &bones[i];
        let parent = match b.parent.as_ref().and_then(|p| idx.get(p.as_str())) {
            Some(&pi) if pi != i => get(pi, bones, idx, rots, out),
            _ => Affine::IDENTITY,
        };
        let r = rots.iter().find(|(n, _)| *n == b.name).map(|(_, r)| M3::euler_deg(*r)).unwrap_or(M3::IDENTITY);
        // local: rotate about the rest head
        let local = Affine { m: r, t: b.head - r.mul_v(b.head) };
        let a = parent.then_after(&local);
        out[i] = Some(a);
        a
    }
    (0..bones.len()).map(|i| get(i, bones, &idx, rots, &mut out)).collect()
}

/// Linear blend skinning of positions.
pub fn skin(pos: &[V3], w: &Weights, xf: &[Affine]) -> Vec<V3> {
    pos.iter()
        .zip(w.iter())
        .map(|(&p, ws)| {
            let mut acc = V3::ZERO;
            for &(b, wt) in ws {
                if wt > 0.0 {
                    acc += xf[b as usize].apply(p) * wt as f64;
                }
            }
            acc
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn swap() {
        assert_eq!(swap_side("leg_l").as_deref(), Some("leg_r"));
        assert_eq!(swap_side("Arm.R").as_deref(), Some("Arm.L"));
        assert_eq!(swap_side("spine"), None);
    }
    #[test]
    fn mirror_of_symmetric_bones_adds_nothing() {
        let b =
            |n: &str, y: f64| Bone { name: n.into(), head: v3(0.0, y, 1.0), tail: v3(0.0, y, 0.0), parent: None, r_head: 0.1, r_tail: 0.1 };
        let once = mirror_bones(&[b("leg_l", 0.2)], 1);
        assert_eq!(once.len(), 2);
        let twice = mirror_bones(&once, 1);
        assert_eq!(twice.len(), 2);
        assert_eq!(WeightMode::parse("heat"), Ok(WeightMode::Heat));
        assert!(WeightMode::parse("hot").is_err());
    }

    #[test]
    fn top4_cut_is_continuous() {
        // a bone crossing from 4th to 5th place fades to 0 instead of jumping
        let a = finish_top5(&[(0, 0.5), (1, 0.2), (2, 0.15), (3, 0.0751), (4, 0.075)]);
        assert!(a[3].1 < 0.001, "{a:?}");
        let s: f32 = a.iter().map(|e| e.1).sum();
        assert!((s - 1.0).abs() < 1e-6);
    }

    /// Patch solve + surface relaxation agrees with the direct surface solve.
    #[test]
    fn patch_solve_matches_direct_solve() {
        let src = r#"
resolution(0.03)
torso = chain([(-0.6, 0, 1, 0.3), (0, 0, 1, 0.32), (0.6, 0, 1.05, 0.28)], name="spine")
leg = chain([(0.45, 0.18, 0.95, 0.12), (0.45, 0.18, 0.5, 0.08), (0.45, 0.18, 0.06, 0.06)], name="leg_l", parent="spine_2")
body = blend(0.06, torso, leg) | fold(y) | rig(weights="distance")
"#;
        let s = crate::eval(src, &crate::BuildOpts { strict: true, voxel_scale: 1.0, ..Default::default() }).unwrap();
        let p = &s.parts[0];
        let n = p.mesh.pos.len();
        assert!(n > 3000, "{n}");
        let node = p.shape.node.clone();
        let tol = 0.25 * p.voxel;
        let inside = move |q: V3| node.eval(q, tol) < tol;
        let active = vec![true; s.bones.len()];
        let (wd, sd) = heat_weights_with(&p.mesh.pos, &p.mesh.tri, &p.nrm, &s.bones, &active, &inside, usize::MAX);
        let (wp, sp) = heat_weights_with(&p.mesh.pos, &p.mesh.tri, &p.nrm, &s.bones, &active, &inside, 0);
        assert!(sp.total_iters < sd.total_iters, "{sp:?} vs {sd:?}");
        let dense = |w: &[(u16, f32); 4], b: usize| w.iter().filter(|e| e.0 as usize == b).map(|e| e.1).sum::<f32>();
        let mut worst = 0f32;
        let mut mean = 0f32;
        for i in 0..n {
            for b in 0..s.bones.len() {
                let d = (dense(&wd[i], b) - dense(&wp[i], b)).abs();
                worst = worst.max(d);
                mean += d;
            }
        }
        mean /= (n * s.bones.len()) as f32;
        eprintln!("patch vs direct: mean {mean} worst {worst}");
        assert!(mean < 0.01 && worst < 0.2, "mean {mean} worst {worst}");
    }

    #[test]
    fn pose_rotates_child_with_parent() {
        let bones = vec![
            Bone { name: "a".into(), head: V3::ZERO, tail: v3(0.0, 0.0, 1.0), parent: None, r_head: 0.1, r_tail: 0.1 },
            Bone { name: "b".into(), head: v3(0.0, 0.0, 1.0), tail: v3(0.0, 0.0, 2.0), parent: Some("a".into()), r_head: 0.1, r_tail: 0.1 },
        ];
        let xf = pose_transforms(&bones, &[("a".into(), v3(0.0, 90.0, 0.0))]);
        let tip = xf[1].apply(v3(0.0, 0.0, 2.0));
        assert!((tip - v3(2.0, 0.0, 0.0)).len() < 1e-9, "{tip:?}");
    }
}
