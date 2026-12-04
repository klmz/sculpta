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
    /// Superellipse cross-sections swept along a polyline (see [`Loft`]).
    Loft(Box<Loft>),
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
            Kind::Loft(l) => l.eval(p, lim),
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
            Kind::Sphere { .. }
            | Kind::Ellipsoid { .. }
            | Kind::RoundCone { .. }
            | Kind::RBox { .. }
            | Kind::Torus { .. }
            | Kind::Loft(_) => Some(base),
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
        Kind::Loft(l) => l.bounds,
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

// ---------- loft: superellipse sections swept along a path ----------

/// One cross-section of a loft, at path fraction `t` (0 = first point, 1 = last, by arc length):
/// half-width `w` (sideways), half-height `h` (along the frame's up), superellipse exponent `n`
/// (2 = ellipse, higher = boxier) and a shift `dz` of the section along up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Station {
    pub t: f64,
    pub w: f64,
    pub h: f64,
    pub n: f64,
    pub dz: f64,
}

/// Section at one t.
#[derive(Clone, Copy, Debug)]
struct Sec {
    w: f64,
    h: f64,
    n: f64,
    dz: f64,
}

/// Monotone cubic (Fritsch-Butland) interpolation of the stations: C1, no overshoot, so sizes
/// stay between their neighbouring stations and never go negative.
#[derive(Debug)]
struct Profile {
    st: Vec<Station>,
    tan: Vec<[f64; 4]>,
}

fn st_vals(s: &Station) -> [f64; 4] {
    [s.w, s.h, s.n, s.dz]
}

impl Profile {
    fn new(mut st: Vec<Station>) -> Profile {
        st.sort_by(|a, b| a.t.total_cmp(&b.t));
        st.dedup_by(|b, a| (b.t - a.t).abs() < 1e-9);
        let k = st.len();
        let mut tan = vec![[0.0; 4]; k];
        if k >= 2 {
            for c in 0..4 {
                let h: Vec<f64> = (0..k - 1).map(|i| st[i + 1].t - st[i].t).collect();
                let d: Vec<f64> = (0..k - 1).map(|i| (st_vals(&st[i + 1])[c] - st_vals(&st[i])[c]) / h[i]).collect();
                tan[0][c] = d[0];
                tan[k - 1][c] = d[k - 2];
                for i in 1..k - 1 {
                    let (d0, d1, h0, h1) = (d[i - 1], d[i], h[i - 1], h[i]);
                    tan[i][c] = if d0 * d1 <= 0.0 { 0.0 } else { 3.0 * (h0 + h1) / ((2.0 * h1 + h0) / d0 + (h1 + 2.0 * h0) / d1) };
                }
            }
        }
        Profile { st, tan }
    }

    fn at(&self, t: f64) -> Sec {
        let st = &self.st;
        let k = st.len();
        let sec = |v: [f64; 4]| Sec { w: v[0].max(1e-9), h: v[1].max(1e-9), n: v[2], dz: v[3] };
        if k == 1 || t <= st[0].t {
            return sec(st_vals(&st[0]));
        }
        if t >= st[k - 1].t {
            return sec(st_vals(&st[k - 1]));
        }
        let mut i = 0;
        while i + 2 < k && st[i + 1].t <= t {
            i += 1;
        }
        let (a, b) = (st_vals(&st[i]), st_vals(&st[i + 1]));
        let h = st[i + 1].t - st[i].t;
        let u = (t - st[i].t) / h;
        let (u2, u3) = (u * u, u * u * u);
        let (h00, h10, h01, h11) = (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u, 3.0 * u2 - 2.0 * u3, u3 - u2);
        let mut v = [0.0; 4];
        for c in 0..4 {
            v[c] = h00 * a[c] + h10 * h * self.tan[i][c] + h01 * b[c] + h11 * h * self.tan[i + 1][c];
        }
        sec(v)
    }
}

/// Superellipse "norm" (|x|^n + |y|^n)^(1/n), computed without overflow.
#[inline]
fn se_norm(x: f64, y: f64, n: f64) -> f64 {
    let (ax, ay) = (x.abs(), y.abs());
    if (n - 2.0).abs() < 1e-9 {
        return (ax * ax + ay * ay).sqrt();
    }
    let mx = ax.max(ay);
    if mx < 1e-300 {
        return 0.0;
    }
    mx * ((ax / mx).powf(n) + (ay / mx).powf(n)).powf(1.0 / n)
}

