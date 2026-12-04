//! Exporters: skinned glTF binary (.glb, Y-up, metres), OBJ and STL.

use crate::math::*;
use crate::scene::{unit_to_m, Scene};

/// Script Z-up -> glTF Y-up (x, z, -y), scaled to metres.
fn to_gltf(p: V3, s: f64) -> [f32; 3] {
    [(p.x * s) as f32, (p.z * s) as f32, (-p.y * s) as f32]
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            c if (c as u32) < 0x20 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

struct Buf {
    bin: Vec<u8>,
    views: Vec<String>,
    accessors: Vec<String>,
}

impl Buf {
    fn align(&mut self) {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
    }
    fn add(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.align();
        let off = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let t = target
            .map(|t| format!(",\"target\":{t}"))
            .unwrap_or_default();
        self.views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{off},\"byteLength\":{}{t}}}",
            bytes.len()
        ));
        self.views.len() - 1
    }
    fn acc(
        &mut self,
        view: usize,
        ctype: u32,
        count: usize,
        ty: &str,
        minmax: Option<([f32; 3], [f32; 3])>,
        normalized: bool,
    ) -> usize {
        let mm = minmax
            .map(|(lo, hi)| {
                format!(
                    ",\"min\":[{},{},{}],\"max\":[{},{},{}]",
                    lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
                )
            })
            .unwrap_or_default();
        let nz = if normalized {
            ",\"normalized\":true"
        } else {
            ""
        };
        self.accessors.push(format!(
            "{{\"bufferView\":{view},\"componentType\":{ctype},\"count\":{count},\"type\":\"{ty}\"{mm}{nz}}}"
        ));
        self.accessors.len() - 1
    }
}

fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn glb(scene: &Scene) -> Vec<u8> {
    let s = unit_to_m(&scene.unit);
    let mut b = Buf {
        bin: Vec::new(),
        views: Vec::new(),
        accessors: Vec::new(),
    };
    let mut meshes = Vec::new();
    let mut materials = Vec::new();
    let mut nodes: Vec<String> = Vec::new();
    let skinned = !scene.bones.is_empty();

    // joints first so their node indices are 0..nbones
    let nb = scene.bones.len();
    for (i, bone) in scene.bones.iter().enumerate() {
        let parent_head = bone
            .parent
            .as_ref()
            .and_then(|p| scene.bones.iter().find(|x| &x.name == p))
            .map(|p| p.head)
            .unwrap_or(V3::ZERO);
        let t = to_gltf(bone.head - parent_head, s);
        let children: Vec<String> = scene
            .bones
            .iter()
            .enumerate()
            .filter(|(_, c)| c.parent.as_deref() == Some(bone.name.as_str()))
            .map(|(j, _)| j.to_string())
            .collect();
        let ch = if children.is_empty() {
            String::new()
        } else {
            format!(",\"children\":[{}]", children.join(","))
        };
        let _ = i;
        nodes.push(format!(
            "{{\"name\":{},\"translation\":[{},{},{}]{ch}}}",
            json_str(&bone.name),
            t[0],
            t[1],
            t[2]
        ));
    }
    let mut skin_json = String::new();
    if skinned {
        let mut ibm = Vec::with_capacity(nb * 16);
        for bone in &scene.bones {
            let h = to_gltf(bone.head, s);
            // column-major translation by -head
            ibm.extend_from_slice(&[
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -h[0], -h[1], -h[2],
                1.0,
            ]);
        }
        let v = b.add(&f32s(&ibm), None);
        let a = b.acc(v, 5126, nb, "MAT4", None, false);
        let roots: Vec<usize> = (0..nb)
            .filter(|&i| scene.bones[i].parent.is_none())
            .collect();
        let joints: Vec<String> = (0..nb).map(|i| i.to_string()).collect();
        skin_json =
            format!(
            "\"skins\":[{{\"name\":\"armature\",\"inverseBindMatrices\":{a},\"joints\":[{}]{}}}],",
            joints.join(","),
            if roots.len() == 1 { format!(",\"skeleton\":{}", roots[0]) } else { String::new() }
        );
    }

    for (pi, part) in scene.parts.iter().enumerate() {
        let m = &part.mesh;
        let pos: Vec<[f32; 3]> = m.pos.iter().map(|p| to_gltf(*p, s)).collect();
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &pos {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let flat: Vec<f32> = pos.iter().flatten().cloned().collect();
        let vp = b.add(&f32s(&flat), Some(34962));
        let ap = b.acc(vp, 5126, pos.len(), "VEC3", Some((lo, hi)), false);
        let nf: Vec<f32> = part.nrm.iter().flat_map(|n| to_gltf(*n, 1.0)).collect();
        let vn = b.add(&f32s(&nf), Some(34962));
        let an = b.acc(vn, 5126, pos.len(), "VEC3", None, false);
        let cf: Vec<f32> = m
            .col
            .iter()
            .flat_map(|c| [c.x as f32, c.y as f32, c.z as f32])
            .collect();
        let vc = b.add(&f32s(&cf), Some(34962));
        let ac = b.acc(vc, 5126, pos.len(), "VEC3", None, false);
        let idx: Vec<u8> = m
            .tri
            .iter()
            .flatten()
            .flat_map(|i| i.to_le_bytes())
            .collect();
        let vi = b.add(&idx, Some(34963));
        let ai = b.acc(vi, 5125, m.tri.len() * 3, "SCALAR", None, false);
        let mut attrs = format!("\"POSITION\":{ap},\"NORMAL\":{an},\"COLOR_0\":{ac}");
        if let (true, Some(w)) = (skinned, &part.weights) {
            let j: Vec<u8> = w
                .iter()
                .flat_map(|ws| ws.iter().flat_map(|(b, _)| b.to_le_bytes()))
                .collect();
            let vj = b.add(&j, Some(34962));
            let aj = b.acc(vj, 5123, pos.len(), "VEC4", None, false);
            let wf: Vec<f32> = w.iter().flat_map(|ws| ws.iter().map(|(_, x)| *x)).collect();
            let vw = b.add(&f32s(&wf), Some(34962));
            let aw = b.acc(vw, 5126, pos.len(), "VEC4", None, false);
            attrs += &format!(",\"JOINTS_0\":{aj},\"WEIGHTS_0\":{aw}");
        }
        let mat = &part.material;
        materials.push(format!(
            "{{\"name\":{},\"pbrMetallicRoughness\":{{\"baseColorFactor\":[1,1,1,1],\"metallicFactor\":{},\"roughnessFactor\":{}}}}}",
            json_str(&mat.name),
            mat.metallic,
            mat.roughness
        ));
        meshes.push(format!(
            "{{\"name\":{},\"primitives\":[{{\"attributes\":{{{attrs}}},\"indices\":{ai},\"material\":{pi}}}]}}",
            json_str(&part.name)
        ));
        let skin = if skinned && part.weights.is_some() {
            ",\"skin\":0"
        } else {
            ""
        };
        nodes.push(format!(
            "{{\"name\":{},\"mesh\":{pi}{skin}}}",
            json_str(&part.name)
        ));
    }
    let root_children: Vec<String> = (0..nb)
        .filter(|&i| scene.bones[i].parent.is_none())
        .map(|i| i.to_string())
        .chain((0..scene.parts.len()).map(|i| (nb + i).to_string()))
        .collect();
    nodes.push(format!(
        "{{\"name\":\"sculpta\",\"children\":[{}]}}",
        root_children.join(",")
    ));
    let root = nodes.len() - 1;
    b.align();
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"sculpta {}\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[{root}]}}],\"nodes\":[{}],\"meshes\":[{}],\"materials\":[{}],{skin_json}\"accessors\":[{}],\"bufferViews\":[{}],\"buffers\":[{{\"byteLength\":{}}}]}}",
        env!("CARGO_PKG_VERSION"),
        nodes.join(","),
        meshes.join(","),
        materials.join(","),
        b.accessors.join(","),
        b.views.join(","),
        b.bin.len()
    );
    let mut jb = json.into_bytes();
    while jb.len() % 4 != 0 {
        jb.push(b' ');
    }
    let total = 12 + 8 + jb.len() + 8 + b.bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&jb);
    out.extend_from_slice(&(b.bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&b.bin);
    out
}

