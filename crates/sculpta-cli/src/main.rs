//! sculpta command line.
//!
//!   sculpta eval [--strict|--no-strict] [--render out.png] [--views side,front,top,iso] [--size 800]
//!                [--poses poses.png] [--out model.glb|.obj|.stl ...] [--coarse 2] [--quiet] [file|-]
//!   sculpta spec

use sculpta::render::{Reference, View};
use std::io::Read;
use std::time::Instant;

fn usage() -> ! {
    eprintln!(
        "usage:\n  sculpta eval [--no-strict] [--render out.png] [--views side,front,top,iso] [--size N]\n               [--poses poses.png] [--pose-view side] [--out file.glb|.obj|.stl]... [--coarse F] [file|-]\n  sculpta spec"
    );
    std::process::exit(2)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("spec") => print!("{}", sculpta::SPEC),
        Some("eval") => std::process::exit(eval(&args[1..])),
        Some("--version") | Some("-V") => println!("sculpta {}", env!("CARGO_PKG_VERSION")),
        _ => usage(),
    }
}

fn eval(args: &[String]) -> i32 {
    let mut strict = true;
    let mut render: Option<String> = None;
    let mut poses: Option<String> = None;
    let mut pose_view = View::Side;
    let mut views = vec![View::Side, View::Front, View::Top, View::Iso];
    let mut size = 800usize;
    let mut outs: Vec<String> = Vec::new();
    let mut file: Option<String> = None;
    let mut coarse = 1.0;
    let mut quiet = false;
    let mut i = 0;
    let need = |i: usize| -> String { args.get(i + 1).cloned().unwrap_or_else(|| usage()) };
    while i < args.len() {
        match args[i].as_str() {
            "--strict" => strict = true,
            "--no-strict" => strict = false,
            "--quiet" | "-q" => quiet = true,
            "--render" => {
                render = Some(need(i));
                i += 1;
            }
            "--poses" => {
                poses = Some(need(i));
                i += 1;
            }
            "--pose-view" => {
                pose_view = View::parse(&need(i)).unwrap_or_else(|| usage());
                i += 1;
            }
            "--views" | "--view" => {
                let v = need(i);
                views = if v == "quad" {
                    vec![View::Side, View::Front, View::Top, View::Iso]
                } else {
                    v.split(',')
                        .map(|s| View::parse(s.trim()).unwrap_or_else(|| usage()))
                        .collect()
                };
                i += 1;
            }
            "--size" => {
                size = need(i).parse().unwrap_or_else(|_| usage());
                i += 1;
            }
            "--out" => {
                outs.push(need(i));
                i += 1;
            }
            "--coarse" => {
                coarse = need(i).parse().unwrap_or_else(|_| usage());
                i += 1;
            }
            s if !s.starts_with("--") || s == "-" => file = Some(s.to_string()),
            _ => usage(),
        }
        i += 1;
    }
    let src = match file.as_deref() {
        None | Some("-") => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).expect("read stdin");
            s
        }
        Some(f) => match std::fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("ERR cannot read {f}: {e}");
                return 1;
            }
        },
    };
    let base_dir = file
        .as_deref()
        .and_then(|f| std::path::Path::new(f).parent().map(|p| p.to_path_buf()))
        .unwrap_or_default();
    let t0 = Instant::now();
    let opts = sculpta::BuildOpts {
        strict,
        voxel_scale: coarse,
        ..Default::default()
    };
    let scene = match sculpta::eval(&src, &opts) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERR: {e}");
            return 1;
        }
    };
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    if !quiet {
        print!("{}", scene.stats());
        println!("ok in {ms:.0} ms");
    }
    // references
    let mut refs = Vec::new();
    for r in &scene.references {
        let path = base_dir.join(&r.file);
        match std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|b| sculpta::png::decode(&b))
        {
            Ok(img) => {
                let Some(view) = View::parse(&r.view) else {
                    eprintln!("WARN: reference view '{}' unknown", r.view);
                    continue;
                };
                refs.push(Reference {
                    view,
                    img,
                    height: r.height,
                    center: r.center,
                    ground: r.ground,
                    opacity: r.opacity,
                });
            }
            Err(e) => eprintln!("WARN: reference {}: {e}", path.display()),
        }
    }
    for r in &refs {
        let posed = scene.posed(None);
        let rm: Vec<sculpta::render::RMesh> = scene
            .parts
            .iter()
            .zip(posed.iter())
            .map(|(p, (pos, nrm))| sculpta::render::RMesh {
                pos,
                nrm,
                col: &p.mesh.col,
                tri: &p.mesh.tri,
            })
            .collect();
        let iou = sculpta::render::silhouette_iou(&rm, &scene.bounds(), r, 400);
        println!("silhouette {}: {:.1}%", r.view.name(), iou * 100.0);
    }
    if let Some(path) = render {
        let png = sculpta::render_views(&scene, &views, size, &refs);
        if let Err(e) = std::fs::write(&path, png) {
            eprintln!("ERR writing {path}: {e}");
            return 1;
        }
    }
    if let Some(path) = poses {
        let png = sculpta::render_poses(&scene, pose_view, size);
        if let Err(e) = std::fs::write(&path, png) {
            eprintln!("ERR writing {path}: {e}");
            return 1;
        }
    }
    for path in outs {
        let lower = path.to_lowercase();
        let r = if lower.ends_with(".glb") {
            std::fs::write(&path, sculpta::export::glb(&scene))
        } else if lower.ends_with(".obj") {
            std::fs::write(&path, sculpta::export::obj(&scene))
        } else if lower.ends_with(".stl") {
            std::fs::write(&path, sculpta::export::stl(&scene))
        } else {
            eprintln!("ERR: unknown export format for {path} (glb, obj, stl)");
            return 1;
        };
        if let Err(e) = r {
            eprintln!("ERR writing {path}: {e}");
            return 1;
        }
    }
    0
}
