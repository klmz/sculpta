//! Small f64 vector math: no dependencies, same results everywhere.

use std::ops::{Add, AddAssign, Div, Index, Mul, Neg, Sub, SubAssign};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[inline]
pub const fn v3(x: f64, y: f64, z: f64) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub const ZERO: V3 = v3(0.0, 0.0, 0.0);
    pub const ONE: V3 = v3(1.0, 1.0, 1.0);
    #[inline]
    pub fn splat(v: f64) -> V3 {
        v3(v, v, v)
    }
    #[inline]
    pub fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline]
    pub fn cross(self, o: V3) -> V3 {
        v3(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    #[inline]
    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    #[inline]
    pub fn len2(self) -> f64 {
        self.dot(self)
    }
    #[inline]
    pub fn norm(self) -> V3 {
        let l = self.len();
        if l > 1e-300 {
            self / l
        } else {
            V3::ZERO
        }
    }
    #[inline]
    pub fn mul_elem(self, o: V3) -> V3 {
        v3(self.x * o.x, self.y * o.y, self.z * o.z)
    }
    #[inline]
    pub fn div_elem(self, o: V3) -> V3 {
        v3(self.x / o.x, self.y / o.y, self.z / o.z)
    }
    #[inline]
    pub fn abs(self) -> V3 {
        v3(self.x.abs(), self.y.abs(), self.z.abs())
    }
    #[inline]
    pub fn min(self, o: V3) -> V3 {
        v3(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    #[inline]
    pub fn max(self, o: V3) -> V3 {
        v3(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    #[inline]
    pub fn max_elem(self) -> f64 {
        self.x.max(self.y).max(self.z)
    }
    #[inline]
    pub fn min_elem(self) -> f64 {
        self.x.min(self.y).min(self.z)
    }
    #[inline]
    pub fn lerp(self, o: V3, t: f64) -> V3 {
        self + (o - self) * t
    }
    #[inline]
    pub fn get(self, axis: usize) -> f64 {
        match axis {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }
    #[inline]
    pub fn with(mut self, axis: usize, v: f64) -> V3 {
        match axis {
            0 => self.x = v,
            1 => self.y = v,
            _ => self.z = v,
        }
        self
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

impl Add for V3 {
    type Output = V3;
    #[inline]
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl AddAssign for V3 {
    #[inline]
    fn add_assign(&mut self, o: V3) {
        *self = *self + o;
    }
}
impl Sub for V3 {
    type Output = V3;
    #[inline]
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl SubAssign for V3 {
    #[inline]
    fn sub_assign(&mut self, o: V3) {
        *self = *self - o;
    }
}
impl Mul<f64> for V3 {
    type Output = V3;
    #[inline]
    fn mul(self, s: f64) -> V3 {
        v3(self.x * s, self.y * s, self.z * s)
    }
}
impl Div<f64> for V3 {
    type Output = V3;
    #[inline]
    fn div(self, s: f64) -> V3 {
        v3(self.x / s, self.y / s, self.z / s)
    }
}
impl Neg for V3 {
    type Output = V3;
    #[inline]
    fn neg(self) -> V3 {
        v3(-self.x, -self.y, -self.z)
    }
}
impl Index<usize> for V3 {
    type Output = f64;
    fn index(&self, i: usize) -> &f64 {
        match i {
            0 => &self.x,
            1 => &self.y,
            _ => &self.z,
        }
    }
}

/// Row-major 3x3 matrix (rotation / linear part).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct M3 {
    pub r: [V3; 3],
}

impl M3 {
    pub const IDENTITY: M3 = M3 {
        r: [v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)],
    };
    #[inline]
    pub fn mul_v(&self, v: V3) -> V3 {
        v3(self.r[0].dot(v), self.r[1].dot(v), self.r[2].dot(v))
    }
    pub fn transpose(&self) -> M3 {
        let r = &self.r;
        M3 {
            r: [
                v3(r[0].x, r[1].x, r[2].x),
                v3(r[0].y, r[1].y, r[2].y),
                v3(r[0].z, r[1].z, r[2].z),
            ],
        }
    }
    pub fn mul(&self, o: &M3) -> M3 {
        let t = o.transpose();
        M3 {
            r: [
                v3(
                    self.r[0].dot(t.r[0]),
                    self.r[0].dot(t.r[1]),
                    self.r[0].dot(t.r[2]),
                ),
                v3(
                    self.r[1].dot(t.r[0]),
                    self.r[1].dot(t.r[1]),
                    self.r[1].dot(t.r[2]),
                ),
                v3(
                    self.r[2].dot(t.r[0]),
                    self.r[2].dot(t.r[1]),
                    self.r[2].dot(t.r[2]),
                ),
            ],
        }
    }
    fn rx(a: f64) -> M3 {
        let (s, c) = a.sin_cos();
        M3 {
            r: [v3(1.0, 0.0, 0.0), v3(0.0, c, -s), v3(0.0, s, c)],
        }
    }
    fn ry(a: f64) -> M3 {
        let (s, c) = a.sin_cos();
        M3 {
            r: [v3(c, 0.0, s), v3(0.0, 1.0, 0.0), v3(-s, 0.0, c)],
        }
    }
    fn rz(a: f64) -> M3 {
        let (s, c) = a.sin_cos();
        M3 {
            r: [v3(c, -s, 0.0), v3(s, c, 0.0), v3(0.0, 0.0, 1.0)],
        }
    }
    /// Euler rotation in degrees, applied X then Y then Z (same convention as forma's rot()).
    pub fn euler_deg(d: V3) -> M3 {
        let k = std::f64::consts::PI / 180.0;
        M3::rz(d.z * k).mul(&M3::ry(d.y * k)).mul(&M3::rx(d.x * k))
    }
    /// Rotation taking unit vector `from` onto unit vector `to`.
    pub fn from_to(from: V3, to: V3) -> M3 {
        let f = from.norm();
        let t = to.norm();
        let c = f.dot(t);
        if c > 1.0 - 1e-12 {
            return M3::IDENTITY;
        }
        if c < -1.0 + 1e-12 {
            // 180 degrees about any perpendicular axis
            let axis = if f.x.abs() < 0.9 {
                f.cross(v3(1.0, 0.0, 0.0))
            } else {
                f.cross(v3(0.0, 1.0, 0.0))
            }
            .norm();
            return M3::axis_angle(axis, std::f64::consts::PI);
        }
        let axis = f.cross(t);
        let s = axis.len();
        M3::axis_angle(axis / s, s.atan2(c))
    }
    pub fn axis_angle(a: V3, ang: f64) -> M3 {
        let (s, c) = ang.sin_cos();
        let t = 1.0 - c;
        M3 {
            r: [
                v3(
                    t * a.x * a.x + c,
                    t * a.x * a.y - s * a.z,
                    t * a.x * a.z + s * a.y,
                ),
                v3(
                    t * a.x * a.y + s * a.z,
                    t * a.y * a.y + c,
                    t * a.y * a.z - s * a.x,
                ),
                v3(
                    t * a.x * a.z - s * a.y,
                    t * a.y * a.z + s * a.x,
                    t * a.z * a.z + c,
                ),
            ],
        }
    }
}

/// Affine transform: p' = m * p + t.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub m: M3,
    pub t: V3,
}

impl Affine {
    pub const IDENTITY: Affine = Affine {
        m: M3::IDENTITY,
        t: V3::ZERO,
    };
    pub fn apply(&self, p: V3) -> V3 {
        self.m.mul_v(p) + self.t
    }
    pub fn apply_dir(&self, d: V3) -> V3 {
        self.m.mul_v(d)
    }
    /// self after other: (self ∘ other)(p) = self(other(p))
    pub fn then_after(&self, other: &Affine) -> Affine {
        Affine {
            m: self.m.mul(&other.m),
            t: self.m.mul_v(other.t) + self.t,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub lo: V3,
    pub hi: V3,
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb {
        lo: V3::splat_const(f64::INFINITY),
        hi: V3::splat_const(f64::NEG_INFINITY),
    };
    pub fn new(lo: V3, hi: V3) -> Aabb {
        Aabb { lo, hi }
    }
    pub fn around(c: V3, r: V3) -> Aabb {
        Aabb {
            lo: c - r,
            hi: c + r,
        }
    }
    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb {
            lo: self.lo.min(o.lo),
            hi: self.hi.max(o.hi),
        }
    }
    pub fn intersect(&self, o: &Aabb) -> Aabb {
        Aabb {
            lo: self.lo.max(o.lo),
            hi: self.hi.min(o.hi),
        }
    }
    pub fn grow(&self, d: f64) -> Aabb {
        Aabb {
            lo: self.lo - V3::splat(d),
            hi: self.hi + V3::splat(d),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.lo.x > self.hi.x || self.lo.y > self.hi.y || self.lo.z > self.hi.z
    }
    pub fn size(&self) -> V3 {
        self.hi - self.lo
    }
    pub fn center(&self) -> V3 {
        (self.lo + self.hi) * 0.5
    }
    /// Euclidean distance from p to the box (0 inside).
    #[inline]
    pub fn dist(&self, p: V3) -> f64 {
        let d = (self.lo - p).max(p - self.hi).max(V3::ZERO);
        d.len()
    }
    pub fn transformed(&self, a: &Affine) -> Aabb {
        let mut out = Aabb::EMPTY;
        for i in 0..8 {
            let c = v3(
                if i & 1 == 0 { self.lo.x } else { self.hi.x },
                if i & 2 == 0 { self.lo.y } else { self.hi.y },
                if i & 4 == 0 { self.lo.z } else { self.hi.z },
            );
            let q = a.apply(c);
            out.lo = out.lo.min(q);
            out.hi = out.hi.max(q);
        }
        out
    }
}

impl V3 {
    pub const fn splat_const(v: f64) -> V3 {
        v3(v, v, v)
    }
}

#[inline]
pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    x.max(lo).min(hi)
}

#[inline]
pub fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Distance from p to segment ab, and the parameter t in [0,1] of the closest point.
#[inline]
pub fn seg_dist(p: V3, a: V3, b: V3) -> (f64, f64) {
    let ab = b - a;
    let l2 = ab.len2();
    let t = if l2 > 0.0 {
        clamp((p - a).dot(ab) / l2, 0.0, 1.0)
    } else {
        0.0
    };
    ((p - (a + ab * t)).len(), t)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn euler_matches_axes() {
        let m = M3::euler_deg(v3(0.0, 90.0, 0.0));
        let p = m.mul_v(v3(0.0, 0.0, 1.0));
        assert!((p - v3(1.0, 0.0, 0.0)).len() < 1e-12);
    }
    #[test]
    fn from_to_works() {
        let m = M3::from_to(v3(0.0, 0.0, 1.0), v3(1.0, 1.0, 0.0).norm());
        let p = m.mul_v(v3(0.0, 0.0, 1.0));
        assert!((p - v3(1.0, 1.0, 0.0).norm()).len() < 1e-12);
    }
}
