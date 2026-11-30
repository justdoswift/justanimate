//! 端到端：起一个真的 MCP 子进程，用 JSON-RPC 走一遍 initialize → tools/list → tools/call。

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};

struct Server {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
}

impl Server {
    fn start(sprites: &PathBuf) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_justanimate-mcp"))
            .env("JUSTANIMATE_SPRITES", sprites)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("起不来 justanimate-mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();

        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Server { child, stdin, lines }
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin, "{message}").expect("写不进子进程");
        self.stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(20))
            .expect("等不到 MCP 响应");
        serde_json::from_str(&line).expect("响应不是合法 JSON")
    }

    /// 握手 + 拿到 tools/list。
    fn handshake(&mut self) -> Vec<String> {
        self.send(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" }
            }
        }));
        let init = self.recv();
        assert_eq!(init["result"]["serverInfo"]["name"], "justanimate");

        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }));
        self.send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }));
        let tools = self.recv();
        tools["result"]["tools"]
            .as_array()
            .expect("tools 应该是数组")
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }

    fn call(&mut self, id: u32, name: &str, arguments: Value) -> String {
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }));
        let res = self.recv();
        res["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{name} 没有返回文本：{res}"))
            .to_string()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("justanimate-mcp-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_sprite(dir: &PathBuf, name: &str) {
    let mut img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
    img.put_pixel(0, 0, image::Rgba([200, 100, 50, 255]));
    img.save(dir.join(name)).unwrap();
}

#[test]
fn lists_tools_and_serves_the_library_over_stdio() {
    let dir = temp_dir("list");
    write_sprite(&dir, "a_rusty_water_can_64.png");
    write_sprite(&dir, "a_wooden_supply_crate_64.png");

    let mut server = Server::start(&dir);
    let tools = server.handshake();
    for expected in ["list_sprites", "generate_sprite", "save_sprite", "export_godot"] {
        assert!(tools.contains(&expected.to_string()), "缺工具 {expected}：{tools:?}");
    }

    let listing = server.call(3, "list_sprites", json!({}));
    assert!(listing.contains("2 个素材"), "{listing}");
    assert!(listing.contains("a rusty water can"), "{listing}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_godot_writes_an_atlas_from_the_library() {
    let dir = temp_dir("export");
    write_sprite(&dir, "a_rusty_water_can_64.png");
    write_sprite(&dir, "a_wooden_supply_crate_64.png");
    let target = dir.parent().unwrap().join(format!("justanimate-mcp-out-{}", std::process::id()));

    let mut server = Server::start(&dir);
    server.handshake();
    let report = server.call(3, "export_godot", json!({ "target": target.to_string_lossy() }));
    assert!(report.contains("导出 2 张"), "{report}");

    let out = target.join("justanimate");
    assert!(out.join("atlas.png").exists(), "atlas 要写出来");
    assert!(out.join("atlas.png.import").exists());
    let tres = std::fs::read_to_string(out.join("items/a_rusty_water_can_64.tres")).unwrap();
    assert!(tres.contains("region = Rect2(0, 0, 64, 64)"), "{tres}");

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&target);
}
