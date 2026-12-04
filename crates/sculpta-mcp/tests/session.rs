//! Drive the real binary over stdin/stdout with a scripted session.

use sculpta_mcp::json::Json;
use std::io::Write;
use std::process::{Command, Stdio};

fn session(lines: &[String]) -> Vec<Json> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sculpta-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start sculpta-mcp");
    {
        let mut stdin = child.stdin.take().unwrap();
        for l in lines {
            writeln!(stdin, "{l}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().lines().map(|l| Json::parse(l).expect("each output line is JSON")).collect()
}

fn call(id: u32, name: &str, args: Json) -> String {
    Json::obj([
        ("jsonrpc", Json::str("2.0")),
        ("id", Json::Num(id as f64)),
        ("method", Json::str("tools/call")),
        ("params", Json::obj([("name", Json::str(name)), ("arguments", args)])),
    ])
    .encode()
}

fn content(r: &Json) -> &[Json] {
    r.get("result").unwrap().get("content").unwrap().as_array().unwrap()
}

#[test]
fn scripted_session() {
    let dir = std::env::temp_dir().join(format!("sculpta-mcp-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("ball.glb");
    let creature = "spine = chain([(0,0,1,0.3), (0.6,0,1,0.25)], name=\"spine\")\nbody = spine\npose(\"bend\", spine=(0, 20, 0))";
    let lines = vec![
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#.to_string(),
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_string(),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#.to_string(),
        call(3, "sculpta_eval", Json::obj([("source", Json::str("body = sphere(1)")), ("coarse", Json::Num(2.0)), ("size", Json::Num(256.0))])),
        call(4, "sculpta_eval", Json::obj([("source", Json::str("body = sphere(1)\nbad = nope(2)"))])),
        call(5, "sculpta_export", Json::obj([("source", Json::str("body = sphere(1)")), ("coarse", Json::Num(2.0)), ("path", Json::str(glb.to_str().unwrap()))])),
        call(
            6,
            "sculpta_eval",
            Json::obj([("source", Json::str(creature)), ("coarse", Json::Num(2.0)), ("size", Json::Num(200.0)), ("poses", Json::Bool(true)), ("views", Json::Arr(vec![Json::str("side")]))]),
        ),
        r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#.to_string(),
    ];
    let out = session(&lines);
    assert_eq!(out.len(), 7, "one response per request, none for the notification");
    for (i, r) in out.iter().enumerate() {
        assert_eq!(r.get("jsonrpc").unwrap().as_str(), Some("2.0"));
        assert_eq!(r.get("id").unwrap().as_f64(), Some(i as f64 + 1.0));
    }

    // initialize
    let init = out[0].get("result").unwrap();
    assert_eq!(init.get("protocolVersion").unwrap().as_str(), Some("2025-06-18"));
    assert!(init.get("capabilities").unwrap().get("tools").is_some());
    assert_eq!(init.get("serverInfo").unwrap().get("name").unwrap().as_str(), Some("sculpta"));

    // tools/list
    let tools = out[1].get("result").unwrap().get("tools").unwrap().as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.get("name").unwrap().as_str().unwrap()).collect();
    assert_eq!(names, ["sculpta_spec", "sculpta_eval", "sculpta_export"]);
    for t in tools {
        assert_eq!(t.get("inputSchema").unwrap().get("type").unwrap().as_str(), Some("object"));
    }

    // eval on a sphere: stats text + a PNG image
    let c = content(&out[2]);
    assert_eq!(out[2].get("result").unwrap().get("isError").unwrap().as_bool(), Some(false));
    let stats = c[0].get("text").unwrap().as_str().unwrap();
    assert!(stats.contains("- body:") && stats.contains("watertight"), "{stats}");
    let img = c.iter().find(|b| b.get("type").unwrap().as_str() == Some("image")).expect("an image block");
    assert_eq!(img.get("mimeType").unwrap().as_str(), Some("image/png"));
    assert!(img.get("data").unwrap().as_str().unwrap().starts_with("iVBORw0KGgo"), "base64 PNG signature");

    // script error -> tool error with the line
    assert_eq!(out[3].get("result").unwrap().get("isError").unwrap().as_bool(), Some(true));
    let msg = content(&out[3])[0].get("text").unwrap().as_str().unwrap();
    assert!(msg.contains("line 2"), "{msg}");

    // export writes the file and reports path and size
    assert_eq!(out[4].get("result").unwrap().get("isError").unwrap().as_bool(), Some(false));
    let msg = content(&out[4])[0].get("text").unwrap().as_str().unwrap();
    let size = std::fs::metadata(&glb).expect("glb written").len();
    assert!(msg.contains(&format!("({size} bytes, glb)")), "{msg}");
    assert_eq!(&std::fs::read(&glb).unwrap()[..4], b"glTF");

    // poses: two images (views + poses)
    let c = content(&out[5]);
    assert_eq!(c.iter().filter(|b| b.get("type").unwrap().as_str() == Some("image")).count(), 2, "{:?}", c[0]);
    assert!(c.iter().any(|b| b.get("text").and_then(Json::as_str).is_some_and(|t| t.contains("rest, bend"))));

    assert_eq!(out[6].get("result"), Some(&Json::Obj(vec![])));
    let _ = std::fs::remove_dir_all(&dir);
}
