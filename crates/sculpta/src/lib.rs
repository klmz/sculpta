//! sculpta: a headless, deterministic sculpting engine.
//!
//! A short script (bones, soft shapes, sculpt strokes) becomes clean, watertight, rigged meshes.
//! See `SPEC.md` for the language.

pub mod decimate;
pub mod export;
pub mod field;
pub mod lang;
pub mod math;
pub mod mesh;
pub mod png;
pub mod render;
pub mod rig;
pub mod scene;

pub use scene::{BuildOpts, Scene};

/// The language reference, as printed by `sculpta spec`.
pub const SPEC: &str = include_str!("../../../SPEC.md");

/// Run a script and mesh every part.
pub fn eval(src: &str, opts: &BuildOpts) -> Result<Scene, String> {
    let prog = lang::run(src)?;
    if prog.parts.is_empty() {
        return Err(
            "the script defines no parts: assign a shape to a name (body = sphere(1))".into(),
        );
    }
    scene::build(prog, opts)
}

/// Render the scene: one pane per view, plus reference images loaded through `load`.
pub fn render_views(
    scene: &Scene,
    views: &[render::View],
    size: usize,
    refs: &[render::Reference],
) -> Vec<u8> {
    let posed = scene.posed(None);
    let rm: Vec<render::RMesh> = scene
        .parts
        .iter()
        .zip(posed.iter())
        .map(|(p, (pos, nrm))| render::RMesh {
            pos,
            nrm,
            col: &p.mesh.col,
            tri: &p.mesh.tri,
        })
        .collect();
    let panes: Vec<Vec<render::RMesh>> = vec![rm];
    let opts = render::RenderOpts {
        size,
        views: views.to_vec(),
        references: refs,
        labels: vec![],
    };
    render::render(&panes, &scene.bounds(), &opts)
}

/// Render every pose (rest pose first) side by side from one view.
pub fn render_poses(scene: &Scene, view: render::View, size: usize) -> Vec<u8> {
    let mut sets = vec![scene.posed(None)];
    let mut labels = vec!["REST".to_string()];
    for p in &scene.poses {
        sets.push(scene.posed(Some(p)));
        labels.push(p.name.to_uppercase());
    }
    let mut bounds = Aabb::EMPTY;
    for set in &sets {
        for (pos, _) in set {
            for q in pos {
                bounds.lo = bounds.lo.min(*q);
                bounds.hi = bounds.hi.max(*q);
            }
        }
    }
    let panes: Vec<Vec<render::RMesh>> = sets
        .iter()
        .map(|set| {
            scene
                .parts
                .iter()
                .zip(set.iter())
                .map(|(p, (pos, nrm))| render::RMesh {
                    pos,
                    nrm,
                    col: &p.mesh.col,
                    tri: &p.mesh.tri,
                })
                .collect()
        })
        .collect();
    let views = vec![view; panes.len()];
    let opts = render::RenderOpts {
        size: size * panes.len().min(4) / 2,
        views,
        references: &[],
        labels,
    };
    render::render(&panes, &bounds, &opts)
}

use math::Aabb;
