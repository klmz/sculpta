//! Signed distance field graph: soft primitives, smooth booleans, domain ops and sculpt strokes.
//!
//! Every node knows its bounds. Evaluation takes a limit `lim`: the result is exact when the true
//! value is <= lim, otherwise any value > lim may be returned. That lets far-away subtrees be
//! skipped with a cheap box-distance test, which is what keeps big models fast.

use crate::math::*;
use std::rc::Rc;

pub type NodeRef = Rc<Node>;

#[derive(Debug)]
pub struct Node {
    pub kind: Kind,
    pub bounds: Aabb,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Falloff {
    /// (1 - t^2)^3: soft, rounded brush.
    Smooth,
    /// (1 - t)^2 sharpened: narrow tip, for creases and ridges.
    Sharp,
    /// constant 1 inside, smooth only at the very edge.
    Flat,
}

impl Falloff {
    #[inline]
    pub fn w(self, t: f64) -> f64 {
        if t >= 1.0 {
            return 0.0;
        }
        let t = t.max(0.0);
        match self {
            Falloff::Smooth => {
                let u = 1.0 - t * t;
                u * u * u
            }
            Falloff::Sharp => {
                let u = 1.0 - t;
                u * u * (1.0 + 2.0 * t) * u
            }
            Falloff::Flat => 1.0 - smoothstep(0.7, 1.0, t),
        }
    }
}

/// A polyline (sampled curve) for path strokes.
#[derive(Clone, Debug)]
pub struct Path {
    pub pts: Vec<V3>,
    pub bounds: Aabb,
}

impl Path {
    pub fn new(pts: Vec<V3>) -> Path {
        let mut b = Aabb::EMPTY;
        for p in &pts {
            b.lo = b.lo.min(*p);
            b.hi = b.hi.max(*p);
        }
        Path { pts, bounds: b }
    }
    /// Distance to the polyline and the closest point on it.
    pub fn closest(&self, p: V3) -> (f64, V3) {
        if self.pts.len() == 1 {
            return ((p - self.pts[0]).len(), self.pts[0]);
        }
        let mut best = (f64::INFINITY, V3::ZERO);
        for w in self.pts.windows(2) {
            let (d, t) = seg_dist(p, w[0], w[1]);
            if d < best.0 {
                best = (d, w[0].lerp(w[1], t));
            }
        }
        best
    }
}

#[derive(Clone, Debug)]
pub enum Stroke {
    /// Push the surface out (amt > 0) or in (amt < 0) around a point.
    Inflate { at: V3, r: f64, amt: f64, fall: Falloff },
    /// Groove (depth > 0) or ridge (depth < 0) along a path.
    Crease { path: Path, r: f64, depth: f64, fall: Falloff },
    /// Clamp the surface to a plane through `at` with outward normal `n`, blended by `amt`.
    Flatten { at: V3, r: f64, n: V3, amt: f64 },
    /// Pull the surface toward (amt > 0) or push away from a path.
    Pinch { path: Path, r: f64, amt: f64 },
    /// Move a region of clay by `delta`.
    Grab { at: V3, r: f64, delta: V3 },
}

#[derive(Debug)]
pub enum Kind {
    Sphere {
        c: V3,
        r: f64,
    },
    /// `inv` maps world to the ellipsoid's local frame (centre at origin).
    Ellipsoid {
        inv: Affine,
        radii: V3,
    },
    /// Capsule with different radii at both ends.
    RoundCone {
        a: V3,
        b: V3,
        ra: f64,
        rb: f64,
    },
    RBox {
        inv: Affine,
        half: V3,
        r: f64,
    },
    Torus {
        inv: Affine,
        big: f64,
        small: f64,
    },
    Blend {
        k: f64,
        kids: Vec<NodeRef>,
    },
    Carve {
        k: f64,
        a: NodeRef,
        b: NodeRef,
    },
    Keep {
        k: f64,
        a: NodeRef,
        b: NodeRef,
    },
    /// Rigid transform (+ uniform scale): `inv` maps world to child space.
    Xform {
        inv: Affine,
        scale: f64,
        kid: NodeRef,
    },
    /// Union of the child and its reflection across the plane axis=0.
    Mirror {
        axis: usize,
        kid: NodeRef,
    },
    /// Fold space across the plane axis=0: the +side is copied onto the -side (the -side is
    /// ignored). Half the cost of Mirror; meant for creatures built on one side.
    Fold {
        axis: usize,
        kid: NodeRef,
    },
    /// Grow (+) or shrink (-) the surface by a constant offset.
    Offset {
        d: f64,
        kid: NodeRef,
    },
    Stroke {
        s: Box<Stroke>,
        region: Aabb,
        kid: NodeRef,
    },
    Paint {
        color: V3,
        kid: NodeRef,
    },
}

#[inline]
fn smin(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

#[inline]
fn smax(a: f64, b: f64, k: f64) -> f64 {
    -smin(-a, -b, k)
}

fn sd_ellipsoid(p: V3, r: V3) -> f64 {
    let k0 = p.div_elem(r).len();
    let k1 = p.div_elem(r.mul_elem(r)).len();
    if k1 < 1e-300 {
        return -r.min_elem();
    }
    k0 * (k0 - 1.0) / k1
}

fn sd_round_cone(p: V3, a: V3, b: V3, r1: f64, r2: f64) -> f64 {
    let ba = b - a;
    let l2 = ba.len2();
    let rr = r1 - r2;
    let a2 = l2 - rr * rr;
    if l2 < 1e-18 || a2 <= 1e-18 {
        // one end swallows the other
        return ((p - a).len() - r1).min((p - b).len() - r2);
    }
    let il2 = 1.0 / l2;
    let pa = p - a;
    let y = pa.dot(ba);
    let z = y - l2;
    let x2 = (pa * l2 - ba * y).len2();
    let y2 = y * y * l2;
    let z2 = z * z * l2;
    let k = rr.signum() * rr * rr * x2;
    if z.signum() * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - r2;
    }
    if y.signum() * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - r1;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - r1
}

fn sd_rbox(p: V3, half: V3, r: f64) -> f64 {
    let q = p.abs() - half + V3::splat(r);
    q.max(V3::ZERO).len() + q.max_elem().min(0.0) - r
}

impl Node {
    pub fn new(kind: Kind) -> NodeRef {
        let bounds = bounds_of(&kind);
        Rc::new(Node { kind, bounds })
    }

