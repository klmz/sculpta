//! Zero-GPU software renderer: orthographic views with a z-buffer, smooth shading, 2x supersampling,
//! optional reference images behind the matching view, and silhouette scoring.

use crate::math::*;
use crate::png;

pub struct RMesh<'a> {
    pub pos: &'a [V3],
    pub nrm: &'a [V3],
    pub col: &'a [V3],
    pub tri: &'a [[u32; 3]],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Side,
    Front,
    Back,
    Top,
    Iso,
}

impl View {
    pub fn parse(s: &str) -> Option<View> {
        Some(match s {
            "side" | "left" | "f" => View::Side,
            "front" | "r" => View::Front,
            "back" => View::Back,
            "top" | "t" => View::Top,
            "iso" => View::Iso,
            _ => return None,
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            View::Side => "SIDE",
            View::Front => "FRONT",
            View::Back => "BACK",
            View::Top => "TOP",
            View::Iso => "ISO",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            View::Side => "side",
            View::Front => "front",
            View::Back => "back",
            View::Top => "top",
            View::Iso => "iso",
        }
    }
    /// (right, up, toward-camera) unit vectors in world space (Z up, +X = front of the model).
    pub fn basis(self) -> (V3, V3, V3) {
        match self {
            // camera at -Y looking +Y: model's front (+X) points right
            View::Side => (v3(1.0, 0.0, 0.0), v3(0.0, 0.0, 1.0), v3(0.0, -1.0, 0.0)),
            // camera at +X looking -X
            View::Front => (v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0), v3(1.0, 0.0, 0.0)),
            View::Back => (v3(0.0, -1.0, 0.0), v3(0.0, 0.0, 1.0), v3(-1.0, 0.0, 0.0)),
            View::Top => (v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)),
            View::Iso => {
                let back = v3(0.85, -1.0, 0.75).norm();
                let right = v3(0.0, 0.0, 1.0).cross(back).norm();
                let up = back.cross(right).norm();
                (right, up, back)
            }
        }
    }
}

/// A reference picture shown behind one view, scaled so `height` model units span its height,
/// with its bottom edge at screen height `ground` and horizontally centred at `center`.
pub struct Reference {
    pub view: View,
    pub img: png::Image,
    pub height: f64,
    pub center: f64,
    pub ground: f64,
    pub opacity: f64,
}

pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<f32>,
    pub depth: Vec<f32>,
    pub mask: Vec<bool>,
}

impl Frame {
    fn new(w: usize, h: usize) -> Frame {
        let mut rgb = vec![0.0; w * h * 3];
        for y in 0..h {
            let t = y as f32 / h as f32;
            let c = [0.97 - 0.07 * t, 0.97 - 0.06 * t, 0.98 - 0.03 * t];
            for x in 0..w {
                rgb[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&c);
            }
        }
        Frame {
            w,
            h,
            rgb,
            depth: vec![f32::INFINITY; w * h],
            mask: vec![false; w * h],
        }
    }
}

/// Scale and offset that map world points to screen for a view; shared by panes and references.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub view: View,
    pub scale: f64,
    pub cx: f64,
    pub cy: f64,
    pub w: usize,
    pub h: usize,
}

impl Camera {
    pub fn fit(view: View, b: &Aabb, w: usize, h: usize, margin: f64) -> Camera {
        let (r, u, _) = view.basis();
        let (mut lo_r, mut hi_r, mut lo_u, mut hi_u) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for i in 0..8 {
            let c = v3(
                if i & 1 == 0 { b.lo.x } else { b.hi.x },
                if i & 2 == 0 { b.lo.y } else { b.hi.y },
                if i & 4 == 0 { b.lo.z } else { b.hi.z },
            );
            lo_r = lo_r.min(c.dot(r));
            hi_r = hi_r.max(c.dot(r));
            lo_u = lo_u.min(c.dot(u));
            hi_u = hi_u.max(c.dot(u));
        }
        let sw = (hi_r - lo_r).max(1e-9);
        let sh = (hi_u - lo_u).max(1e-9);
        let scale =
            ((w as f64 * (1.0 - 2.0 * margin)) / sw).min((h as f64 * (1.0 - 2.0 * margin)) / sh);
        Camera {
            view,
            scale,
            cx: (lo_r + hi_r) * 0.5,
            cy: (lo_u + hi_u) * 0.5,
            w,
            h,
        }
    }
    /// world -> (pixel x, pixel y, depth toward camera)
    pub fn project(&self, p: V3) -> (f64, f64, f64) {
        let (r, u, b) = self.view.basis();
        let x = (p.dot(r) - self.cx) * self.scale + self.w as f64 * 0.5;
        let y = self.h as f64 * 0.5 - (p.dot(u) - self.cy) * self.scale;
        (x, y, -p.dot(b))
    }
    /// screen-space world coordinates (right, up) of a pixel
    pub fn unproject(&self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - self.w as f64 * 0.5) / self.scale + self.cx,
            (self.h as f64 * 0.5 - y) / self.scale + self.cy,
        )
    }
}

