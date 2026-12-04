//! From a parsed program to meshed, coloured, weighted parts.

use crate::field::{Falloff, NodeRef};
use crate::lang::interp::{Material, PoseDecl, Program, RefDecl, Shape};
use crate::math::*;
use crate::mesh::{self, Invariants, Mesh};
use crate::rig::{self, Bone, Weights};
use std::rc::Rc;

pub struct Part {
    pub name: String,
    pub shape: Rc<Shape>,
    pub mesh: Mesh,
    pub nrm: Vec<V3>,
    pub weights: Option<Weights>,
    pub inv: Invariants,
    pub voxel: f64,
    pub material: Material,
    pub ms: f64,
}

pub struct Scene {
    pub parts: Vec<Part>,
    pub bones: Vec<Bone>,
    pub poses: Vec<PoseDecl>,
    pub references: Vec<RefDecl>,
    pub unit: String,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct BuildOpts {
    /// Fail when a part is not a valid closed manifold solid.
    pub strict: bool,
    /// Multiply every voxel size (2.0 = coarse quick check).
    pub voxel_scale: f64,
    /// Refuse grids with more cells than this.
    pub max_cells: f64,
}

impl Default for BuildOpts {
    fn default() -> Self {
        BuildOpts { strict: true, voxel_scale: 1.0, max_cells: 6.0e8 }
    }
}

pub fn unit_to_m(u: &str) -> f64 {
    match u {
        "mm" => 0.001,
        "cm" => 0.01,
        "in" => 0.0254,
        "ft" => 0.3048,
        _ => 1.0,
    }
}

fn now_ms() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
    }
    #[cfg(target_arch = "wasm32")]
    {
        0.0
    }
}

pub fn mesh_shape(node: &NodeRef, shape: &Shape, voxel: f64) -> Mesh {
    let prof = std::env::var("SCULPTA_PROFILE").is_ok();
    let mut t = now_ms();
    let mut lap = |what: &str| {
        if prof {
            let n = now_ms();
            eprintln!("  {what}: {:.0} ms", n - t);
            t = n;
        }
    };
    let mut m = mesh::polygonize(node, voxel);
    m.compact();
    lap("polygonize");
    // marching tetrahedra oversamples; decimate first (by default to a third), then even out and re-project
    let target = shape.tris.unwrap_or(m.tri.len() / 3);
    if m.tri.len() > target {
        crate::decimate::decimate(&mut m, target);
    }
    lap("decimate");
    let rounds = shape.smooth.unwrap_or(2);
    // the vertices move only slightly between rounds: reuse the projection directions
    let mut grads = Vec::new();
    for _ in 0..rounds {
        m.taubin(1, None);
        m.project_cached(node, voxel, 2, &mut grads);
    }
    for st in &shape.mesh_strokes {
        let w: Vec<f64> = m.pos.iter().map(|p| st.amt.clamp(0.0, 1.0) * Falloff::Smooth.w((*p - st.at).len() / st.r)).collect();
        m.taubin(st.iters, Some(&w));
    }
    lap("smooth");
    m.col = node.colors(&m.pos);
    lap("color");
    m
}

