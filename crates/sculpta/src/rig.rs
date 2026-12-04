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
        Bone {
            head: a.apply(self.head),
            tail: a.apply(self.tail),
            r_head: self.r_head * s,
            r_tail: self.r_tail * s,
            ..self.clone()
        }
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
            let refl = |p: V3| p.with(axis, -p.get(axis));
            out.push(Bone {
                name: n.clone(),
                head: refl(b.head),
                tail: refl(b.tail),
                parent: b
                    .parent
                    .as_ref()
                    .map(|p| renamed.get(p).cloned().unwrap_or_else(|| p.clone())),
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
    let names: HashMap<&str, usize> = bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();
    let mut done = vec![false; bones.len()];
    let mut out = Vec::with_capacity(bones.len());
    fn visit(
        i: usize,
        bones: &[Bone],
        names: &HashMap<&str, usize>,
        done: &mut [bool],
        out: &mut Vec<Bone>,
        depth: usize,
    ) {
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
            if b.parent
                .as_ref()
                .is_some_and(|p| !names.contains_key(p.as_str()))
            {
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

/// Automatic weights: distance to each bone segment, divided by the bone's flesh radius at that
/// point, so a thick torso bone beats a thin leg bone at the same distance. Top 4, normalised.
pub fn auto_weights(pos: &[V3], bones: &[Bone]) -> Weights {
    pos.iter()
        .map(|&p| {
            let mut best: [(u16, f64); 4] = [(0, 0.0); 4];
            for (i, b) in bones.iter().enumerate() {
                let (d, t) = seg_dist(p, b.head, b.tail);
                let r = (b.r_head + (b.r_tail - b.r_head) * t).max(1e-4);
                let n = (d / r).max(0.05);
                let w = 1.0 / (n * n * n * n * n * n);
                // insert into top-4
                let mut slot = None;
                for (k, e) in best.iter().enumerate() {
                    if w > e.1 {
                        slot = Some(k);
                        break;
                    }
                }
                if let Some(k) = slot {
                    for j in (k + 1..4).rev() {
                        best[j] = best[j - 1];
                    }
                    best[k] = (i as u16, w);
                }
            }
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
            // drop negligible influences, renormalise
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
        })
        .collect()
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
        (
            (q.x.max(0.0) as usize).min(nx - 1),
            (q.y.max(0.0) as usize).min(ny - 1),
            (q.z.max(0.0) as usize).min(nz - 1),
        )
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
                            let on_shell = x + r == cx
                                || x == cx + r
                                || y + r == cy
                                || y == cy + r
                                || z + r == cz
                                || z == cz + r;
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
    let idx: HashMap<&str, usize> = bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();
    let mut out: Vec<Option<Affine>> = vec![None; bones.len()];
    fn get(
        i: usize,
        bones: &[Bone],
        idx: &HashMap<&str, usize>,
        rots: &[(String, V3)],
        out: &mut Vec<Option<Affine>>,
    ) -> Affine {
        if let Some(a) = out[i] {
            return a;
        }
        let b = &bones[i];
        let parent = match b.parent.as_ref().and_then(|p| idx.get(p.as_str())) {
            Some(&pi) if pi != i => get(pi, bones, idx, rots, out),
            _ => Affine::IDENTITY,
        };
        let r = rots
            .iter()
            .find(|(n, _)| *n == b.name)
            .map(|(_, r)| M3::euler_deg(*r))
            .unwrap_or(M3::IDENTITY);
        // local: rotate about the rest head
        let local = Affine {
            m: r,
            t: b.head - r.mul_v(b.head),
        };
        let a = parent.then_after(&local);
        out[i] = Some(a);
        a
    }
    (0..bones.len())
        .map(|i| get(i, bones, &idx, rots, &mut out))
        .collect()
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
    fn pose_rotates_child_with_parent() {
        let bones = vec![
            Bone {
                name: "a".into(),
                head: V3::ZERO,
                tail: v3(0.0, 0.0, 1.0),
                parent: None,
                r_head: 0.1,
                r_tail: 0.1,
            },
            Bone {
                name: "b".into(),
                head: v3(0.0, 0.0, 1.0),
                tail: v3(0.0, 0.0, 2.0),
                parent: Some("a".into()),
                r_head: 0.1,
                r_tail: 0.1,
            },
        ];
        let xf = pose_transforms(&bones, &[("a".into(), v3(0.0, 90.0, 0.0))]);
        let tip = xf[1].apply(v3(0.0, 0.0, 2.0));
        assert!((tip - v3(2.0, 0.0, 0.0)).len() < 1e-9, "{tip:?}");
    }
}
