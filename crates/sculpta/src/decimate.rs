//! Quadric-error edge-collapse decimation that keeps closed meshes manifold
//! (link condition + no flipped or degenerate faces).

use crate::math::*;
use crate::mesh::Mesh;
use std::cmp::Ordering;

type Q = [f64; 10];

fn plane_q(n: V3, d: f64, w: f64) -> Q {
    let (a, b, c) = (n.x, n.y, n.z);
    [a * a * w, a * b * w, a * c * w, a * d * w, b * b * w, b * c * w, b * d * w, c * c * w, c * d * w, d * d * w]
}

fn q_add(a: &mut Q, b: &Q) {
    for i in 0..10 {
        a[i] += b[i];
    }
}

fn q_err(q: &Q, p: V3) -> f64 {
    let (x, y, z) = (p.x, p.y, p.z);
    q[0] * x * x
        + 2.0 * q[1] * x * y
        + 2.0 * q[2] * x * z
        + 2.0 * q[3] * x
        + q[4] * y * y
        + 2.0 * q[5] * y * z
        + 2.0 * q[6] * y
        + q[7] * z * z
        + 2.0 * q[8] * z
        + q[9]
}

/// Indexed binary min-heap over vertices, keyed by (cost of the vertex's cheapest edge, id).
/// Keys are updated in place, so the heap never fills up with stale entries. Keys live in the
/// heap array itself so sifting stays in cache.
struct VHeap {
    /// last key of every vertex (kept after removal: a lower bound for lazy refreshes)
    cost: Vec<f64>,
    tgt: Vec<u32>,
    h: Vec<(f64, u32)>,
    at: Vec<u32>,
}

const NONE: u32 = u32::MAX;

#[inline]
fn key_less(a: (f64, u32), b: (f64, u32)) -> bool {
    match a.0.total_cmp(&b.0) {
        Ordering::Less => true,
        Ordering::Greater => false,
        Ordering::Equal => a.1 < b.1,
    }
}

impl VHeap {
    fn new(n: usize) -> VHeap {
        VHeap { cost: vec![f64::INFINITY; n], tgt: vec![NONE; n], h: Vec::with_capacity(n), at: vec![NONE; n] }
    }
    fn top(&self) -> Option<usize> {
        self.h.first().map(|e| e.1 as usize)
    }
    fn up(&mut self, mut i: usize) {
        let e = self.h[i];
        while i > 0 {
            let p = (i - 1) / 2;
            if key_less(e, self.h[p]) {
                self.h[i] = self.h[p];
                self.at[self.h[i].1 as usize] = i as u32;
                i = p;
            } else {
                break;
            }
        }
        self.h[i] = e;
        self.at[e.1 as usize] = i as u32;
    }
    fn down(&mut self, mut i: usize) {
        let n = self.h.len();
        let e = self.h[i];
        loop {
            let l = 2 * i + 1;
            if l >= n {
                break;
            }
            let r = l + 1;
            let c = if r < n && key_less(self.h[r], self.h[l]) { r } else { l };
            if key_less(self.h[c], e) {
                self.h[i] = self.h[c];
                self.at[self.h[i].1 as usize] = i as u32;
                i = c;
            } else {
                break;
            }
        }
        self.h[i] = e;
        self.at[e.1 as usize] = i as u32;
    }
    fn remove(&mut self, x: usize) {
        let i = self.at[x];
        if i == NONE {
            return;
        }
        let i = i as usize;
        self.at[x] = NONE;
        let last = self.h.pop().unwrap();
        if i < self.h.len() {
            self.h[i] = last;
            self.at[last.1 as usize] = i as u32;
            self.down(i);
            self.up(self.at[last.1 as usize] as usize);
        }
    }
    fn set(&mut self, x: usize, cost: f64, tgt: u32) {
        if tgt == NONE || cost.is_nan() {
            self.remove(x);
            return;
        }
        self.cost[x] = cost;
        self.tgt[x] = tgt;
        let e = (cost, x as u32);
        if self.at[x] == NONE {
            self.h.push(e);
            let i = self.h.len() - 1;
            self.up(i);
        } else {
            let i = self.at[x] as usize;
            let old = self.h[i];
            self.h[i] = e;
            if key_less(e, old) {
                self.up(i);
            } else {
                self.down(i);
            }
        }
    }
}