    /// Field value at p. Exact-ish when the value is <= lim; otherwise returns something > lim.
    pub fn eval(&self, p: V3, lim: f64) -> f64 {
        // squared box distance first: the sqrt is only needed when the node is skipped
        let bd2 = box_dist2(&self.bounds, p);
        if lim < 0.0 || bd2 > lim * lim {
            return bd2.sqrt();
        }
        self.eval_in(p, lim)
    }

    /// [`Node::eval`] once the caller has checked that p is within `lim` of the bounds.
    fn eval_in(&self, p: V3, lim: f64) -> f64 {
        match &self.kind {
            Kind::Sphere { c, r } => (p - *c).len() - r,
            Kind::Ellipsoid { inv, radii } => sd_ellipsoid(inv.apply(p), *radii),
            Kind::RoundCone { a, b, ra, rb } => sd_round_cone(p, *a, *b, *ra, *rb),
            Kind::RBox { inv, half, r } => sd_rbox(inv.apply(p), *half, *r),
            Kind::Torus { inv, big, small } => {
                let q = inv.apply(p);
                let xy = (q.x * q.x + q.y * q.y).sqrt() - big;
                (xy * xy + q.z * q.z).sqrt() - small
            }
            Kind::Blend { k, kids } => {
                let clim = lim + 1.25 * k;
                let mut d = f64::INFINITY;
                for kid in kids {
                    let l = clim.min(d + k);
                    if l < 0.0 || box_dist2(&kid.bounds, p) > l * l {
                        continue;
                    }
                    let v = kid.eval_in(p, l);
                    d = smin(d, v, *k);
                }
                if d.is_infinite() {
                    // nothing within reach: any lower bound > lim will do
                    self.bounds.dist(p).max(lim + 1e-9)
                } else {
                    d
                }
            }
            Kind::Carve { k, a, b } => {
                let da = a.eval(p, lim + k);
                if da > lim + k {
                    return da;
                }
                // b only matters where -b > da - k
                let db = b.eval(p, -da + k);
                smax(da, -db, *k)
            }
            Kind::Keep { k, a, b } => {
                let da = a.eval(p, lim + k);
                let db = b.eval(p, lim + k);
                smax(da, db, *k)
            }
            Kind::Xform { inv, scale, kid } => kid.eval(inv.apply(p), lim / scale) * scale,
            Kind::Mirror { axis, kid } => {
                let a = kid.eval(p, lim);
                let q = p.with(*axis, -p.get(*axis));
                let b = kid.eval(q, lim.min(a));
                a.min(b)
            }
            Kind::Fold { axis, kid } => {
                let q = p.with(*axis, p.get(*axis).abs());
                kid.eval(q, lim)
            }
            Kind::Offset { d, kid } => kid.eval(p, lim + d) - d,
            Kind::Paint { kid, .. } => kid.eval(p, lim),
            Kind::Stroke { .. } => {
                // walk down strokes whose region does not hold p without recursing (same result)
                let mut node = self;
                while let Kind::Stroke { s, region, kid } = &node.kind {
                    if box_dist2(region, p) > 0.0 {
                        let d2 = box_dist2(&kid.bounds, p);
                        if lim < 0.0 || d2 > lim * lim {
                            return d2.sqrt();
                        }
                        node = kid;
                    } else {
                        return eval_stroke(s, kid, p, lim);
                    }
                }
                node.eval_in(p, lim)
            }
        }
    }

