//! Quadric-error edge-collapse decimation that keeps closed meshes manifold
//! (link condition + no flipped or degenerate faces).

use crate::math::*;
use crate::mesh::Mesh;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

type Q = [f64; 10];

fn plane_q(n: V3, d: f64, w: f64) -> Q {
    let (a, b, c) = (n.x, n.y, n.z);
    [
        a * a * w,
        a * b * w,
        a * c * w,
        a * d * w,
        b * b * w,
        b * c * w,
        b * d * w,
        c * c * w,
        c * d * w,
        d * d * w,
    ]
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

#[derive(PartialEq)]
struct Cand {
    cost: f64,
    u: u32,
    v: u32,
    vu: u32,
    vv: u32,
}
impl Eq for Cand {}
impl PartialOrd for Cand {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cand {
    fn cmp(&self, o: &Self) -> Ordering {
        // min-heap on cost, ties broken by ids for determinism
        o.cost
            .partial_cmp(&self.cost)
            .unwrap_or(Ordering::Equal)
            .then_with(|| (o.u, o.v).cmp(&(self.u, self.v)))
    }
}

pub fn decimate(m: &mut Mesh, target_tris: usize) {
    let n = m.pos.len();
    let mut pos = m.pos.clone();
    let mut faces = m.tri.clone();
    let mut alive = vec![true; faces.len()];
    let mut vf: Vec<Vec<u32>> = vec![Vec::new(); n];
    let mut q: Vec<Q> = vec![[0.0; 10]; n];
    for (fi, f) in faces.iter().enumerate() {
        let (a, b, c) = (pos[f[0] as usize], pos[f[1] as usize], pos[f[2] as usize]);
        let cr = (b - a).cross(c - a);
        let area = cr.len();
        let nn = cr.norm();
        let pq = plane_q(nn, -nn.dot(a), area);
        for &v in f {
            vf[v as usize].push(fi as u32);
            q_add(&mut q[v as usize], &pq);
        }
    }
    let mut version = vec![0u32; n];
    let mut removed = vec![false; n];
    let mut heap = BinaryHeap::new();

    let best_pos = |q: &[Q], pos: &[V3], u: usize, v: usize| -> (f64, V3) {
        let mut qq = q[u];
        q_add(&mut qq, &q[v]);
        let cands = [pos[u], pos[v], (pos[u] + pos[v]) * 0.5];
        let mut best = (f64::INFINITY, cands[2]);
        for c in cands {
            let e = q_err(&qq, c);
            if e < best.0 {
                best = (e, c);
            }
        }
        best
    };
    fn neighbours_into(
        vf: &[Vec<u32>],
        faces: &[[u32; 3]],
        alive: &[bool],
        u: usize,
        out: &mut Vec<u32>,
    ) {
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
    let mut nu: Vec<u32> = Vec::with_capacity(16);
    let mut nv: Vec<u32> = Vec::with_capacity(16);
    let mut old: Vec<V3> = Vec::with_capacity(3);
    let mut new: Vec<V3> = Vec::with_capacity(3);

    for f in faces.iter() {
        for i in 0..3 {
            let (a, b) = (f[i], f[(i + 1) % 3]);
            if a < b {
                let (c, _) = best_pos(&q, &pos, a as usize, b as usize);
                heap.push(Cand {
                    cost: c,
                    u: a,
                    v: b,
                    vu: 0,
                    vv: 0,
                });
            }
        }
    }
    let mut count = faces.len();
    let (mut pops, mut stale, mut link, mut geo) = (0usize, 0usize, 0usize, 0usize);
    while count > target_tris {
        let Some(c) = heap.pop() else { break };
        pops += 1;
        let (u, v) = (c.u as usize, c.v as usize);
        if removed[u] || removed[v] || version[u] != c.vu || version[v] != c.vv {
            stale += 1;
            continue;
        }
        neighbours_into(&vf, &faces, &alive, u, &mut nu);
        neighbours_into(&vf, &faces, &alive, v, &mut nv);
        if nu.binary_search(&(v as u32)).is_err() {
            continue;
        }
        // link condition: exactly two shared neighbours on a closed manifold
        let shared = nu.iter().filter(|w| nv.binary_search(w).is_ok()).count();
        if shared != 2 || nu.len() < 4 || nv.len() < 4 {
            link += 1;
            continue;
        }
        let (_, p) = best_pos(&q, &pos, u, v);
        // no flips / slivers in faces that survive
        let mut ok = true;
        for &x in [u, v].iter() {
            for &f in &vf[x] {
                let f = f as usize;
                if !alive[f] {
                    continue;
                }
                let tri = faces[f];
                if tri.contains(&(u as u32)) && tri.contains(&(v as u32)) {
                    continue;
                }
                old.clear();
                new.clear();
                old.extend(tri.iter().map(|&w| pos[w as usize]));
                new.extend(tri.iter().map(|&w| {
                    if w as usize == u || w as usize == v {
                        p
                    } else {
                        pos[w as usize]
                    }
                }));
                let no = (old[1] - old[0]).cross(old[2] - old[0]);
                let nn = (new[1] - new[0]).cross(new[2] - new[0]);
                let nl = nn.len();
                if nl < 1e-14 || no.norm().dot(nn / nl) < 0.3 {
                    ok = false;
                    break;
                }
                // reject needle triangles
                let e2 = (new[1] - new[0])
                    .len2()
                    .max((new[2] - new[1]).len2())
                    .max((new[0] - new[2]).len2());
                if nl / e2 < 0.02 {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
        }
        if !ok {
            geo += 1;
            continue;
        }
        // collapse v into u
        pos[u] = p;
        let qv = q[v];
        q_add(&mut q[u], &qv);
        let vfaces = std::mem::take(&mut vf[v]);
        for f in vfaces {
            let fi = f as usize;
            if !alive[fi] {
                continue;
            }
            if faces[fi].contains(&(u as u32)) {
                alive[fi] = false;
                count -= 1;
            } else {
                for w in faces[fi].iter_mut() {
                    if *w as usize == v {
                        *w = u as u32;
                    }
                }
                vf[u].push(f);
            }
        }
        vf[u].retain(|&f| alive[f as usize]);
        removed[v] = true;
        version[u] += 1;
        neighbours_into(&vf, &faces, &alive, u, &mut nu);
        for &w in nu.iter() {
            let w = w as usize;
            vf[w].retain(|&f| alive[f as usize]);
            let (a, b) = if u < w { (u, w) } else { (w, u) };
            let (cost, _) = best_pos(&q, &pos, a, b);
            heap.push(Cand {
                cost,
                u: a as u32,
                v: b as u32,
                vu: version[a],
                vv: version[b],
            });
        }
    }
    if std::env::var("SCULPTA_PROFILE").is_ok() {
        eprintln!("  decimate: pops={pops} stale={stale} link={link} geo={geo} left={count} target={target_tris}");
    }
    m.pos = pos;
    m.tri = faces
        .into_iter()
        .zip(alive)
        .filter(|(_, a)| *a)
        .map(|(f, _)| f)
        .collect();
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
        assert!(
            m.tri.len() <= before / 4 + 10,
            "{} vs {}",
            m.tri.len(),
            before / 4
        );
    }
}
