//! A stdio MCP server for sculpta: JSON-RPC 2.0, one message per line.
//!
//! Tools: `sculpta_spec` (the language reference), `sculpta_eval` (stats + rendered views as PNG
//! images) and `sculpta_export` (write glb/obj/stl to a path).

pub mod json;

use json::{base64, Json};
use sculpta::render::{Reference, View};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The protocol version this server speaks natively.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// Versions we also accept when the client asks for them.
const SUPPORTED: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str =
    "sculpta turns a short script (bone chains, soft blended shapes, sculpt strokes) into watertight, rigged meshes. \
Read sculpta_spec once, write the whole script, run sculpta_eval and look at the render before changing anything; \
set poses=true to check the rig. Write files with sculpta_export.";

const TOOLS: &str = r#"[
{"name":"sculpta_spec","title":"sculpta language reference",
 "description":"Return SPEC.md: the sculpta script language (frame and units, primitives, blending, strokes, rigging, habits). Read it before writing a script.",
 "inputSchema":{"type":"object","properties":{},"additionalProperties":false},
 "annotations":{"readOnlyHint":true,"openWorldHint":false}},
{"name":"sculpta_eval","title":"Evaluate a sculpta script",
 "description":"Run a sculpta script, mesh every part and return the stats (per part: vertices, faces, watertight, genus, pieces, volume, bbox; skeleton; poses; warnings) plus a PNG render of the views. With poses=true also a render of the rest pose and every pose() side by side. Script errors come back as a tool error with the line number.",
 "inputSchema":{"type":"object","properties":{
   "source":{"type":"string","description":"The whole script."},
   "coarse":{"type":"number","description":"Voxel size multiplier; 2 = quick, coarser check. Default 1."},
   "views":{"type":"array","items":{"type":"string","enum":["side","front","back","top","iso"]},"description":"Views to render. Default side, front, top, iso."},
   "size":{"type":"integer","description":"Render size in pixels (128-2048). Default 800."},
   "poses":{"type":"boolean","description":"Also render the rest pose and every pose() side by side. Default false."},
   "pose_view":{"type":"string","enum":["side","front","back","top","iso"],"description":"View for the pose render. Default side."},
   "strict":{"type":"boolean","description":"Fail unless every part is a closed, manifold solid. Default true."},
   "base_dir":{"type":"string","description":"Directory that reference() image paths are relative to. Default: the server's working directory."}
 },"required":["source"],"additionalProperties":false},
 "annotations":{"readOnlyHint":true,"openWorldHint":false}},
{"name":"sculpta_export","title":"Export a sculpta model",
 "description":"Run a sculpta script and write the result to a file: glb (skinned, Y-up), obj or stl. Returns the absolute path and size in bytes; the mesh itself never goes through the conversation.",
 "inputSchema":{"type":"object","properties":{
   "source":{"type":"string","description":"The whole script."},
   "path":{"type":"string","description":"File to write (absolute, or relative to the server's working directory)."},
   "format":{"type":"string","enum":["glb","obj","stl"],"description":"Default: from the path's extension."},
   "coarse":{"type":"number","description":"Voxel size multiplier. Default 1."},
   "strict":{"type":"boolean","description":"Fail unless every part is a closed, manifold solid. Default true."}
 },"required":["source","path"],"additionalProperties":false},
 "annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":true,"openWorldHint":false}}
]"#;

/// JSON-RPC error codes.
const PARSE_ERROR: f64 = -32700.0;
const INVALID_REQUEST: f64 = -32600.0;
const METHOD_NOT_FOUND: f64 = -32601.0;
const INVALID_PARAMS: f64 = -32602.0;

#[derive(Default)]
pub struct Server {
    /// Directory relative paths resolve against (None: the process's working directory).
    pub cwd: Option<PathBuf>,
}

impl Server {
    pub fn new() -> Server {
        Server::default()
    }