    /// Surface colour near p (blended like the shape itself).
    pub fn color(&self, p: V3) -> V3 {
        self.color_inner(p, V3::splat(0.7))
    }

    /// Colours at many points. Where the whole tree has one colour (one `mat`, no nested paint)
    /// the per-point lookups are skipped.
    pub fn colors(&self, pts: &[V3]) -> Vec<V3> {
        match self.uniform_color(V3::splat(0.7)) {
            Some(c) => vec![c; pts.len()],
            None => pts.iter().map(|p| self.color(*p)).collect(),
        }
    }

    /// The colour `color_inner` returns everywhere, if it does not depend on the point.
    fn uniform_color(&self, base: V3) -> Option<V3> {
        match &self.kind {
            Kind::Paint { color, kid } => kid.uniform_color(*color),
            Kind::Blend { kids, .. } => {
                let mut c = None;
                for k in kids {
                    let kc = k.uniform_color(base)?;
                    if c.is_some_and(|c| c != kc) {
                        return None;
                    }
                    c = Some(kc);
                }
                Some(c.unwrap_or(base))
            }
            Kind::Carve { a, .. } | Kind::Keep { a, .. } => a.uniform_color(base),
            Kind::Xform { kid, .. }
            | Kind::Mirror { kid, .. }
            | Kind::Fold { kid, .. }
            | Kind::Offset { kid, .. }
            | Kind::Stroke { kid, .. } => kid.uniform_color(base),
            Kind::Sphere { .. } | Kind::Ellipsoid { .. } | Kind::RoundCone { .. } | Kind::RBox { .. } | Kind::Torus { .. } => Some(base),
        }
    }