pub fn build(prog: Program, opts: &BuildOpts) -> Result<Scene, String> {
    let mut warnings = Vec::new();
    let mut parts = Vec::new();
    // one default resolution for the whole scene, so small parts are not meshed absurdly finely
    let mut all = Aabb::EMPTY;
    for (_, shape) in &prog.parts {
        all = all.union(&shape.node.bounds);
    }
    let auto = (all.size().len() / 250.0).max(1e-6);
    for (name, shape) in &prog.parts {
        let t0 = now_ms();
        let b = shape.node.bounds;
        if b.is_empty() || !b.size().is_finite() {
            return Err(format!("part '{name}' is empty"));
        }
        let voxel = shape.voxel.or(prog.voxel).unwrap_or(auto) * opts.voxel_scale;
        let cells = (b.size().x / voxel + 4.0) * (b.size().y / voxel + 4.0) * (b.size().z / voxel + 4.0);
        if cells > opts.max_cells {
            return Err(format!(
                "part '{name}': voxel {voxel} is too fine for a {:.3} x {:.3} x {:.3} part ({cells:.0} cells); use a bigger voxel",
                b.size().x,
                b.size().y,
                b.size().z
            ));
        }
        let m = mesh_shape(&shape.node, shape, voxel);
        let inv = m.invariants();
        if inv.faces == 0 {
            return Err(format!(
                "part '{name}' has no surface at this resolution (too thin for voxel {voxel:.4}, carved away, or folded off the -side?)"
            ));
        }
        if opts.strict && !inv.valid_solid() {
            return Err(format!(
                "part '{name}' is not a valid solid (watertight={}, non-manifold edges={}, boundary edges={}, flipped={}, volume={:.4})",
                inv.watertight, inv.non_manifold_edges, inv.boundary_edges, inv.inconsistent_winding, inv.volume
            ));
        }
        if inv.components > 1 {
            warnings.push(format!("part '{name}' has {} separate pieces; blend them or give each its own name", inv.components));
        }
        let nrm = m.vertex_normals();
        let material = shape.mat.clone().unwrap_or(Material { name: name.clone(), color: V3::splat(0.7), metallic: 0.0, roughness: 0.5 });
        parts.push(Part { name: name.clone(), shape: shape.clone(), mesh: m, nrm, weights: None, inv, voxel, material, ms: now_ms() - t0 });
    }

    // skeleton: explicit bones, then bones carried by parts
    let mut bones = prog.bones.clone();
    for p in &parts {
        rig::merge_bones(&mut bones, &p.shape.bones);
    }
    let bones = rig::sort_bones(&bones);
    for b in &bones {
        if let Some(par) = &b.parent {
            if !bones.iter().any(|x| &x.name == par) {
                warnings.push(format!("bone '{}' has unknown parent '{}'", b.name, par));
            }
        }
    }
    if !bones.is_empty() {
        // parts that carry bones get automatic weights; the biggest of them is the "body"
        for p in parts.iter_mut() {
            if let Some(bn) = &p.shape.attach {
                let i = bones
                    .iter()
                    .position(|b| &b.name == bn)
                    .ok_or_else(|| format!("part '{}' is attached to unknown bone '{bn}'", p.name))?;
                p.weights = Some(rig::rigid_weights(p.mesh.pos.len(), i as u16));
            } else if !p.shape.bones.is_empty() {
                let mode = p.shape.weights.or(prog.weights).unwrap_or(rig::WeightMode::Heat);
                let t0 = now_ms();
                p.weights = Some(match mode {
                    rig::WeightMode::Distance => rig::auto_weights(&p.mesh.pos, &bones),
                    rig::WeightMode::Heat => {
                        // "inside" = within a quarter voxel of the solid, so bones just under thin skin still count
                        let node = p.shape.node.clone();
                        let tol = 0.25 * p.voxel;
                        let inside = move |q: V3| node.eval(q, tol) < tol;
                        // heat comes from the part's own bones and explicit bone(...)s, not from other parts' chains
                        let active: Vec<bool> =
                            bones.iter().map(|b| p.shape.bones.iter().chain(prog.bones.iter()).any(|x| x.name == b.name)).collect();
                        let (w, st) = rig::heat_weights(&p.mesh.pos, &p.mesh.tri, &p.nrm, &bones, &active, &inside);
                        if std::env::var("SCULPTA_PROFILE").is_ok() {
                            eprintln!(
                                "  heat weights '{}': {:.0} ms ({} verts, {} bones, region {} verts, CG iters max {} total {}, {} hidden)",
                                p.name,
                                now_ms() - t0,
                                st.verts,
                                st.bones_solved,
                                st.region_verts,
                                st.max_iters,
                                st.total_iters,
                                st.hidden
                            );
                        }
                        w
                    }
                });
                p.ms += now_ms() - t0;
            }
        }
        let body = parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.weights.is_some() && p.shape.attach.is_none())
            .max_by_key(|(_, p)| p.mesh.pos.len())
            .map(|(i, _)| i);
        // the rest (mane, armour, clothes...) copy weights from the nearest point of the body
        for i in 0..parts.len() {
            if parts[i].weights.is_some() {
                continue;
            }
            let w = match body {
                Some(bi) => rig::transfer_weights(&parts[i].mesh.pos, &parts[bi].mesh.pos, parts[bi].weights.as_ref().unwrap()),
                None => rig::auto_weights(&parts[i].mesh.pos, &bones),
            };
            parts[i].weights = Some(w);
        }
    }
    for pose in &prog.poses {
        for (bn, _) in &pose.rots {
            if !bones.iter().any(|b| &b.name == bn) {
                warnings.push(format!("pose '{}' rotates unknown bone '{bn}'", pose.name));
            }
        }
    }
    Ok(Scene { parts, bones, poses: prog.poses, references: prog.references, unit: prog.unit.unwrap_or_else(|| "m".into()), warnings })
}

impl Scene {
    pub fn bounds(&self) -> Aabb {
        let mut b = Aabb::EMPTY;
        for p in &self.parts {
            b = b.union(&p.inv.bounds);
        }
        b
    }

    /// Positions and normals of every part in a pose (or rest pose when None).
    pub fn posed(&self, pose: Option<&PoseDecl>) -> Vec<(Vec<V3>, Vec<V3>)> {
        let xf = pose.map(|p| rig::pose_transforms(&self.bones, &p.rots));
        self.parts
            .iter()
            .map(|p| match (&xf, &p.weights) {
                (Some(xf), Some(w)) => {
                    let pos = rig::skin(&p.mesh.pos, w, xf);
                    let mut m = p.mesh.clone();
                    m.pos = pos.clone();
                    (pos, m.vertex_normals())
                }
                _ => (p.mesh.pos.clone(), p.nrm.clone()),
            })
            .collect()
    }

    pub fn stats(&self) -> String {
        let mut s = String::new();
        for p in &self.parts {
            let i = &p.inv;
            let b = i.bounds;
            s += &format!(
                "- {}: V={} F={} {} genus={} pieces={} vol={:.5} area={:.4} bbox=[{:.3},{:.3},{:.3}]..[{:.3},{:.3},{:.3}] size=[{:.3},{:.3},{:.3}] voxel={:.4} {:.0}ms\n",
                p.name,
                i.verts,
                i.faces,
                if i.valid_solid() { "watertight" } else { "NOT-SOLID" },
                i.genus,
                i.components,
                i.volume,
                i.area,
                b.lo.x,
                b.lo.y,
                b.lo.z,
                b.hi.x,
                b.hi.y,
                b.hi.z,
                b.size().x,
                b.size().y,
                b.size().z,
                p.voxel,
                p.ms
            );
        }
        if !self.bones.is_empty() {
            let names: Vec<&str> = self.bones.iter().map(|b| b.name.as_str()).collect();
            s += &format!("skeleton: {} bones: {}\n", self.bones.len(), names.join(", "));
        }
        for p in &self.poses {
            s += &format!("pose: {}\n", p.name);
        }
        for w in &self.warnings {
            s += &format!("WARN: {w}\n");
        }
        s
    }
}
