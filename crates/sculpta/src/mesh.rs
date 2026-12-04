//! Meshing: sparse marching tetrahedra (always manifold and watertight for a closed field),
//! projection onto the surface, smoothing, normals and topology checks.

use crate::field::Node;
use crate::math::*;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub pos: Vec<V3>,
    pub tri: Vec<[u32; 3]>,
    pub col: Vec<V3>,
}

/// Kuhn triangulation of the unit cube: 6 tets around the main diagonal 0-7.
/// Corner index bits: 1 = +x, 2 = +y, 4 = +z. Neighbouring cells split shared faces the same way.
const TETS: [[usize; 4]; 6] = [[0, 1, 3, 7], [0, 1, 5, 7], [0, 2, 3, 7], [0, 2, 6, 7], [0, 4, 5, 7], [0, 4, 6, 7]];
const BLOCK: usize = 8;

pub struct MeshOpts {
    pub voxel: f64,
    pub project_iters: usize,
    pub smooth_iters: usize,
}

impl Default for MeshOpts {
    fn default() -> Self {
        MeshOpts { voxel: 0.01, project_iters: 3, smooth_iters: 4 }
    }
}

/// Sub-blocks of a block (of 2 * SUB, then SUB cells) are tested on their own before their
/// corners are evaluated.
const SUB: usize = 2;

/// Multiplicative hasher for the edge-vertex map (keys are already well spread grid ids).
/// Only lookups go through the map, never iteration, so the output does not depend on it.
#[derive(Default, Clone, Copy)]
struct EdgeHasher(u64);

impl std::hash::Hasher for EdgeHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    #[inline]
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0 ^ x).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }
}

type EdgeMap = HashMap<u64, u32, std::hash::BuildHasherDefault<EdgeHasher>>;