/// Factor that turns (norm - 1) * min(w, h) into a distance bound: the n-norm is at most
/// 2^(1/n - 1/2) times the 2-norm for n < 2, and at most the 2-norm for n >= 2.
#[inline]
fn se_scale(n: f64) -> f64 {
    if n >= 2.0 {
        1.0
    } else {
        2f64.powf(0.5 - 1.0 / n)
    }
}

/// Off the surface a loft's value is at least its capsule bound minus LB_SHIFT * min(w, h).
const LB_SHIFT: f64 = 0.3;

/// Segments per block in a loft's nearest-segment search.
const BLOCK: usize = 4;

/// Split segments next to sharp turns (Catmull-Rom through the given points) so the path turns
/// at most about 2 degrees per point: at each corner the section is held over the turn, and fine
/// turns keep that from showing as bands on strongly bent or tapered lofts.
fn refine_path(pts: &[V3]) -> Vec<V3> {
    let n = pts.len();
    let turn = |i: usize| -> f64 {
        if i == 0 || i == n - 1 {
            return 0.0;
        }
        let a = (pts[i] - pts[i - 1]).norm();
        let b = (pts[i + 1] - pts[i]).norm();
        clamp(a.dot(b), -1.0, 1.0).acos()
    };
    let mut out = vec![pts[0]];
    for i in 0..n - 1 {
        let worst = turn(i).max(turn(i + 1));
        let k = ((worst / 1f64.to_radians()).ceil() as usize).clamp(1, 24);
        let p0 = if i == 0 { pts[0] * 2.0 - pts[1] } else { pts[i - 1] };
        let (p1, p2) = (pts[i], pts[i + 1]);
        let p3 = if i + 2 < n { pts[i + 2] } else { pts[n - 1] * 2.0 - pts[n - 2] };
        for s in 1..k {
            let t = s as f64 / k as f64;
            let (t2, t3) = (t * t, t * t * t);
            out.push((p1 * 2.0 + (p2 - p0) * t + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2 + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3) * 0.5);
        }
        out.push(p2);
    }
    out
}

/// Superellipse sections swept along a polyline with a rotation-minimising frame and rounded
/// end caps. A point is measured from its nearest point on the path: the offset is expressed in
/// the (smoothly interpolated) frame there, so the sweep has no seams at the path's corners, and
/// the section norm is scaled by its Lipschitz constant and by a correction for how fast the
/// section changes along the path, which keeps the value a conservative distance bound.
#[derive(Debug)]
pub struct Loft {
    pts: Vec<V3>,
    /// unit tangent, frame up and path fraction at each point
    tang: Vec<V3>,
    ups: Vec<V3>,
    ts: Vec<f64>,
    /// per segment: radius of a capsule that holds the shape around it (caps included)
    r_lb: Vec<f64>,
    /// per point: how fast the section changes per unit length nearby
    sigma: Vec<f64>,
    /// runs of BLOCK segments: bounding sphere of their points and the largest r_lb
    blocks: Vec<(V3, f64, f64)>,
    r_max: f64,
    /// LB_SHIFT * the largest min(w, h) of any section
    shift_max: f64,
    prof: Profile,
    cap: f64,
    pub bounds: Aabb,
}