fn raster(frame: &mut Frame, cam: &Camera, meshes: &[RMesh]) {
    let (_, _, toward) = cam.view.basis();
    let light = (toward * 0.8 + v3(-0.3, 0.2, 0.9)).norm();
    for m in meshes {
        let proj: Vec<(f64, f64, f64)> = m.pos.iter().map(|p| cam.project(*p)).collect();
        for t in m.tri {
            let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
            let (pa, pb, pc) = (proj[a], proj[b], proj[c]);
            let area = (pb.0 - pa.0) * (pc.1 - pa.1) - (pb.1 - pa.1) * (pc.0 - pa.0);
            if area.abs() < 1e-12 {
                continue;
            }
            let minx = pa.0.min(pb.0).min(pc.0).floor().max(0.0) as i64;
            let maxx = pa.0.max(pb.0).max(pc.0).ceil().min(frame.w as f64 - 1.0) as i64;
            let miny = pa.1.min(pb.1).min(pc.1).floor().max(0.0) as i64;
            let maxy = pa.1.max(pb.1).max(pc.1).ceil().min(frame.h as f64 - 1.0) as i64;
            for y in miny..=maxy {
                for x in minx..=maxx {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let w0 = ((pb.0 - px) * (pc.1 - py) - (pb.1 - py) * (pc.0 - px)) / area;
                    let w1 = ((pc.0 - px) * (pa.1 - py) - (pc.1 - py) * (pa.0 - px)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                        continue;
                    }
                    let z = (w0 * pa.2 + w1 * pb.2 + w2 * pc.2) as f32;
                    let idx = y as usize * frame.w + x as usize;
                    if z >= frame.depth[idx] {
                        continue;
                    }
                    frame.depth[idx] = z;
                    frame.mask[idx] = true;
                    let mut n = (m.nrm[a] * w0 + m.nrm[b] * w1 + m.nrm[c] * w2).norm();
                    if n.dot(toward) < 0.0 {
                        n = -n;
                    }
                    let col = m.col[a] * w0 + m.col[b] * w1 + m.col[c] * w2;
                    let diff = n.dot(light).max(0.0);
                    let rim = (1.0 - n.dot(toward).max(0.0)).powi(3) * 0.25;
                    let spec = n.dot((light + toward).norm()).max(0.0).powi(40) * 0.18;
                    let shade = 0.28 + 0.72 * diff;
                    for k in 0..3 {
                        let v = col.get(k) * shade + rim + spec;
                        frame.rgb[idx * 3 + k] = v as f32;
                    }
                }
            }
        }
    }
}

fn draw_reference(frame: &mut Frame, cam: &Camera, r: &Reference) {
    let img = &r.img;
    let ppu = img.h as f64 / r.height; // image pixels per model unit
    for y in 0..frame.h {
        for x in 0..frame.w {
            let (wr, wu) = cam.unproject(x as f64 + 0.5, y as f64 + 0.5);
            let ix = (wr - r.center) * ppu + img.w as f64 * 0.5;
            let iy = img.h as f64 - (wu - r.ground) * ppu;
            if ix < 0.0 || iy < 0.0 || ix >= img.w as f64 || iy >= img.h as f64 {
                continue;
            }
            let k = (iy as usize * img.w as usize + ix as usize) * 4;
            let a = img.rgba[k + 3] as f64 / 255.0 * r.opacity;
            let idx = (y * frame.w + x) * 3;
            for c in 0..3 {
                let v = img.rgba[k + c] as f64 / 255.0;
                frame.rgb[idx + c] = (frame.rgb[idx + c] as f64 * (1.0 - a) + v * a) as f32;
            }
        }
    }
}