/// Faces around every vertex, in one flat array with some slack per vertex (a list that
/// outgrows its slot moves to the end with double the room).
struct FaceLists {
    start: Vec<u32>,
    len: Vec<u32>,
    cap: Vec<u32>,
    data: Vec<u32>,
}

impl FaceLists {
    fn new(n: usize, faces: &[[u32; 3]]) -> FaceLists {
        let mut cap = vec![0u32; n];
        for f in faces {
            for &v in f {
                cap[v as usize] += 1;
            }
        }
        let mut start = vec![0u32; n];
        let mut total = 0u32;
        for (s, c) in start.iter_mut().zip(cap.iter_mut()) {
            *c += 4;
            *s = total;
            total += *c;
        }
        let mut lists = FaceLists { start, len: vec![0; n], cap, data: vec![0; total as usize] };
        for (fi, f) in faces.iter().enumerate() {
            for &v in f {
                lists.push(v as usize, fi as u32);
            }
        }
        lists
    }
    #[inline]
    fn push(&mut self, v: usize, f: u32) {
        if self.len[v] == self.cap[v] {
            let (s, l) = (self.start[v] as usize, self.len[v] as usize);
            let ns = self.data.len();
            self.data.extend_from_within(s..s + l);
            self.data.resize(ns + 2 * l.max(4), 0);
            self.start[v] = ns as u32;
            self.cap[v] = (2 * l.max(4)) as u32;
        }
        self.data[(self.start[v] + self.len[v]) as usize] = f;
        self.len[v] += 1;
    }
    fn retain(&mut self, v: usize, keep: impl Fn(u32) -> bool) {
        let s = self.start[v] as usize;
        let mut k = 0;
        for i in 0..self.len[v] as usize {
            let f = self.data[s + i];
            if keep(f) {
                self.data[s + k] = f;
                k += 1;
            }
        }
        self.len[v] = k as u32;
    }
    fn take_into(&mut self, v: usize, out: &mut Vec<u32>) {
        out.clear();
        out.extend_from_slice(&self[v]);
        self.len[v] = 0;
    }
}

impl std::ops::Index<usize> for FaceLists {
    type Output = [u32];
    #[inline]
    fn index(&self, v: usize) -> &[u32] {
        let s = self.start[v] as usize;
        &self.data[s..s + self.len[v] as usize]
    }
}

enum Check {
    Ok(V3),
    Link,
    Geo,
}

struct Dec {
    pos: Vec<V3>,
    q: Vec<Q>,
    faces: Vec<[u32; 3]>,
    alive: Vec<bool>,
    vf: FaceLists,
    scratch: Vec<u32>,
    heap: VHeap,
    /// The heap key is only a lower bound of the vertex's cheapest edge: refresh before use.
    dirty: Vec<bool>,
    nu: Vec<u32>,
    nv: Vec<u32>,
    ring: Vec<u32>,
}

impl Dec {
    fn new(m: &Mesh) -> Dec {
        let n = m.pos.len();
        let pos = m.pos.clone();
        let faces = m.tri.clone();
        let mut q: Vec<Q> = vec![[0.0; 10]; n];
        for f in faces.iter() {
            let (a, b, c) = (pos[f[0] as usize], pos[f[1] as usize], pos[f[2] as usize]);
            let cr = (b - a).cross(c - a);
            let area = cr.len();
            let nn = cr.norm();
            let pq = plane_q(nn, -nn.dot(a), area);
            for &v in f {
                q_add(&mut q[v as usize], &pq);
            }
        }
        let alive = vec![true; faces.len()];
        let vf = FaceLists::new(n, &faces);
        Dec {
            scratch: Vec::new(),
            pos,
            q,
            faces,
            alive,
            vf,
            heap: VHeap::new(n),
            dirty: vec![false; n],
            nu: Vec::with_capacity(16),
            nv: Vec::with_capacity(16),
            ring: Vec::with_capacity(16),
        }
    }