impl Loft {
    pub fn new(path: &[V3], stations: Vec<Station>, up: V3, cap: f64) -> Result<Loft, String> {
        let mut pts: Vec<V3> = Vec::with_capacity(path.len());
        for p in path {
            if !p.is_finite() {
                return Err("path points must be finite".into());
            }
            if pts.last().is_none_or(|q: &V3| (*p - *q).len() > 1e-9) {
                pts.push(*p);
            }
        }
        if pts.len() < 2 {
            return Err("loft path needs at least 2 distinct points".into());
        }
        let pts = refine_path(&pts);
        if stations.is_empty() {
            return Err("loft needs at least one section".into());
        }
        for s in &stations {
            if !(s.w > 0.0 && s.h > 0.0 && s.t.is_finite() && s.n.is_finite() && s.dz.is_finite()) {
                return Err("each section is (t, w, h, n=2, dz=0) with w, h > 0".into());
            }
        }
        let stations = stations.into_iter().map(|s| Station { n: clamp(s.n, 1.0, 40.0), ..s }).collect();
        let prof = Profile::new(stations);
        let cap = cap.max(0.05);
        let n = pts.len();
        let mut cum = vec![0.0; n];
        for i in 1..n {
            cum[i] = cum[i - 1] + (pts[i] - pts[i - 1]).len();
        }
        let total = cum[n - 1];
        let ts: Vec<f64> = cum.iter().map(|c| c / total).collect();
        let dirs: Vec<V3> = (0..n - 1).map(|i| (pts[i + 1] - pts[i]).norm()).collect();
        let tang: Vec<V3> = (0..n)
            .map(|i| {
                let d = if i == 0 {
                    dirs[0]
                } else if i == n - 1 {
                    dirs[n - 2]
                } else {
                    dirs[i - 1] + dirs[i]
                };
                if d.len() < 1e-9 {
                    dirs[i.min(n - 2)]
                } else {
                    d.norm()
                }
            })
            .collect();
        // reference up at the start, then rotation-minimising transport (double reflection)
        let t0 = tang[0];
        let mut u = up - t0 * up.dot(t0);
        if u.len() < 1e-6 * up.len().max(1e-12) {
            let alt = if t0.x.abs() < 0.9 { v3(1.0, 0.0, 0.0) } else { v3(0.0, 1.0, 0.0) };
            u = alt - t0 * alt.dot(t0);
        }
        let mut ups = vec![u.norm()];
        for i in 0..n - 1 {
            let v1 = pts[i + 1] - pts[i];
            let c1 = v1.len2();
            let rl = ups[i] - v1 * (2.0 / c1 * v1.dot(ups[i]));
            let tl = tang[i] - v1 * (2.0 / c1 * v1.dot(tang[i]));
            let v2 = tang[i + 1] - tl;
            let c2 = v2.len2();
            let r = if c2 > 1e-24 { rl - v2 * (2.0 / c2 * v2.dot(rl)) } else { rl };
            let t = tang[i + 1];
            ups.push((r - t * r.dot(t)).norm());
        }
        // farthest point of a section from the path: by Hoelder, (w^q + h^q)^(1/q) with
        // q = 2n / (n - 2) for n > 2, max(w, h) for n <= 2
        let radius = |s: Sec| {
            let r = if s.n <= 2.0 {
                s.w.max(s.h)
            } else {
                let q = 2.0 * s.n / (s.n - 2.0);
                let m = s.w.max(s.h);
                m * ((s.w / m).powf(q) + (s.h / m).powf(q)).powf(1.0 / q)
            };
            r * 1.000001 + s.dz.abs()
        };
        const SUB: usize = 16;
        let mut r_lb = Vec::with_capacity(n - 1);
        let mut sig = Vec::with_capacity(n - 1);
        let mut bounds = Aabb::EMPTY;
        for i in 0..n - 1 {
            let (a, b) = (pts[i], pts[i + 1]);
            let len = (b - a).len();
            let (t0, t1) = (ts[i], ts[i + 1]);
            let mut r: f64 = 0.0;
            let mut sigma: f64 = 0.0;
            let mut prev = prof.at(t0);
            for j in 0..=SUB {
                let s = prof.at(t0 + (t1 - t0) * j as f64 / SUB as f64);
                r = r.max(radius(s));
                if j > 0 {
                    let d = (s.w - prev.w).abs().max((s.h - prev.h).abs()).max((s.dz - prev.dz).abs());
                    sigma = sigma.max(d * SUB as f64 / len);
                }
                prev = s;
            }
            for s in prof.st.iter().filter(|s| s.t > t0 && s.t < t1) {
                r = r.max(radius(prof.at(s.t)));
            }
            // the frame turns with the path: offsets of size r move by r * angle
            let turn = clamp(tang[i].dot(tang[i + 1]), -1.0, 1.0).acos();
            sigma = sigma * 1.5 + r * turn / len;
            // caps reach cap * min(w, h) past the ends
            let rl = if i == 0 || i == n - 2 { r * (1.0 + cap * cap).sqrt() } else { r };
            bounds = bounds.union(&Aabb::new(a.min(b), a.max(b)).grow(rl));
            r_lb.push(rl);
            sig.push(sigma);
        }
        // per point (max of the segments around it), interpolated: a jump would show as a step
        // in any blend fillet that touches the loft
        let sigma = (0..n).map(|i| sig[i.saturating_sub(1)].max(sig[i.min(n - 2)])).collect();
        let blocks = (0..n - 1)
            .step_by(BLOCK)
            .map(|i0| {
                let i1 = (i0 + BLOCK).min(n - 1);
                let mut b = Aabb::EMPTY;
                for p in &pts[i0..=i1] {
                    b = b.union(&Aabb::new(*p, *p));
                }
                let c = b.center();
                let rad = pts[i0..=i1].iter().map(|p| (*p - c).len()).fold(0.0, f64::max);
                let rl = r_lb[i0..i1].iter().cloned().fold(0.0, f64::max);
                (c, rad, rl)
            })
            .collect();
        let r_max = r_lb.iter().cloned().fold(0.0, f64::max);
        let shift_max = LB_SHIFT * prof.st.iter().map(|s| s.w.min(s.h)).fold(0.0, f64::max);
        Ok(Loft { pts, tang, ups, ts, r_lb, sigma, blocks, r_max, shift_max, prof, cap, bounds })
    }