/// Fraction of overlap between the model silhouette and the reference's dark (non-background) pixels.
pub fn silhouette_iou(meshes: &[RMesh], bounds: &Aabb, r: &Reference, size: usize) -> f64 {
    let cam = Camera::fit(r.view, bounds, size, size, 0.08);
    let mut f = Frame::new(size, size);
    raster(&mut f, &cam, meshes);
    let img = &r.img;
    let ppu = img.h as f64 / r.height;
    let (mut inter, mut uni) = (0usize, 0usize);
    for y in 0..size {
        for x in 0..size {
            let (wr, wu) = cam.unproject(x as f64 + 0.5, y as f64 + 0.5);
            let ix = (wr - r.center) * ppu + img.w as f64 * 0.5;
            let iy = img.h as f64 - (wu - r.ground) * ppu;
            let ref_in = if ix < 0.0 || iy < 0.0 || ix >= img.w as f64 || iy >= img.h as f64 {
                false
            } else {
                let k = (iy as usize * img.w as usize + ix as usize) * 4;
                let lum =
                    (img.rgba[k] as u32 + img.rgba[k + 1] as u32 + img.rgba[k + 2] as u32) / 3;
                img.rgba[k + 3] > 128 && lum < 200
            };
            let m = f.mask[y * size + x];
            if m && ref_in {
                inter += 1;
            }
            if m || ref_in {
                uni += 1;
            }
        }
    }
    if uni == 0 {
        0.0
    } else {
        inter as f64 / uni as f64
    }
}

pub struct RenderOpts<'a> {
    pub size: usize,
    pub views: Vec<View>,
    pub references: &'a [Reference],
    pub labels: Vec<String>,
}

/// Render one pane per view (2x2 grid for 4 views, a row otherwise) and return PNG bytes.
/// `panes` holds the meshes per pane (so pose renders can show different poses side by side).
pub fn render(panes: &[Vec<RMesh>], bounds: &Aabb, opts: &RenderOpts) -> Vec<u8> {
    let n = opts.views.len().max(1);
    let (cols, rows) = if n == 4 { (2, 2) } else { (n, 1) };
    let pane = if n == 4 {
        opts.size / 2
    } else {
        opts.size / n.min(4)
    }
    .max(64);
    let ss = 2; // supersampling
    let (w, h) = (pane * cols, pane * rows);
    let mut out = vec![0u8; w * h * 3];
    for (i, view) in opts.views.iter().enumerate() {
        let meshes = &panes[i.min(panes.len() - 1)];
        let mut f = Frame::new(pane * ss, pane * ss);
        let cam = Camera::fit(*view, bounds, pane * ss, pane * ss, 0.06);
        for r in opts.references.iter().filter(|r| r.view == *view) {
            draw_reference(&mut f, &cam, r);
        }
        raster(&mut f, &cam, meshes);
        let (ox, oy) = ((i % cols) * pane, (i / cols) * pane);
        for y in 0..pane {
            for x in 0..pane {
                let mut acc = [0.0f32; 3];
                for sy in 0..ss {
                    for sx in 0..ss {
                        let k = ((y * ss + sy) * pane * ss + x * ss + sx) * 3;
                        for c in 0..3 {
                            acc[c] += f.rgb[k + c];
                        }
                    }
                }
                let o = ((oy + y) * w + ox + x) * 3;
                for c in 0..3 {
                    let v = (acc[c] / (ss * ss) as f32).clamp(0.0, 1.0);
                    out[o + c] = (v.powf(1.0 / 1.15) * 255.0 + 0.5) as u8;
                }
            }
        }
        let label = opts
            .labels
            .get(i)
            .cloned()
            .unwrap_or_else(|| view.label().to_string());
        text(&mut out, w, ox + 6, oy + 6, &label);
        // pane borders
        for x in ox..ox + pane {
            px(&mut out, w, x, oy, [200, 204, 212]);
        }
        for y in oy..oy + pane {
            px(&mut out, w, ox, y, [200, 204, 212]);
        }
    }
    png::encode_rgb(w as u32, h as u32, &out)
}

fn px(buf: &mut [u8], w: usize, x: usize, y: usize, c: [u8; 3]) {
    let i = (y * w + x) * 3;
    if i + 2 < buf.len() {
        buf[i..i + 3].copy_from_slice(&c);
    }
}

/// 5x7 bitmap font for labels.
fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0, 0, 0, 0, 0, 0x0C, 0x0C],
        ':' => [0, 0x0C, 0x0C, 0, 0x0C, 0x0C, 0],
        '-' => [0, 0, 0, 0x1F, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0x1F],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        _ => [0; 7],
    }
}

fn text(buf: &mut [u8], w: usize, x0: usize, y0: usize, s: &str) {
    let scale = 2;
    for (ci, ch) in s.chars().enumerate() {
        let g = glyph(ch);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits & (0x10 >> col) != 0 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            px(
                                buf,
                                w,
                                x0 + ci * 6 * scale + col * scale + dx,
                                y0 + row * scale + dy,
                                [70, 76, 90],
                            );
                        }
                    }
                }
            }
        }
    }
}