pub fn obj(scene: &Scene) -> String {
    let mut o = String::from("# sculpta\n");
    let mut base = 1;
    for p in &scene.parts {
        o += &format!("o {}\n", p.name);
        for (v, c) in p.mesh.pos.iter().zip(p.mesh.col.iter()) {
            o += &format!(
                "v {:.6} {:.6} {:.6} {:.4} {:.4} {:.4}\n",
                v.x, v.y, v.z, c.x, c.y, c.z
            );
        }
        for n in &p.nrm {
            o += &format!("vn {:.5} {:.5} {:.5}\n", n.x, n.y, n.z);
        }
        for t in &p.mesh.tri {
            let (a, b, c) = (
                t[0] as usize + base,
                t[1] as usize + base,
                t[2] as usize + base,
            );
            o += &format!("f {a}//{a} {b}//{b} {c}//{c}\n");
        }
        base += p.mesh.pos.len();
    }
    o
}

pub fn stl(scene: &Scene) -> Vec<u8> {
    let n: usize = scene.parts.iter().map(|p| p.mesh.tri.len()).sum();
    let mut o = vec![0u8; 80];
    o[..15].copy_from_slice(b"sculpta binary ");
    o.extend_from_slice(&(n as u32).to_le_bytes());
    for p in &scene.parts {
        for t in &p.mesh.tri {
            let (a, b, c) = (
                p.mesh.pos[t[0] as usize],
                p.mesh.pos[t[1] as usize],
                p.mesh.pos[t[2] as usize],
            );
            let nrm = (b - a).cross(c - a).norm();
            for v in [nrm, a, b, c] {
                for k in 0..3 {
                    o.extend_from_slice(&(v.get(k) as f32).to_le_bytes());
                }
            }
            o.extend_from_slice(&[0, 0]);
        }
    }
    o
}