/// Turn a field into a triangle mesh with spacing `voxel`.
pub fn polygonize(root: &Node, voxel: f64) -> Mesh {
    let h = voxel;
    let b = root.bounds.grow(2.0 * h);
    if b.is_empty() || !b.size().is_finite() {
        return Mesh::default();
    }
    let n = |s: f64| ((s / h).ceil() as usize).max(1);
    let (cx, cy, cz) = (n(b.size().x), n(b.size().y), n(b.size().z));
    let (px, py) = (cx + 1, cy + 1);
    let origin = b.lo;
    let gid = |i: usize, j: usize, k: usize| -> u64 { (i + j * px + k * px * py) as u64 };
    let gpos = |i: usize, j: usize, k: usize| origin + v3(i as f64 * h, j as f64 * h, k as f64 * h);

    let mut mesh = Mesh::default();
    let mut edge_vert = EdgeMap::default();
    let bs = BLOCK;
    let half_diag = (3.0f64).sqrt() * (bs as f64) * h * 0.5;
    let safety = 1.25 * half_diag + 2.0 * h;
    // strokes (flatten, grab, ...) and lofts can change faster than true distance, so the
    // small-block skips use a wider margin than the 1.25 a pure distance field would need
    let sub_safety = 2.5 * (3.0f64).sqrt() * (SUB as f64) * h * 0.5 + 2.0 * h;
    let quad_safety = 2.5 * (3.0f64).sqrt() * (2 * SUB) as f64 * h * 0.5 + 2.0 * h;
    let lim = 2.0 * h;
    let side = bs + 1;
    let vi = |a: usize, b: usize, c: usize| a + b * side + c * side * side;
    // corner values of the blocks in this z layer and the previous one, so shared block faces are
    // evaluated once (NaN = not evaluated)
    let (nbx, nby) = (cx.div_ceil(bs), cy.div_ceil(bs));
    let mut layers: [Vec<Option<Vec<f64>>>; 2] = [vec![None; nbx * nby], vec![None; nbx * nby]];
    let mut pool: Vec<Vec<f64>> = Vec::new();
    let mut subs: Vec<(usize, usize, usize, usize, usize, usize)> = Vec::with_capacity(8);

    for (bkn, bk) in (0..cz).step_by(bs).enumerate() {
        let (cur, prev) = (bkn & 1, (bkn + 1) & 1);
        for slot in layers[cur].iter_mut() {
            if let Some(v) = slot.take() {
                pool.push(v);
            }
        }
        for (bjn, bj) in (0..cy).step_by(bs).enumerate() {
            for (bin, bi) in (0..cx).step_by(bs).enumerate() {
                let (ei, ej, ek) = ((bi + bs).min(cx), (bj + bs).min(cy), (bk + bs).min(cz));
                let centre = (gpos(bi, bj, bk) + gpos(ei, ej, ek)) * 0.5;
                let v = root.eval(centre, safety);
                if v.abs() > safety {
                    continue;
                }
                let slot = bin + bjn * nbx;
                let mut vals = pool.pop().unwrap_or_else(|| vec![0.0; side * side * side]);
                vals.fill(f64::NAN);
                let (na, nb, nc) = (ei - bi, ej - bj, ek - bk);
                // borrow the faces shared with the -x, -y and -z neighbours
                if bin > 0 {
                    if let Some(o) = &layers[cur][slot - 1] {
                        for c in 0..=nc {
                            for bb in 0..=nb {
                                vals[vi(0, bb, c)] = o[vi(bs, bb, c)];
                            }
                        }
                    }
                }
                if bjn > 0 {
                    if let Some(o) = &layers[cur][slot - nbx] {
                        for c in 0..=nc {
                            for a in 0..=na {
                                vals[vi(a, 0, c)] = o[vi(a, bs, c)];
                            }
                        }
                    }
                }
                if bkn > 0 {
                    if let Some(o) = &layers[prev][slot] {
                        for bb in 0..=nb {
                            for a in 0..=na {
                                vals[vi(a, bb, 0)] = o[vi(a, bb, bs)];
                            }
                        }
                    }
                }
                // Test sub-blocks of 4 and then 2 cells on their own and evaluate only the corners
                // the surface can be near. A full sub-block's centre is a grid point inside this
                // block, so its value is kept as that corner's value.
                let probe = |vals: &mut [f64], r: [usize; 6], safety: f64| -> bool {
                    let [sa, sb, sc, ea, eb, ec] = r;
                    let centre = (gpos(bi + sa, bj + sb, bk + sc) + gpos(bi + ea, bj + eb, bk + ec)) * 0.5;
                    let mut v = root.eval(centre, safety);
                    let full = (ea - sa) % 2 == 0 && (eb - sb) % 2 == 0 && (ec - sc) % 2 == 0;
                    if full {
                        let x = &mut vals[vi((sa + ea) / 2, (sb + eb) / 2, (sc + ec) / 2)];
                        if x.is_nan() {
                            if v == 0.0 {
                                v = 1e-12;
                            }
                            *x = v;
                        }
                    }
                    v.abs() <= safety
                };
                subs.clear();
                for qc in (0..nc).step_by(2 * SUB) {
                    for qb in (0..nb).step_by(2 * SUB) {
                        for qa in (0..na).step_by(2 * SUB) {
                            let (qea, qeb, qec) = ((qa + 2 * SUB).min(na), (qb + 2 * SUB).min(nb), (qc + 2 * SUB).min(nc));
                            if !probe(&mut vals, [qa, qb, qc, qea, qeb, qec], quad_safety) {
                                continue;
                            }
                            for sc in (qc..qec).step_by(SUB) {
                                for sb in (qb..qeb).step_by(SUB) {
                                    for sa in (qa..qea).step_by(SUB) {
                                        let (ea, eb, ec) = ((sa + SUB).min(qea), (sb + SUB).min(qeb), (sc + SUB).min(qec));
                                        if !probe(&mut vals, [sa, sb, sc, ea, eb, ec], sub_safety) {
                                            continue;
                                        }
                                        for c in sc..=ec {
                                            for bb in sb..=eb {
                                                for a in sa..=ea {
                                                    let x = &mut vals[vi(a, bb, c)];
                                                    if x.is_nan() {
                                                        let mut f = root.eval(gpos(bi + a, bj + bb, bk + c), lim);
                                                        if f == 0.0 {
                                                            f = 1e-12;
                                                        }
                                                        *x = f;
                                                    }
                                                }
                                            }
                                        }
                                        subs.push((sa, sb, sc, ea, eb, ec));
                                    }
                                }
                            }
                        }
                    }
                }
                for &(sa, sb, sc, ea, eb, ec) in &subs {
                    for c in sc..ec {
                        for bb in sb..eb {
                            for a in sa..ea {
                                let mut cv = [0.0f64; 8];
                                let mut any_in = false;
                                let mut any_out = false;
                                for (corner, f) in cv.iter_mut().enumerate() {
                                    let (dx, dy, dz) = (corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
                                    *f = vals[vi(a + dx, bb + dy, c + dz)];
                                    if *f < 0.0 {
                                        any_in = true
                                    } else {
                                        any_out = true
                                    }
                                }
                                if !(any_in && any_out) {
                                    continue;
                                }
                                let mut ids = [0u64; 8];
                                let mut ps = [V3::ZERO; 8];
                                for corner in 0..8 {
                                    let (dx, dy, dz) = (corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
                                    let (gi, gj, gk) = (bi + a + dx, bj + bb + dy, bk + c + dz);
                                    ids[corner] = gid(gi, gj, gk);
                                    ps[corner] = gpos(gi, gj, gk);
                                }
                                for t in &TETS {
                                    tet(&mut mesh, &mut edge_vert, t, &cv, &ids, &ps);
                                }
                            }
                        }
                    }
                }
                layers[cur][slot] = Some(vals);
            }
        }
    }
    mesh
}

fn tet(mesh: &mut Mesh, ev: &mut EdgeMap, t: &[usize; 4], cv: &[f64; 8], ids: &[u64; 8], ps: &[V3; 8]) {
    let mut ins = [0usize; 4];
    let mut outs = [0usize; 4];
    let (mut ni, mut no) = (0, 0);
    for &c in t {
        if cv[c] < 0.0 {
            ins[ni] = c;
            ni += 1;
        } else {
            outs[no] = c;
            no += 1;
        }
    }
    if ni == 0 || no == 0 {
        return;
    }
    let mut vert = |a: usize, b: usize| -> u32 {
        let (ka, kb) = (ids[a], ids[b]);
        // every Kuhn edge joins a corner to one whose offset is a 0/1 vector: key it by the lower
        // grid point and that offset
        let key = ka.min(kb) * 8 + (a ^ b) as u64;
        if let Some(&i) = ev.get(&key) {
            return i;
        }
        // interpolate from the lower id so both cells compute the identical point
        let (a, b) = if ka < kb { (a, b) } else { (b, a) };
        let (fa, fb) = (cv[a], cv[b]);
        let tt = clamp(fa / (fa - fb), 0.0, 1.0);
        let p = ps[a].lerp(ps[b], tt);
        let i = mesh.pos.len() as u32;
        mesh.pos.push(p);
        ev.insert(key, i);
        i
    };
    // Orientation from the grid corners only (exact, never fooled by slivers): triangles face
    // from inside corners toward outside corners.
    let emit = |mesh: &mut Mesh, a: u32, b: u32, c: u32, keep: bool| {
        if a == b || b == c || a == c {
            return;
        }
        if keep {
            mesh.tri.push([a, b, c]);
        } else {
            mesh.tri.push([a, c, b]);
        }
    };
    match ni {
        1 | 3 => {
            let (lone, others): (usize, [usize; 3]) =
                if ni == 1 { (ins[0], [outs[0], outs[1], outs[2]]) } else { (outs[0], [ins[0], ins[1], ins[2]]) };
            let (pa, pb, pc, pl) = (ps[others[0]], ps[others[1]], ps[others[2]], ps[lone]);
            let side = (pb - pa).cross(pc - pa).dot(pl - pa);
            // inside lone corner: normal must point away from it (side < 0 keeps order)
            let keep = if ni == 1 { side < 0.0 } else { side > 0.0 };
            let a = vert(lone, others[0]);
            let b = vert(lone, others[1]);
            let c = vert(lone, others[2]);
            emit(mesh, a, b, c, keep);
        }
        _ => {
            let (i0, i1, o0, o1) = (ins[0], ins[1], outs[0], outs[1]);
            let sign = (ps[o1] - ps[o0]).cross(ps[i1] - ps[i0]).dot(ps[o0] - ps[i0]);
            let keep = sign > 0.0;
            let e00 = vert(i0, o0);
            let e01 = vert(i0, o1);
            let e11 = vert(i1, o1);
            let e10 = vert(i1, o0);
            emit(mesh, e00, e01, e11, keep);
            emit(mesh, e00, e11, e10, keep);
        }
    }
}

impl Mesh {
    pub fn is_empty(&self) -> bool {
        self.tri.is_empty()
    }

    /// Drop unused vertices and degenerate (repeated-index) triangles, keeping order.
    pub fn compact(&mut self) {
        self.tri.retain(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]);
        let mut map = vec![u32::MAX; self.pos.len()];
        let mut pos = Vec::new();
        let mut col = Vec::new();
        for t in self.tri.iter_mut() {
            for v in t.iter_mut() {
                let o = *v as usize;
                if map[o] == u32::MAX {
                    map[o] = pos.len() as u32;
                    pos.push(self.pos[o]);
                    if !self.col.is_empty() {
                        col.push(self.col[o]);
                    }
                }
                *v = map[o];
            }
        }
        self.pos = pos;
        self.col = col;
    }

    /// Move vertices onto the zero set with a few Newton steps. The gradient is taken once per
    /// vertex and reused (chord steps): the field is a distance field near the surface, so its
    /// gradient barely changes over the sub-voxel distances moved here.
    pub fn project(&mut self, f: &Node, h: f64, iters: usize) {
        let mut grads = vec![V3::ZERO; self.pos.len()];
        self.chord_steps(f, h, iters, &mut grads);
    }

    /// Projection for repeated smooth-and-project rounds, where vertices move only slightly.
    /// The first call steps along the vertex normals and measures the field's slope there with
    /// a secant (2 evaluations instead of the 5 a gradient plus one Newton step take; vertices
    /// where that looks unreliable fall back to the gradient). The direction and slope are kept
    /// in `grads` and reused by later calls.
    pub fn project_cached(&mut self, f: &Node, h: f64, iters: usize, grads: &mut Vec<V3>) {
        if grads.len() != self.pos.len() {
            let lim = 4.0 * h;
            let tol = 1e-4 * h.max(1e-9);
            let nrm = self.vertex_normals();
            grads.clear();
            grads.resize(self.pos.len(), V3::ZERO);
            for ((p, gc), d) in self.pos.iter_mut().zip(grads.iter_mut()).zip(nrm) {
                let v0 = f.eval(*p, lim);
                if v0.abs() < tol || v0 > lim {
                    continue;
                }
                let delta = v0.clamp(-h, h);
                let p1 = *p - d * delta;
                let v1 = f.eval(p1, lim);
                let slope = (v0 - v1) / delta;
                if slope.is_finite() && slope > 0.2 && slope < 5.0 {
                    *gc = d * slope;
                    *p = p1 - d * (v1 / slope).clamp(-h, h);
                }
            }
            // vertices whose direction is still unknown take the gradient
            let mut rest: Vec<V3> = grads.iter().map(|g| if g.len2() < 1e-12 { V3::ZERO } else { V3::splat(f64::NAN) }).collect();
            self.chord_steps(f, h, iters, &mut rest);
            for (g, r) in grads.iter_mut().zip(rest) {
                if !r.x.is_nan() {
                    *g = r;
                }
            }
            return;
        }
        self.chord_steps(f, h, iters, grads);
    }

    /// Newton steps with each vertex's gradient taken once (or given in `grads`); vertices whose
    /// entry is NaN are left alone.
    fn chord_steps(&mut self, f: &Node, h: f64, iters: usize, grads: &mut [V3]) {
        let gh = h * 0.25;
        let lim = 4.0 * h;
        let tol = 1e-4 * h.max(1e-9);
        for (p, gc) in self.pos.iter_mut().zip(grads.iter_mut()) {
            if gc.x.is_nan() {
                continue;
            }
            for _ in 0..iters {
                let v = f.eval(*p, lim);
                if v.abs() < tol || v > lim {
                    break;
                }
                if gc.len2() < 1e-12 {
                    *gc = f.grad(*p, gh, v.abs());
                    if gc.len2() < 1e-12 {
                        break;
                    }
                }
                let mut step = *gc * (v / gc.len2());
                let sl = step.len();
                if sl > h {
                    step = step * (h / sl);
                }
                *p -= step;
            }
        }
    }

    /// Vertex neighbour lists (sorted, deduplicated).
    pub fn neighbours(&self) -> Vec<Vec<u32>> {
        let mut nb: Vec<Vec<u32>> = vec![Vec::new(); self.pos.len()];
        for t in &self.tri {
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                nb[a as usize].push(b);
                nb[b as usize].push(a);
            }
        }
        for l in nb.iter_mut() {
            l.sort_unstable();
            l.dedup();
        }
        nb
    }

    /// Vertex neighbours in one flat array: the neighbours of v are `adj[off[v]..off[v + 1]]`
    /// (sorted, deduplicated).
    fn neighbours_flat(&self) -> (Vec<u32>, Vec<u32>) {
        let n = self.pos.len();
        let mut off = vec![0u32; n + 1];
        for t in &self.tri {
            for &v in t {
                off[v as usize + 1] += 2;
            }
        }
        for i in 0..n {
            off[i + 1] += off[i];
        }
        let mut fill = off.clone();
        let mut adj = vec![0u32; off[n] as usize];
        for t in &self.tri {
            for i in 0..3 {
                let (a, b) = (t[i] as usize, t[(i + 1) % 3] as usize);
                adj[fill[a] as usize] = b as u32;
                fill[a] += 1;
                adj[fill[b] as usize] = a as u32;
                fill[b] += 1;
            }
        }
        // sort and dedup each list, then close the gaps
        let mut w = 0usize;
        let mut start = 0usize;
        for v in 0..n {
            let end = off[v + 1] as usize;
            let l = &mut adj[start..end];
            l.sort_unstable();
            let mut k = 0;
            for i in 0..l.len() {
                if i == 0 || l[i] != l[i - 1] {
                    l[k] = l[i];
                    k += 1;
                }
            }
            adj.copy_within(start..start + k, w);
            start = end;
            off[v] = w as u32;
            w += k;
        }
        off[n] = w as u32;
        adj.truncate(w);
        (off, adj)
    }

    /// Taubin smoothing (shrink-free). `weight` (0..1 per vertex) limits where it applies.
    pub fn taubin(&mut self, iters: usize, weight: Option<&[f64]>) {
        let (off, adj) = self.neighbours_flat();
        let mut old = self.pos.clone();
        for _ in 0..iters {
            for &fac in &[0.5f64, -0.53] {
                old.copy_from_slice(&self.pos);
                for (i, p) in self.pos.iter_mut().enumerate() {
                    let l = &adj[off[i] as usize..off[i + 1] as usize];
                    if l.is_empty() {
                        continue;
                    }
                    let avg = l.iter().fold(V3::ZERO, |s, &j| s + old[j as usize]) / l.len() as f64;
                    let w = weight.map_or(1.0, |w| w[i]);
                    *p = old[i] + (avg - old[i]) * (fac * w);
                }
            }
        }
    }

    pub fn vertex_normals(&self) -> Vec<V3> {
        let mut n = vec![V3::ZERO; self.pos.len()];
        for t in &self.tri {
            let (a, b, c) = (self.pos[t[0] as usize], self.pos[t[1] as usize], self.pos[t[2] as usize]);
            let fnrm = (b - a).cross(c - a); // area weighted
            for &v in t {
                n[v as usize] += fnrm;
            }
        }
        n.into_iter().map(|v| v.norm()).collect()
    }

    pub fn bounds(&self) -> Aabb {
        let mut b = Aabb::EMPTY;
        for p in &self.pos {
            b.lo = b.lo.min(*p);
            b.hi = b.hi.max(*p);
        }
        b
    }

    pub fn append(&mut self, o: &Mesh) {
        let off = self.pos.len() as u32;
        self.pos.extend_from_slice(&o.pos);
        self.col.extend_from_slice(&o.col);
        self.tri.extend(o.tri.iter().map(|t| [t[0] + off, t[1] + off, t[2] + off]));
    }

    pub fn invariants(&self) -> Invariants {
        let mut degenerate = 0;
        let mut area = 0.0;
        let mut vol = 0.0;
        // half-edges as (undirected key, +1/-1 direction), grouped by sorting (no hashing)
        let mut half: Vec<(u64, i32)> = Vec::with_capacity(self.tri.len() * 3);
        for t in &self.tri {
            let (a, b, c) = (self.pos[t[0] as usize], self.pos[t[1] as usize], self.pos[t[2] as usize]);
            let cr = (b - a).cross(c - a);
            let ar = cr.len() * 0.5;
            if ar < 1e-14 {
                degenerate += 1;
            }
            area += ar;
            vol += a.dot(b.cross(c)) / 6.0;
            for i in 0..3 {
                let (u, v) = (t[i], t[(i + 1) % 3]);
                let (key, dir) = if u < v { (((u as u64) << 32) | v as u64, 1) } else { (((v as u64) << 32) | u as u64, -1) };
                half.push((key, dir));
            }
        }
        half.sort_unstable_by_key(|h| h.0);
        let mut nm = 0;
        let mut boundary = 0;
        let mut winding_bad = 0;
        let mut nedges = 0usize;
        for g in half.chunk_by(|x, y| x.0 == y.0) {
            nedges += 1;
            let dir: i32 = g.iter().map(|h| h.1).sum();
            if g.len() == 1 {
                boundary += 1;
            } else if g.len() > 2 {
                nm += 1;
            } else if dir != 0 {
                winding_bad += 1;
            }
        }
        // connected components over triangles (union-find on vertices)
        let mut uf: Vec<u32> = (0..self.pos.len() as u32).collect();
        fn find(uf: &mut [u32], mut x: u32) -> u32 {
            while uf[x as usize] != x {
                uf[x as usize] = uf[uf[x as usize] as usize];
                x = uf[x as usize];
            }
            x
        }
        let mut used = vec![false; self.pos.len()];
        for t in &self.tri {
            for &v in t {
                used[v as usize] = true;
            }
            let a = find(&mut uf, t[0]);
            for &v in &t[1..] {
                let b = find(&mut uf, v);
                if a != b {
                    uf[b as usize] = a;
                }
            }
        }
        let mut comps = 0;
        let mut nverts = 0;
        for v in 0..self.pos.len() as u32 {
            if used[v as usize] {
                nverts += 1;
                if find(&mut uf, v) == v {
                    comps += 1;
                }
            }
        }
        let e = nedges as i64;
        let euler = nverts as i64 - e + self.tri.len() as i64;
        let genus = if comps > 0 { (2 * comps as i64 - euler) / 2 } else { 0 };
        let nan = self.pos.iter().filter(|p| !p.is_finite()).count();
        Invariants {
            verts: nverts,
            faces: self.tri.len(),
            edges: nedges,
            watertight: boundary == 0 && nm == 0,
            non_manifold_edges: nm,
            boundary_edges: boundary,
            inconsistent_winding: winding_bad,
            components: comps,
            euler,
            genus,
            degenerate_faces: degenerate,
            nan_verts: nan,
            volume: vol,
            area,
            bounds: self.bounds(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Invariants {
    pub verts: usize,
    pub faces: usize,
    pub edges: usize,
    pub watertight: bool,
    pub non_manifold_edges: usize,
    pub boundary_edges: usize,
    pub inconsistent_winding: usize,
    pub components: usize,
    pub euler: i64,
    pub genus: i64,
    pub degenerate_faces: usize,
    pub nan_verts: usize,
    pub volume: f64,
    pub area: f64,
    pub bounds: Aabb,
}

impl Invariants {
    pub fn valid_solid(&self) -> bool {
        self.watertight && self.inconsistent_winding == 0 && self.nan_verts == 0 && self.faces > 0 && self.volume > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::*;

    #[test]
    fn sphere_is_watertight_and_close_in_volume() {
        let s = sphere(V3::ZERO, 1.0);
        let mut m = polygonize(&s, 0.05);
        m.project(&s, 0.05, 3);
        let inv = m.invariants();
        assert!(inv.watertight, "{inv:?}");
        assert_eq!(inv.components, 1);
        assert_eq!(inv.genus, 0);
        assert_eq!(inv.inconsistent_winding, 0);
        let exact = 4.0 / 3.0 * std::f64::consts::PI;
        assert!((inv.volume - exact).abs() / exact < 0.01, "vol {}", inv.volume);
    }

    #[test]
    fn torus_has_genus_one() {
        let t = torus(V3::ZERO, 1.0, 0.3, V3::ZERO);
        let m = polygonize(&t, 0.05);
        let inv = m.invariants();
        assert!(inv.watertight);
        assert_eq!(inv.genus, 1);
    }

    #[test]
    fn thin_crevice_stays_manifold() {
        // two blobs nearly touching: the case that broke surface nets in forma
        let a = sphere(v3(-0.5, 0.0, 0.0), 0.5);
        let b = sphere(v3(0.5005, 0.0, 0.0), 0.5);
        let u = blend(0.0, vec![a, b]);
        let m = polygonize(&u, 0.03);
        let inv = m.invariants();
        assert_eq!(inv.non_manifold_edges, 0);
        assert_eq!(inv.boundary_edges, 0);
    }
}