    /// Cost and position of collapsing edge (u, v); symmetric in u and v.
    fn best_pos(&self, u: usize, v: usize) -> (f64, V3) {
        let (u, v) = if u < v { (u, v) } else { (v, u) };
        let mut qq = self.q[u];
        q_add(&mut qq, &self.q[v]);
        let cands = [self.pos[u], self.pos[v], (self.pos[u] + self.pos[v]) * 0.5];
        let mut best = (f64::INFINITY, cands[2]);
        for c in cands {
            let e = q_err(&qq, c);
            if e < best.0 {
                best = (e, c);
            }
        }
        best
    }

    /// The ring of u, sorted.
    fn neighbours_into(vf: &FaceLists, faces: &[[u32; 3]], alive: &[bool], u: usize, out: &mut Vec<u32>) {
        out.clear();
        for &f in &vf[u] {
            if !alive[f as usize] {
                continue;
            }
            for &w in &faces[f as usize] {
                if w as usize != u {
                    out.push(w);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }

    /// Key x by its cheapest edge (exact); leaves x's ring in `self.ring`.
    fn refresh(&mut self, x: usize) {
        self.dirty[x] = false;
        let mut ring = std::mem::take(&mut self.ring);
        Self::neighbours_into(&self.vf, &self.faces, &self.alive, x, &mut ring);
        let mut best = (f64::INFINITY, NONE);
        for &w in &ring {
            let (c, _) = self.best_pos(x, w as usize);
            if best.1 == NONE || c < best.0 || (c == best.0 && w < best.1) {
                best = (c, w);
            }
        }
        self.heap.set(x, best.0, best.1);
        self.ring = ring;
    }

    /// Can edge (u, v) collapse without breaking the manifold or folding faces?
    fn check(&mut self, u: usize, v: usize) -> Check {
        let (u, v) = if u < v { (u, v) } else { (v, u) };
        Self::neighbours_into(&self.vf, &self.faces, &self.alive, u, &mut self.nu);
        Self::neighbours_into(&self.vf, &self.faces, &self.alive, v, &mut self.nv);
        if self.nu.binary_search(&(v as u32)).is_err() {
            return Check::Link;
        }
        // link condition: exactly two shared neighbours on a closed manifold
        let shared = self.nu.iter().filter(|w| self.nv.binary_search(w).is_ok()).count();
        if shared != 2 || self.nu.len() < 4 || self.nv.len() < 4 {
            return Check::Link;
        }
        let (_, p) = self.best_pos(u, v);
        // no flips / slivers in faces that survive
        for &x in [u, v].iter() {
            for &f in &self.vf[x] {
                let f = f as usize;
                if !self.alive[f] {
                    continue;
                }
                let tri = self.faces[f];
                if tri.contains(&(u as u32)) && tri.contains(&(v as u32)) {
                    continue;
                }
                let old = tri.map(|w| self.pos[w as usize]);
                let new = tri.map(|w| if w as usize == u || w as usize == v { p } else { self.pos[w as usize] });
                let no = (old[1] - old[0]).cross(old[2] - old[0]);
                let nn = (new[1] - new[0]).cross(new[2] - new[0]);
                // no flip and less than ~73 degrees of turn: cos(no, nn) >= 0.3, without square roots
                let (nl2, dot) = (nn.len2(), no.dot(nn));
                if nl2 < 1e-28 || dot <= 0.0 || dot * dot < 0.09 * no.len2() * nl2 {
                    return Check::Geo;
                }
                // reject needle triangles: area / longest edge^2 >= 0.02
                let e2 = (new[1] - new[0]).len2().max((new[2] - new[1]).len2()).max((new[0] - new[2]).len2());
                if nl2 < 0.0004 * e2 * e2 {
                    return Check::Geo;
                }
            }
        }
        Check::Ok(p)
    }

    /// Collapse v into u (u < v) at p without touching the heap; returns the number of faces removed.
    fn collapse_raw(&mut self, u: usize, v: usize, p: V3) -> usize {
        let mut removed = 0;
        self.pos[u] = p;
        let qv = self.q[v];
        q_add(&mut self.q[u], &qv);
        let mut vfaces = std::mem::take(&mut self.scratch);
        self.vf.take_into(v, &mut vfaces);
        for &f in &vfaces {
            let fi = f as usize;
            if !self.alive[fi] {
                continue;
            }
            if self.faces[fi].contains(&(u as u32)) {
                self.alive[fi] = false;
                removed += 1;
            } else {
                for w in self.faces[fi].iter_mut() {
                    if *w as usize == v {
                        *w = u as u32;
                    }
                }
                self.vf.push(u, f);
            }
        }
        self.scratch = vfaces;
        let alive = &self.alive;
        self.vf.retain(u, |f| alive[f as usize]);
        removed
    }

    /// Collapse v into u (u < v) at p and update the keys of the vertices whose edges changed.
    fn collapse(&mut self, u: usize, v: usize, p: V3) -> usize {
        let removed = self.collapse_raw(u, v, p);
        self.heap.remove(v);
        self.refresh(u);
        let ring = std::mem::take(&mut self.ring);
        for &w in &ring {
            let w = w as usize;
            let alive = &self.alive;
            self.vf.retain(w, |f| alive[f as usize]);
            // only w's edge to u changed (its edge to v became that edge); the rest of its ring
            // keeps its costs, so the key stays exact or becomes a lower bound to refresh lazily
            let (c, _) = self.best_pos(w, u);
            let cur = self.heap.cost[w];
            if self.dirty[w] || self.heap.at[w] == NONE {
                self.dirty[w] = true;
                self.heap.set(w, c.min(cur), u as u32);
                continue;
            }
            let t = self.heap.tgt[w] as usize;
            if c < cur || (c == cur && u < t) {
                self.heap.set(w, c, u as u32);
            } else if t == u || t == v {
                // its cheapest edge got dearer: the old cost is a lower bound
                self.dirty[w] = true;
            }
        }
        self.ring = ring;
        removed
    }

    /// One greedy pass without a heap: the cheapest edges sorted by cost and collapsed in
    /// (roughly) that order. A vertex that took part in a collapse sits out the rest of the
    /// pass, because the costs of its edges changed; every other cost in the list stays exact.
    /// `want` limits the pass to that many of the cheapest edges.
    fn pass(&mut self, target: usize, count: &mut usize, want: usize, scratch: &mut PassScratch) -> usize {
        let PassScratch { touched, edges, keys } = scratch;
        edges.clear();
        keys.clear();
        for fi in 0..self.faces.len() {
            if !self.alive[fi] {
                continue;
            }
            let f = self.faces[fi];
            for i in 0..3 {
                let (a, b) = (f[i], f[(i + 1) % 3]);
                if a < b {
                    let c = self.best_pos(a as usize, b as usize).0.max(0.0) as f32;
                    // non-negative floats order like their bits; ties go to the earlier edge
                    keys.push(((c.to_bits() as u64) << 32) | edges.len() as u64);
                    edges.push([a, b]);
                }
            }
        }
        if keys.len() > want {
            keys.select_nth_unstable(want);
            keys.truncate(want);
        }
        keys.sort_unstable();
        // Visit the edges in a few cost bands, each in mesh order: nearly the same order as a
        // full sort, but neighbouring collapses run back to back, which keeps memory access local
        // (several times faster on big meshes). Measured on the horse this also gives slightly
        // better triangles and normals than the strict greedy order.
        let band = keys.len().div_ceil(BANDS).max(1);
        for ch in keys.chunks_mut(band) {
            ch.sort_unstable_by_key(|k| k & 0xffff_ffff);
        }
        touched.clear();
        touched.resize(self.pos.len(), false);
        let mut done = 0;
        for &k in keys.iter() {
            if *count <= target {
                break;
            }
            let [a, b] = edges[(k & 0xffff_ffff) as usize];
            let (u, v) = (a as usize, b as usize);
            if touched[u] || touched[v] {
                continue;
            }
            if let Check::Ok(p) = self.check(u, v) {
                *count -= self.collapse_raw(u, v, p);
                touched[u] = true;
                done += 1;
            }
        }
        done
    }
}

#[derive(Default)]
struct PassScratch {
    touched: Vec<bool>,
    edges: Vec<[u32; 2]>,
    keys: Vec<u64>,
}

/// Cost bands per greedy pass (see [`Dec::pass`]).
const BANDS: usize = 8;

/// Quadric-error edge-collapse decimation down to `target_tris`: greedy passes over the cheapest
/// edges, then an exact indexed heap for whatever the passes could not finish.
pub fn decimate(m: &mut Mesh, target_tris: usize) {
    decimate_impl(m, target_tris, true)
}

fn decimate_impl(m: &mut Mesh, target_tris: usize, passes_first: bool) {
    let n = m.pos.len();
    let mut d = Dec::new(m);
    let mut count = d.faces.len();
    // greedy passes; when they stall (only refused edges left among the cheap ones) widen to all
    // edges, then finish with the heap
    let mut ps = PassScratch::default();
    let (mut passes, mut wide) = (0, false);
    while passes_first && count > target_tris {
        let need = (count - target_tris) / 2;
        let want = if wide { usize::MAX } else { need.saturating_mul(6) };
        let done = d.pass(target_tris, &mut count, want, &mut ps);
        passes += 1;
        if done * 8 < need {
            if wide {
                break;
            }
            wide = true;
        }
    }
    drop(ps);
    let after_passes = count;
    if count > target_tris {
        // every vertex starts in the heap, keyed by its cheapest edge
        for x in 0..n {
            if !d.vf[x].is_empty() {
                d.refresh(x);
            }
        }
    }
    let (mut pops, mut link, mut geo) = (0usize, 0usize, 0usize);
    while count > target_tris {
        let Some(x) = d.heap.top() else { break };
        pops += 1;
        if d.dirty[x] {
            d.refresh(x);
            continue;
        }
        let y = d.heap.tgt[x] as usize;
        let (u, v) = if x < y { (x, y) } else { (y, x) };
        match d.check(u, v) {
            Check::Ok(p) => count -= d.collapse(u, v, p),
            bad => {
                if matches!(bad, Check::Link) {
                    link += 1;
                } else {
                    geo += 1;
                }
                // x comes back when a collapse next to it changes its ring
                d.heap.remove(x);
                d.dirty[x] = true;
            }
        }
    }
    if std::env::var("SCULPTA_PROFILE").is_ok() {
        eprintln!(
            "  decimate: faces={} passes={passes} after-passes={after_passes} heap-pops={pops} link={link} geo={geo} left={count} target={target_tris}",
            d.faces.len()
        );
    }
    let Dec { pos, faces, alive, .. } = d;
    m.pos = pos;
    m.tri = faces.into_iter().zip(alive).filter(|(_, a)| *a).map(|(f, _)| f).collect();
    m.col.clear();
    m.compact();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::sphere;
    use crate::mesh::polygonize;
    #[test]
    fn decimated_sphere_stays_closed() {
        let s = sphere(V3::ZERO, 1.0);
        let mut m = polygonize(&s, 0.05);
        m.compact();
        m.project(&s, 0.05, 3);
        let before = m.tri.len();
        decimate(&mut m, before / 4);
        let inv = m.invariants();
        assert!(inv.watertight, "{inv:?}");
        assert_eq!(inv.genus, 0);
        assert!(m.tri.len() <= before / 4 + 10, "{} vs {}", m.tri.len(), before / 4);
    }

    #[test]
    fn heap_only_decimation_stays_closed() {
        // the exact heap normally only finishes what the greedy passes leave
        for (shape, genus) in [(sphere(V3::ZERO, 1.0), 0), (crate::field::torus(V3::ZERO, 1.0, 0.35, V3::ZERO), 1)] {
            let mut m = polygonize(&shape, 0.06);
            let before = m.tri.len();
            decimate_impl(&mut m, before / 5, false);
            let inv = m.invariants();
            assert!(inv.valid_solid(), "{inv:?}");
            assert_eq!(inv.genus, genus);
            assert!(m.tri.len() <= before / 5 + 10, "{} vs {}", m.tri.len(), before / 5);
        }
    }
}