    fn color_inner(&self, p: V3, base: V3) -> V3 {
        match &self.kind {
            Kind::Paint { color, kid } => kid.color_inner(p, *color),
            Kind::Blend { k, kids } => {
                // a kid farther than k above the closest one gets weight 0: evaluate with that
                // limit (any value past it means "too far", exactly as an exact value would)
                let kk = k.max(1e-6);
                let mut dmin = f64::INFINITY;
                let vals: Vec<f64> = kids
                    .iter()
                    .map(|c| {
                        let v = c.eval(p, dmin + kk);
                        dmin = dmin.min(v);
                        v
                    })
                    .collect();
                let mut acc = V3::ZERO;
                let mut wsum = 0.0;
                for (kid, v) in kids.iter().zip(vals) {
                    let t = ((v - dmin) / kk).min(1.0);
                    let w = (1.0 - t).powi(3);
                    if w > 1e-6 {
                        acc += kid.color_inner(p, base) * w;
                        wsum += w;
                    }
                }
                if wsum > 0.0 {
                    acc / wsum
                } else {
                    base
                }
            }
            Kind::Carve { a, .. } => a.color_inner(p, base),
            Kind::Keep { a, .. } => a.color_inner(p, base),
            Kind::Xform { inv, kid, .. } => kid.color_inner(inv.apply(p), base),
            Kind::Mirror { axis, kid } => {
                let q = p.with(*axis, -p.get(*axis));
                if kid.eval(p, 1e9) <= kid.eval(q, 1e9) {
                    kid.color_inner(p, base)
                } else {
                    kid.color_inner(q, base)
                }
            }
            Kind::Fold { axis, kid } => kid.color_inner(p.with(*axis, p.get(*axis).abs()), base),
            Kind::Offset { kid, .. } => kid.color_inner(p, base),
            Kind::Stroke { s, kid, .. } => {
                let q = match s.as_ref() {
                    Stroke::Pinch { path, r, amt } => pinch_warp(path, *r, *amt, p),
                    Stroke::Grab { at, r, delta } => p - *delta * Falloff::Smooth.w((p - *at).len() / r),
                    _ => p,
                };
                kid.color_inner(q, base)
            }
            _ => base,
        }
    }