    /// Handle one line of input. Returns the response line, or None for notifications.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let msg = match Json::parse(line) {
            Ok(m) => m,
            Err(e) => return Some(error(Json::Null, PARSE_ERROR, &format!("parse error: {e}")).encode()),
        };
        self.handle(&msg).map(|r| r.encode())
    }

    /// Handle one parsed message.
    pub fn handle(&mut self, msg: &Json) -> Option<Json> {
        let Json::Obj(_) = msg else {
            return Some(error(Json::Null, INVALID_REQUEST, "expected a JSON-RPC object (batches are not supported)"));
        };
        let id = msg.get("id").cloned();
        let Some(method) = msg.get("method").and_then(Json::as_str) else {
            // a response to something we never sent, or garbage
            return id
                .filter(|_| msg.get("result").is_none() && msg.get("error").is_none())
                .map(|id| error(id, INVALID_REQUEST, "missing method"));
        };
        let params = msg.get("params").cloned().unwrap_or(Json::Obj(vec![]));
        let Some(id) = id else {
            // notification (notifications/initialized, notifications/cancelled, ...): never answered
            return None;
        };
        let result = match method {
            "initialize" => Ok(initialize(&params)),
            "ping" => Ok(Json::Obj(vec![])),
            "tools/list" => Ok(Json::obj([("tools", Json::parse(TOOLS).expect("tool table is valid JSON"))])),
            "tools/call" => self.call(&params),
            _ => Err((METHOD_NOT_FOUND, format!("method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => Json::obj([("jsonrpc", Json::str("2.0")), ("id", id), ("result", r)]),
            Err((code, m)) => error(id, code, &m),
        })
    }

    fn call(&mut self, params: &Json) -> Result<Json, (f64, String)> {
        let name = params.get("name").and_then(Json::as_str).ok_or((INVALID_PARAMS, "tools/call needs a tool name".to_string()))?;
        let empty = Json::Obj(vec![]);
        let args = params.get("arguments").filter(|a| !a.is_null()).unwrap_or(&empty);
        if !matches!(args, Json::Obj(_)) {
            return Err((INVALID_PARAMS, "arguments must be an object".into()));
        }
        let out = match name {
            "sculpta_spec" => Ok(vec![text(sculpta::SPEC)]),
            "sculpta_eval" => self.eval(args),
            "sculpta_export" => self.export(args),
            _ => return Err((INVALID_PARAMS, format!("unknown tool: {name}"))),
        };
        Ok(match out {
            Ok(content) => Json::obj([("content", Json::Arr(content)), ("isError", Json::Bool(false))]),
            Err(e) => Json::obj([("content", Json::Arr(vec![text(&e)])), ("isError", Json::Bool(true))]),
        })
    }

    fn resolve(&self, p: &str) -> PathBuf {
        let p = Path::new(p);
        match &self.cwd {
            Some(c) if p.is_relative() => c.join(p),
            _ => p.to_path_buf(),
        }
    }

    fn eval(&self, args: &Json) -> Result<Vec<Json>, String> {
        let src = source(args)?;
        let opts = build_opts(args)?;
        let views = match args.get("views") {
            None | Some(Json::Null) => vec![View::Side, View::Front, View::Top, View::Iso],
            Some(Json::Str(s)) => parse_views(s.split(','))?,
            Some(Json::Arr(a)) => parse_views(a.iter().map(|v| v.as_str().unwrap_or("?")))?,
            Some(_) => return Err("views must be a list of view names".into()),
        };
        if views.is_empty() {
            return Err("views is empty".into());
        }
        let size = match args.get("size") {
            None | Some(Json::Null) => 800,
            Some(v) => v.as_f64().ok_or("size must be a number")?.clamp(128.0, 2048.0) as usize,
        };
        let poses = opt_bool(args, "poses")?.unwrap_or(false);
        let pose_view = match args.get("pose_view").and_then(Json::as_str) {
            None => View::Side,
            Some(s) => View::parse(s).ok_or_else(|| format!("unknown view '{s}' (side, front, back, top, iso)"))?,
        };
        let base_dir = match args.get("base_dir").and_then(Json::as_str) {
            Some(d) => self.resolve(d),
            None => self.cwd.clone().unwrap_or_default(),
        };

        let t0 = Instant::now();
        let scene = run(src, &opts)?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let mut report = scene.stats();
        report += &format!("ok in {ms:.0} ms\n");

        let mut refs = Vec::new();
        for r in &scene.references {
            let path = base_dir.join(&r.file);
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| sculpta::png::decode(&b)) {
                Ok(img) => match View::parse(&r.view) {
                    Some(view) => {
                        refs.push(Reference { view, img, height: r.height, center: r.center, ground: r.ground, opacity: r.opacity })
                    }
                    None => report += &format!("WARN: reference view '{}' unknown\n", r.view),
                },
                Err(e) => report += &format!("WARN: reference {}: {e}\n", path.display()),
            }
        }
        if !refs.is_empty() {
            let posed = scene.posed(None);
            let rm: Vec<sculpta::render::RMesh> = scene
                .parts
                .iter()
                .zip(posed.iter())
                .map(|(p, (pos, nrm))| sculpta::render::RMesh { pos, nrm, col: &p.mesh.col, tri: &p.mesh.tri })
                .collect();
            for r in &refs {
                let iou = sculpta::render::silhouette_iou(&rm, &scene.bounds(), r, 400);
                report += &format!("silhouette {}: {:.1}%\n", r.view.name(), iou * 100.0);
            }
        }

        let names: Vec<&str> = views.iter().map(|v| v.name()).collect();
        let png = guarded(|| sculpta::render_views(&scene, &views, size, &refs))?;
        let mut content = vec![text(&report), text(&format!("render: {}", names.join(", "))), image(&png)];
        if poses {
            if scene.poses.is_empty() {
                content.push(text("no pose() in the script: nothing to pose (add e.g. pose(\"step\", leg_1_l=(0, -20, 0)))"));
            } else {
                let mut labels = vec!["rest".to_string()];
                labels.extend(scene.poses.iter().map(|p| p.name.clone()));
                let png = guarded(|| sculpta::render_poses(&scene, pose_view, size))?;
                content.push(text(&format!("poses ({} view): {}", pose_view.name(), labels.join(", "))));
                content.push(image(&png));
            }
        }
        Ok(content)
    }

    fn export(&self, args: &Json) -> Result<Vec<Json>, String> {
        let src = source(args)?;
        let opts = build_opts(args)?;
        let path_arg = args.get("path").and_then(Json::as_str).filter(|p| !p.trim().is_empty()).ok_or("path is required")?;
        let path = self.resolve(path_arg);
        let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
        let format = match args.get("format").and_then(Json::as_str) {
            Some(f) => f.to_ascii_lowercase(),
            None => ext.clone().ok_or("give a format (glb, obj, stl) or a path with that extension")?,
        };
        if !matches!(format.as_str(), "glb" | "obj" | "stl") {
            return Err(format!("unknown format '{format}' (glb, obj, stl)"));
        }
        let t0 = Instant::now();
        let scene = run(src, &opts)?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let bytes = guarded(|| match format.as_str() {
            "glb" => sculpta::export::glb(&scene),
            "obj" => sculpta::export::obj(&scene).into_bytes(),
            _ => sculpta::export::stl(&scene),
        })?;
        std::fs::write(&path, &bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        let abs = std::fs::canonicalize(&path).unwrap_or(path);
        let mut report = format!("wrote {} ({} bytes, {format})\n", abs.display(), bytes.len());
        report += &scene.stats();
        report += &format!("ok in {ms:.0} ms\n");
        Ok(vec![text(&report)])
    }
}

fn initialize(params: &Json) -> Json {
    let asked = params.get("protocolVersion").and_then(Json::as_str).unwrap_or(PROTOCOL_VERSION);
    let version = if SUPPORTED.contains(&asked) { asked } else { PROTOCOL_VERSION };
    Json::obj([
        ("protocolVersion", Json::str(version)),
        ("capabilities", Json::obj([("tools", Json::obj([("listChanged", Json::Bool(false))]))])),
        (
            "serverInfo",
            Json::obj([("name", Json::str("sculpta")), ("title", Json::str("sculpta")), ("version", Json::str(env!("CARGO_PKG_VERSION")))]),
        ),
        ("instructions", Json::str(INSTRUCTIONS)),
    ])
}

fn error(id: Json, code: f64, message: &str) -> Json {
    Json::obj([
        ("jsonrpc", Json::str("2.0")),
        ("id", id),
        ("error", Json::obj([("code", Json::Num(code)), ("message", Json::str(message))])),
    ])
}

fn text(s: &str) -> Json {
    Json::obj([("type", Json::str("text")), ("text", Json::str(s))])
}

fn image(png: &[u8]) -> Json {
    Json::obj([("type", Json::str("image")), ("data", Json::Str(base64(png))), ("mimeType", Json::str("image/png"))])
}

fn source(args: &Json) -> Result<&str, String> {
    args.get("source").and_then(Json::as_str).ok_or_else(|| "source (the whole script, as a string) is required".to_string())
}

fn opt_bool(args: &Json, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(v) => v.as_bool().map(Some).ok_or_else(|| format!("{key} must be true or false")),
    }
}