    /// Distance bound; exact-ish near the surface, any value > lim when farther than lim.
    pub fn eval(&self, p: V3, lim: f64) -> f64 {
        // a lower bound from the blocks' spheres; then the nearest segment, nearest block first,
        // skipping blocks that cannot hold anything nearer
        let mut lb = f64::INFINITY;
        let mut first = 0;
        let mut first_d = f64::INFINITY;
        for (b, &(c, rad, rl)) in self.blocks.iter().enumerate() {
            let d = ((p - c).len() - rad).max(0.0);
            lb = lb.min(d - rl);
            if d < first_d {
                first_d = d;
                first = b;
            }
        }
        // the result is never below lb - shift_max (see the end)
        if lb - self.shift_max > lim {
            return lb - self.shift_max;
        }
        let nseg = self.pts.len() - 1;
        let mut best = (f64::INFINITY, 0, 0.0);
        // tighter bound: capsules of the segments looked at, block spheres of those skipped
        let mut lb_scan = f64::INFINITY;
        let mut lb_skip = f64::INFINITY;
        for k in 0..self.blocks.len() {
            let b = if k == 0 {
                first
            } else if k <= first {
                k - 1
            } else {
                k
            };
            let (c, rad, rl) = self.blocks[b];
            let bd = ((p - c).len() - rad).max(0.0);
            if bd >= best.0 {
                lb_skip = lb_skip.min(bd - rl);
                continue;
            }
            for i in b * BLOCK..((b + 1) * BLOCK).min(nseg) {
                let (d, u) = seg_dist(p, self.pts[i], self.pts[i + 1]);
                lb_scan = lb_scan.min(d - self.r_lb[i]);
                if d < best.0 {
                    best = (d, i, u);
                }
            }
        }
        // every surface point is within r_max of some segment, and no segment is nearer than best
        let lb = lb.max(lb_scan.min(lb_skip)).max(best.0 - self.r_max);
        // the result is never below lb - shift_max (see the end)
        if lb - self.shift_max > lim {
            return lb - self.shift_max;
        }
        let (_, i, u) = best;
        let last = self.pts.len() - 2;
        let c = self.pts[i].lerp(self.pts[i + 1], u);
        let v = p - c;
        let t_dir = self.tang[i].lerp(self.tang[i + 1], u).norm();
        let up = self.ups[i].lerp(self.ups[i + 1], u);
        let up = (up - t_dir * up.dot(t_dir)).norm();
        let side = up.cross(t_dir);
        let sec = self.prof.at(self.ts[i] + (self.ts[i + 1] - self.ts[i]) * u);
        let m = sec.w.min(sec.h) * se_scale(sec.n);
        let ax = v.dot(t_dir);
        let lat = v - t_dir * ax;
        let past_end = (i == 0 && u <= 0.0 && ax < 0.0) || (i == last && u >= 1.0 && ax > 0.0);
        // (value, norm for the slope correction, norm across the section)
        let (f, g, g_lat) = if past_end {
            // rounded cap: the section norm and the overshoot combined as a 2-norm
            let g = se_norm(lat.dot(side) / sec.w, (lat.dot(up) - sec.dz) / sec.h, sec.n);
            // A shallow cap (cl < m) is steeper along the path than the section is across it; the
            // correction grows with the overshoot, as the axial slope does, so the value stays
            // continuous at the end plane (a jump there would show in blends).
            let cl = self.cap * sec.w.min(sec.h);
            let e = ax.abs();
            let g3 = (g * g + (e / cl) * (e / cl)).sqrt();
            let steep = (m / cl).max(1.0);
            ((g3 - 1.0) * m / (1.0 + (steep - 1.0) * (e / cl).min(1.0)), g3, g)
        } else {
            // offset turned into the section plane, keeping its length (seamless at corners)
            let l = lat.len();
            let q = if l > 1e-12 { lat * (v.len() / l) } else { lat };
            let g = se_norm(q.dot(side) / sec.w, (q.dot(up) - sec.dz) / sec.h, sec.n);
            ((g - 1.0) * m, g, g)
        };
        let sigma = self.sigma[i] + (self.sigma[i + 1] - self.sigma[i]) * u;
        let k = (1.0 + (sigma * g.max(1.0)).powi(2)).sqrt();
        // the capsule bound only takes over off the surface: at the tip of a long section it
        // meets the section bound right on the surface, and that kink would show in the shading
        let mut f = (f / k).max(lb - LB_SHIFT * sec.w.min(sec.h));
        if f < 0.0 {
            // inside, near an end: the cap may be nearer straight ahead than the sides are (for
            // every point, not only those nearest the end segment: a switch would be a jump)
            let cl = self.cap * sec.w.min(sec.h);
            let g = g_lat.min(1.0);
            for (end, out) in [(0, -self.tang[0]), (last + 1, self.tang[last + 1])] {
                let e = (p - self.pts[end]).dot(out);
                let ahead = cl * (1.0 - g * g).sqrt() - e;
                f = f.max(-ahead.max(0.0));
            }
        }
        f
    }
}