    /// Gradient by the tetrahedral technique (4 evaluations), exact near the surface where
    /// |value| <= lim.
    pub fn grad(&self, p: V3, h: f64, lim: f64) -> V3 {
        let k0 = v3(1.0, -1.0, -1.0);
        let k1 = v3(-1.0, -1.0, 1.0);
        let k2 = v3(-1.0, 1.0, -1.0);
        let k3 = v3(1.0, 1.0, 1.0);
        let l = lim + 2.0 * h;
        (k0 * self.eval(p + k0 * h, l) + k1 * self.eval(p + k1 * h, l) + k2 * self.eval(p + k2 * h, l) + k3 * self.eval(p + k3 * h, l))
            / (4.0 * h)
    }
}

fn pinch_warp(path: &Path, r: f64, amt: f64, p: V3) -> V3 {
    let (d, c) = path.closest(p);
    let w = Falloff::Smooth.w(d / r);
    p + (p - c) * (amt * w)
}

/// Region outside which a stroke changes nothing.
pub fn stroke_region(s: &Stroke) -> Aabb {
    match s {
        Stroke::Inflate { at, r, .. } | Stroke::Flatten { at, r, .. } => Aabb::around(*at, V3::splat(*r)),
        Stroke::Crease { path, r, .. } | Stroke::Pinch { path, r, .. } => path.bounds.grow(*r),
        Stroke::Grab { at, r, delta } => {
            let a = Aabb::around(*at, V3::splat(*r));
            a.union(&Aabb::new(a.lo + *delta, a.hi + *delta))
        }
    }
}

/// Squared Euclidean distance from p to the box (0 inside).
#[inline]
fn box_dist2(b: &Aabb, p: V3) -> f64 {
    (b.lo - p).max(p - b.hi).max(V3::ZERO).len2()
}

/// A stroke at a point inside its region.
fn eval_stroke(s: &Stroke, kid: &Node, p: V3, lim: f64) -> f64 {
    match s {
        Stroke::Inflate { at, r, amt, fall } => {
            let w = fall.w((p - *at).len() / r);
            kid.eval(p, lim + amt.max(0.0) * w) - amt * w
        }
        Stroke::Crease { path, r, depth, fall } => {
            let (d, _) = path.closest(p);
            let w = fall.w(d / r);
            kid.eval(p, lim - depth.min(0.0) * w) + depth * w
        }
        Stroke::Flatten { at, r, n, amt } => {
            let w = Falloff::Smooth.w((p - *at).len() / r) * amt;
            let f = kid.eval(p, lim);
            if w <= 0.0 {
                return f;
            }
            let dp = (p - *at).dot(*n);
            let target = f.max(dp);
            f + (target - f) * w
        }
        Stroke::Pinch { path, r, amt } => kid.eval(pinch_warp(path, *r, *amt, p), lim),
        Stroke::Grab { at, r, delta } => {
            // sample the clay where it came from; the inverse map is approximated by one fixed-point step
            let mut q = p - *delta * Falloff::Smooth.w((p - *at).len() / r);
            q = p - *delta * Falloff::Smooth.w((q - *at).len() / r);
            kid.eval(q, lim)
        }
    }
}

fn bounds_of(kind: &Kind) -> Aabb {
    match kind {
        Kind::Sphere { c, r } => Aabb::around(*c, V3::splat(*r)),
        Kind::Ellipsoid { inv, radii } => local_box(inv, Aabb::around(V3::ZERO, *radii)),
        Kind::RoundCone { a, b, ra, rb } => Aabb::around(*a, V3::splat(*ra)).union(&Aabb::around(*b, V3::splat(*rb))),
        Kind::RBox { inv, half, .. } => local_box(inv, Aabb::around(V3::ZERO, *half)),
        Kind::Torus { inv, big, small } => local_box(inv, Aabb::around(V3::ZERO, v3(big + small, big + small, *small))),
        Kind::Blend { k, kids } => {
            let mut b = Aabb::EMPTY;
            for kid in kids {
                b = b.union(&kid.bounds);
            }
            b.grow(k * 0.25)
        }
        Kind::Carve { a, .. } => a.bounds,
        Kind::Keep { k, a, b } => a.bounds.intersect(&b.bounds).grow(k * 0.25),
        Kind::Xform { inv, kid, .. } => {
            let fwd = invert_rigid_scale(inv);
            kid.bounds.transformed(&fwd)
        }
        Kind::Mirror { axis, kid } | Kind::Fold { axis, kid } => {
            let b = kid.bounds;
            let a = *axis;
            let m = b.lo.get(a).abs().max(b.hi.get(a).abs());
            Aabb::new(b.lo.with(a, -m), b.hi.with(a, m))
        }
        Kind::Offset { d, kid } => kid.bounds.grow(d.max(0.0)),
        Kind::Paint { kid, .. } => kid.bounds,
        Kind::Stroke { s, kid, .. } => {
            let b = kid.bounds;
            match s.as_ref() {
                Stroke::Inflate { amt, .. } => b.grow(amt.max(0.0)),
                Stroke::Crease { depth, .. } => b.grow((-depth).max(0.0)),
                Stroke::Flatten { .. } => b,
                Stroke::Pinch { amt, r, .. } => b.grow((-amt).max(0.0) * r),
                Stroke::Grab { delta, .. } => {
                    let moved = Aabb::new(b.lo + *delta, b.hi + *delta);
                    b.union(&moved)
                }
            }
        }
    }
}

fn local_box(inv: &Affine, local: Aabb) -> Aabb {
    local.transformed(&invert_rigid_scale(inv))
}

/// Inverse of an affine whose linear part is rotation * uniform scale (or any invertible M3).
pub fn invert_rigid_scale(a: &Affine) -> Affine {
    let m = invert_m3(&a.m);
    Affine { m, t: -m.mul_v(a.t) }
}

pub fn invert_m3(m: &M3) -> M3 {
    let [a, b, c] = m.r;
    let r0 = b.cross(c);
    let r1 = c.cross(a);
    let r2 = a.cross(b);
    let det = a.dot(r0);
    let inv = 1.0 / det;
    M3 { r: [r0 * inv, r1 * inv, r2 * inv] }.transpose()
}

// ---------- constructors used by the language ----------

pub fn sphere(c: V3, r: f64) -> NodeRef {
    Node::new(Kind::Sphere { c, r })
}

pub fn ellipsoid(c: V3, radii: V3, rot: V3) -> NodeRef {
    let fwd = Affine { m: M3::euler_deg(rot), t: c };
    Node::new(Kind::Ellipsoid { inv: invert_rigid_scale(&fwd), radii })
}

pub fn round_cone(a: V3, b: V3, ra: f64, rb: f64) -> NodeRef {
    Node::new(Kind::RoundCone { a, b, ra, rb })
}

pub fn rbox(c: V3, size: V3, r: f64, rot: V3) -> NodeRef {
    let fwd = Affine { m: M3::euler_deg(rot), t: c };
    let half = size * 0.5;
    let r = r.min(half.min_elem());
    Node::new(Kind::RBox { inv: invert_rigid_scale(&fwd), half, r })
}

pub fn torus(c: V3, big: f64, small: f64, rot: V3) -> NodeRef {
    let fwd = Affine { m: M3::euler_deg(rot), t: c };
    Node::new(Kind::Torus { inv: invert_rigid_scale(&fwd), big, small })
}

pub fn blend(k: f64, kids: Vec<NodeRef>) -> NodeRef {
    // flatten nested blends with the same k
    let mut flat = Vec::with_capacity(kids.len());
    for kid in kids {
        match &kid.kind {
            Kind::Blend { k: k2, kids: inner } if (*k2 - k).abs() < 1e-12 => flat.extend(inner.iter().cloned()),
            _ => flat.push(kid),
        }
    }
    Node::new(Kind::Blend { k, kids: flat })
}

/// Apply an affine (rotation * uniform scale + translation) to a node.
pub fn xform(kid: NodeRef, fwd: Affine) -> NodeRef {
    let scale = fwd.m.r[0].len();
    Node::new(Kind::Xform { inv: invert_rigid_scale(&fwd), scale, kid })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sphere_values() {
        let s = sphere(V3::ZERO, 1.0);
        assert!((s.eval(v3(2.0, 0.0, 0.0), 1e9) - 1.0).abs() < 1e-12);
        assert!((s.eval(V3::ZERO, 1e9) + 1.0).abs() < 1e-12);
    }
    #[test]
    fn round_cone_ends() {
        let c = round_cone(V3::ZERO, v3(0.0, 0.0, 1.0), 0.3, 0.1);
        assert!((c.eval(v3(0.0, 0.0, -0.5), 1e9) - 0.2).abs() < 1e-9);
        assert!((c.eval(v3(0.0, 0.0, 1.5), 1e9) - 0.4).abs() < 1e-9);
    }
    #[test]
    fn blend_is_smooth_union() {
        let a = sphere(v3(-0.5, 0.0, 0.0), 0.6);
        let b = sphere(v3(0.5, 0.0, 0.0), 0.6);
        let u = blend(0.2, vec![a, b]);
        // between the spheres the blend fills in below the plain min
        let p = v3(0.0, 0.0, 0.45);
        let plain = ((p - v3(-0.5, 0.0, 0.0)).len() - 0.6).min((p - v3(0.5, 0.0, 0.0)).len() - 0.6);
        assert!(u.eval(p, 1e9) < plain);
    }
    #[test]
    fn lim_skips_far_nodes() {
        let s = sphere(v3(10.0, 0.0, 0.0), 1.0);
        assert!(s.eval(V3::ZERO, 0.1) > 0.1);
    }
}