fn build_opts(args: &Json) -> Result<sculpta::BuildOpts, String> {
    let coarse = match args.get("coarse") {
        None | Some(Json::Null) => 1.0,
        Some(v) => v.as_f64().filter(|c| *c > 0.0 && c.is_finite()).ok_or("coarse must be a positive number")?,
    };
    let strict = opt_bool(args, "strict")?.unwrap_or(true);
    Ok(sculpta::BuildOpts { strict, voxel_scale: coarse, ..Default::default() })
}

fn parse_views<'a>(names: impl Iterator<Item = &'a str>) -> Result<Vec<View>, String> {
    names.map(|n| View::parse(n.trim()).ok_or_else(|| format!("unknown view '{}' (side, front, back, top, iso)", n.trim()))).collect()
}

/// Run a script; a panic inside the engine becomes an error instead of killing the server.
fn run(src: &str, opts: &sculpta::BuildOpts) -> Result<sculpta::Scene, String> {
    guarded(|| sculpta::eval(src, opts))?
}

fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|p| {
        let m = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
        format!("internal error in the engine (please report): {m}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(s: &mut Server, line: &str) -> Json {
        Json::parse(&s.handle_line(line).expect("a response")).unwrap()
    }

    #[test]
    fn protocol_basics() {
        let mut s = Server::new();
        let r =
            req(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{}}}"#);
        assert_eq!(r.get("result").unwrap().get("protocolVersion").unwrap().as_str(), Some("2025-03-26"));
        let r = req(&mut s, r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#);
        assert_eq!(r.get("result").unwrap().get("protocolVersion").unwrap().as_str(), Some(PROTOCOL_VERSION));
        assert!(s.handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        let r = req(&mut s, r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#);
        assert_eq!(r.get("id").unwrap().as_str(), Some("p"));
        assert_eq!(r.get("result"), Some(&Json::Obj(vec![])));
        let r = req(&mut s, r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#);
        assert_eq!(r.get("error").unwrap().get("code").unwrap().as_f64(), Some(METHOD_NOT_FOUND));
        let r = req(&mut s, "{not json");
        assert_eq!(r.get("error").unwrap().get("code").unwrap().as_f64(), Some(PARSE_ERROR));
        let r = req(&mut s, r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope"}}"#);
        assert_eq!(r.get("error").unwrap().get("code").unwrap().as_f64(), Some(INVALID_PARAMS));
    }

    #[test]
    fn spec_and_errors() {
        let mut s = Server::new();
        let r = req(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"sculpta_spec","arguments":{}}}"#);
        let res = r.get("result").unwrap();
        assert_eq!(res.get("isError").unwrap().as_bool(), Some(false));
        assert!(res.get("content").unwrap().as_array().unwrap()[0].get("text").unwrap().as_str().unwrap().contains("# sculpta script"));
        let r = req(
            &mut s,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sculpta_eval","arguments":{"source":"a = 1\nbody = sphere(\n"}}}"#,
        );
        let res = r.get("result").unwrap();
        assert_eq!(res.get("isError").unwrap().as_bool(), Some(true));
        let msg = res.get("content").unwrap().as_array().unwrap()[0].get("text").unwrap().as_str().unwrap().to_string();
        assert!(msg.contains("line"), "{msg}");
        let r = req(
            &mut s,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sculpta_export","arguments":{"source":"body = sphere(1)"}}}"#,
        );
        assert_eq!(r.get("result").unwrap().get("isError").unwrap().as_bool(), Some(true));
    }
}