pub fn loft(path: &[V3], stations: Vec<Station>, up: V3, cap: f64) -> Result<NodeRef, String> {
    Ok(Node::new(Kind::Loft(Box::new(Loft::new(path, stations, up, cap)?))))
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

    fn st(t: f64, w: f64, h: f64, n: f64, dz: f64) -> Station {
        Station { t, w, h, n, dz }
    }

    #[test]
    fn loft_straight_round_is_a_capsule() {
        let path = [V3::ZERO, v3(1.0, 0.0, 0.0)];
        let l = loft(&path, vec![st(0.0, 0.2, 0.2, 2.0, 0.0)], v3(0.0, 0.0, 1.0), 1.0).unwrap();
        let c = round_cone(V3::ZERO, v3(1.0, 0.0, 0.0), 0.2, 0.2);
        for p in [v3(0.5, 0.0, 0.5), v3(0.5, 0.1, 0.0), v3(-0.4, 0.1, 0.1), v3(1.3, -0.2, 0.0), v3(0.2, 0.0, 0.0)] {
            assert!((l.eval(p, 1e9) - c.eval(p, 1e9)).abs() < 1e-9, "{p:?}");
        }
    }

    #[test]
    fn loft_sections_width_height_and_shift() {
        // path along +x, up +z: w is along y, h along z, dz moves the section down
        let path = [V3::ZERO, v3(1.0, 0.0, 0.0)];
        let l = loft(&path, vec![st(0.0, 0.3, 0.1, 2.0, -0.05)], v3(0.0, 0.0, 1.0), 1.0).unwrap();
        assert!(l.eval(v3(0.5, 0.29, -0.05), 1e9) < 0.0);
        assert!(l.eval(v3(0.5, 0.31, -0.05), 1e9) > 0.0);
        assert!(l.eval(v3(0.5, 0.0, 0.04), 1e9) < 0.0);
        assert!(l.eval(v3(0.5, 0.0, 0.06), 1e9) > 0.0);
        assert!(l.eval(v3(0.5, 0.0, -0.14), 1e9) < 0.0);
        assert!(l.eval(v3(0.5, 0.0, -0.16), 1e9) > 0.0);
        // boxy sections fill the corners an ellipse leaves out
        let corner = v3(0.5, 0.2, 0.0);
        let path2 = [V3::ZERO, v3(1.0, 0.0, 0.0)];
        let ell = loft(&path2, vec![st(0.0, 0.25, 0.25, 2.0, 0.0)], v3(0.0, 0.0, 1.0), 1.0).unwrap();
        let bx = loft(&path2, vec![st(0.0, 0.25, 0.25, 8.0, 0.0)], v3(0.0, 0.0, 1.0), 1.0).unwrap();
        let c2 = corner + v3(0.0, 0.0, 0.2);
        assert!(ell.eval(c2, 1e9) > 0.0 && bx.eval(c2, 1e9) < 0.0);
        // stations interpolate: the middle is between the ends
        let tap = loft(&path, vec![st(0.0, 0.3, 0.3, 2.0, 0.0), st(1.0, 0.1, 0.1, 2.0, 0.0)], v3(0.0, 0.0, 1.0), 1.0).unwrap();
        assert!(tap.eval(v3(0.5, 0.19, 0.0), 1e9) < 0.0 && tap.eval(v3(0.5, 0.21, 0.0), 1e9) > 0.0);
    }

    /// Points where the field crosses zero on a fine grid: a brute-force sample of the surface.
    fn surface_samples(n: &Node, h: f64) -> Vec<V3> {
        let b = n.bounds.grow(2.0 * h);
        let s = b.size();
        let (nx, ny, nz) = ((s.x / h) as usize + 1, (s.y / h) as usize + 1, (s.z / h) as usize + 1);
        let at = |i: usize, j: usize, k: usize| b.lo + v3(i as f64 * h, j as f64 * h, k as f64 * h);
        let mut vals = vec![0.0; nx * ny * nz];
        for i in 0..nx {
            for j in 0..ny {
                for k in 0..nz {
                    vals[(i * ny + j) * nz + k] = n.eval(at(i, j, k), 1e9);
                }
            }
        }
        let mut out = Vec::new();
        for i in 0..nx {
            for j in 0..ny {
                for k in 0..nz {
                    let a = vals[(i * ny + j) * nz + k];
                    for (di, dj, dk) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)] {
                        let (i2, j2, k2) = (i + di, j + dj, k + dk);
                        if i2 >= nx || j2 >= ny || k2 >= nz {
                            continue;
                        }
                        let c = vals[(i2 * ny + j2) * nz + k2];
                        if (a <= 0.0) != (c <= 0.0) {
                            let t = a / (a - c);
                            out.push(at(i, j, k).lerp(at(i2, j2, k2), t));
                        }
                    }
                }
            }
        }
        out
    }

    #[test]
    fn loft_never_overestimates_distance_and_bounds_hold() {
        // curved, tapered, boxy, shifted: the hard case
        let mut path = Vec::new();
        for s in 0..=24 {
            let t = s as f64 / 24.0;
            path.push(v3(t * 0.8, 0.1 * (t * 3.0).sin(), 0.3 * (1.0 - (2.0 * t - 1.0).powi(2))));
        }
        let secs = vec![
            st(0.0, 0.12, 0.16, 2.0, 0.0),
            st(0.3, 0.1, 0.18, 4.0, -0.06),
            st(0.7, 0.05, 0.07, 6.0, 0.0),
            st(1.0, 0.06, 0.04, 2.0, 0.01),
        ];
        for cap in [1.0, 0.4] {
            check_bound(&loft(&path, secs.clone(), v3(0.0, 0.0, 1.0), cap).unwrap());
        }
    }

    fn check_bound(l: &Node) {
        let h = 0.006;
        let surf = surface_samples(l, h);
        assert!(surf.len() > 1000);
        for q in &surf {
            assert!(l.bounds.grow(1e-9).dist(*q) == 0.0, "surface outside bounds at {q:?}");
        }
        let mut rng = 0x1234_5678_9abc_def1u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng >> 11) as f64 / (1u64 << 53) as f64
        };
        let b = l.bounds.grow(0.15);
        let mut worst: f64 = 0.0;
        for _ in 0..1500 {
            let p = b.lo + b.size().mul_elem(v3(next(), next(), next()));
            let f = l.eval(p, 1e9);
            let d = surf.iter().map(|q| (*q - p).len()).fold(f64::INFINITY, f64::min);
            // |f| must not exceed the true distance (up to the sampling error)
            worst = worst.max(f.abs() - d);
            assert!(f.abs() <= d + 1.5 * h, "overestimate at {p:?}: field {f}, distance {d}");
            // the lim contract: values beyond lim stay beyond lim
            let lim = 0.02;
            let fl = l.eval(p, lim);
            if f <= lim {
                assert!((fl - f).abs() < 1e-12);
            } else {
                assert!(fl > lim);
            }
        }
        assert!(worst < 1.5 * h, "{worst}");
    }
}
