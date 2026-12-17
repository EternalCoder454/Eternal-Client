//! Eternal: an MCP server (stdio, JSON-RPC one message a line) for AI
//! agents. It finds running test-harness clients by their discovery files
//! (`<data folder>/instances/<pid>.json`, written by `--harness-port 0`),
//! starts and stops clients, and turns the harness's socket commands into
//! tools. The client protocol is in `pomme-client/src/harness/protocol.rs`;
//! see `docs/eternal/development.md`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};

const PROTOCOL_VERSION: &str = "2025-06-18";

fn main() {
    let mut server = Server::default();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // A notification (no id) gets no answer.
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let method = message["method"].as_str().unwrap_or_default();
        let reply = match server.handle(method, &message["params"]) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": error },
            }),
        };
        let _ = writeln!(stdout, "{reply}");
        let _ = stdout.flush();
    }
    for child in server.children.values_mut() {
        let _ = child.kill();
    }
}

#[derive(Default)]
struct Server {
    /// Clients this server started, by pid, so it can stop them.
    children: HashMap<u32, Child>,
}

impl Server {
    fn handle(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        match method {
            "initialize" => Ok(json!({
                "protocolVersion": params["protocolVersion"]
                    .as_str()
                    .unwrap_or(PROTOCOL_VERSION),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "eternal-mcp", "version": env!("CARGO_PKG_VERSION") },
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let args = &params["arguments"];
                Ok(match self.call(name, args) {
                    Ok(content) => json!({ "content": content, "isError": false }),
                    Err(error) => json!({
                        "content": [{ "type": "text", "text": error }],
                        "isError": true,
                    }),
                })
            }
            other => Err(format!("unknown method {other}")),
        }
    }

    fn call(&mut self, name: &str, args: &Value) -> Result<Vec<Value>, String> {
        match name {
            "list_instances" => text(&json!(instances())),
            "spawn_client" => self.spawn(args),
            "stop_client" => self.stop(args),
            "state" => {
                let client = Client::pick(args)?;
                let mut state = client.command(&json!({ "cmd": "window_state" }))?;
                if state["phase"] == "in_game" {
                    state["player"] = client.command(&json!({ "cmd": "player" }))?;
                    state["target"] = client.command(&json!({ "cmd": "target" }))?;
                }
                text(&state)
            }
            "ui" => text(&Client::pick(args)?.command(&json!({ "cmd": "buttons" }))?),
            "click" => text(&Client::pick(args)?.command(&json!({
                "cmd": "click_button",
                "label": args["label"],
            }))?),
            "type_text" => text(&Client::pick(args)?.command(&json!({
                "cmd": "text",
                "text": args["text"],
            }))?),
            "chat" => text(&Client::pick(args)?.command(&json!({
                "cmd": "chat",
                "text": args["text"],
            }))?),
            "screenshot" => {
                let client = Client::pick(args)?;
                let path = std::env::temp_dir().join(format!("eternal-mcp-{}.png", client.pid));
                client.command(&json!({
                    "cmd": "screenshot",
                    "path": path,
                    "keep_chat": true,
                    "max_width": args["max_width"].as_u64().unwrap_or(640),
                }))?;
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                let _ = std::fs::remove_file(&path);
                Ok(vec![json!({
                    "type": "image",
                    "mimeType": "image/png",
                    "data": base64::engine::general_purpose::STANDARD.encode(bytes),
                })])
            }
            "events" => {
                let client = Client::pick(args)?;
                let wait =
                    Duration::from_millis(args["wait_ms"].as_u64().unwrap_or(2000).min(60_000));
                text(&json!(client.events(args["events"].clone(), wait)?))
            }
            "command" => {
                let command = args["command"].clone();
                if !command.is_object() {
                    return Err("command must be a JSON object with a \"cmd\"".into());
                }
                text(&Client::pick(args)?.command(&command)?)
            }
            other => Err(format!("no tool {other}")),
        }
    }

    fn spawn(&mut self, args: &Value) -> Result<Vec<Value>, String> {
        let binary = client_binary()?;
        let name = args["name"].as_str().unwrap_or("agent");
        let mut command = Command::new(&binary);
        command
            .args(["--harness-port", "0", "--instance", name, "--mute"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (flag, key) in [("--server", "server"), ("--profile", "profile")] {
            if let Some(value) = args[key].as_str() {
                command.args([flag, value]);
            }
        }
        for (flag, key) in [("--width", "width"), ("--height", "height")] {
            if let Some(value) = args[key].as_u64() {
                command.args([flag, &value.to_string()]);
            }
        }
        let child = command
            .spawn()
            .map_err(|e| format!("couldn't start {}: {e}", binary.display()))?;
        let pid = child.id();
        self.children.insert(pid, child);
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(90) {
            if let Some(instance) = instances().into_iter().find(|i| i["pid"] == pid) {
                return text(&instance);
            }
            if let Some(child) = self.children.get_mut(&pid)
                && let Ok(Some(status)) = child.try_wait()
            {
                self.children.remove(&pid);
                return Err(format!("the client exited at once ({status})"));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err("the client never opened its harness socket".into())
    }

    fn stop(&mut self, args: &Value) -> Result<Vec<Value>, String> {
        let pid = Client::pick(args)?.pid;
        match self.children.remove(&pid) {
            Some(mut child) => {
                child.kill().map_err(|e| e.to_string())?;
                let _ = child.wait();
            }
            None => kill(pid)?,
        }
        let _ = std::fs::remove_file(instances_dir().join(format!("{pid}.json")));
        text(&json!({ "stopped": pid }))
    }
}

fn text(value: &Value) -> Result<Vec<Value>, String> {
    Ok(vec![json!({ "type": "text", "text": value.to_string() })])
}

/// The client to run: `ETERNAL_CLIENT_BIN`, else the debug build next to
/// this tool (`target/debug`), which has the test harness when built with
/// `--features test-harness`.
fn client_binary() -> Result<PathBuf, String> {
    if let Ok(path) = std::env::var("ETERNAL_CLIENT_BIN") {
        return Ok(PathBuf::from(path));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let beside = exe.with_file_name(format!("pomme-client{}", std::env::consts::EXE_SUFFIX));
    if beside.exists() {
        return Ok(beside);
    }
    Err("set ETERNAL_CLIENT_BIN to a client built with --features test-harness".into())
}

fn instances_dir() -> PathBuf {
    pomme_dirs::layout().root().join("instances")
}

/// Every running client's discovery file; files of clients that are gone
/// (their port no longer answers) are deleted.
fn instances() -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(instances_dir()) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(info) = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else {
            continue;
        };
        let alive = info["port"]
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .is_some_and(|port| {
                let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
                TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
            });
        if alive {
            found.push(info);
        } else {
            remove_stale(&path);
        }
    }
    found
}

fn remove_stale(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn kill(pid: u32) -> Result<(), String> {
    let status = if cfg!(windows) {
        Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .status()
    } else {
        Command::new("kill").arg(pid.to_string()).status()
    };
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("couldn't stop {pid} ({status})")),
        Err(e) => Err(e.to_string()),
    }
}

struct Client {
    pid: u32,
    port: u16,
}

impl Client {
    /// The client `args.pid` names, or the only one running.
    fn pick(args: &Value) -> Result<Self, String> {
        let running = instances();
        let chosen = match args["pid"].as_u64() {
            Some(pid) => running.into_iter().find(|i| i["pid"].as_u64() == Some(pid)),
            None if running.len() == 1 => running.into_iter().next(),
            None if running.is_empty() => return Err("no client is running".into()),
            None => return Err("several clients are running: pass pid".into()),
        };
        let info = chosen.ok_or("no running client with that pid")?;
        Ok(Self {
            pid: info["pid"].as_u64().unwrap_or_default() as u32,
            port: info["port"].as_u64().unwrap_or_default() as u16,
        })
    }

    fn connect(&self) -> Result<TcpStream, String> {
        let stream =
            TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).map_err(|e| e.to_string())?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        Ok(stream)
    }

    /// One harness command's `data`, or its error.
    fn command(&self, command: &Value) -> Result<Value, String> {
        let mut stream = self.connect()?;
        writeln!(stream, "{command}").map_err(|e| e.to_string())?;
        let mut line = String::new();
        BufReader::new(stream)
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        let reply: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if reply["ok"] == true {
            Ok(reply["data"].clone())
        } else {
            Err(reply["error"].as_str().unwrap_or("failed").to_owned())
        }
    }

    /// The events the client sends within `wait`.
    fn events(&self, events: Value, wait: Duration) -> Result<Vec<Value>, String> {
        let mut stream = self.connect()?;
        let events = if events.is_array() { events } else { json!([]) };
        writeln!(
            stream,
            "{}",
            json!({ "cmd": "subscribe", "events": events })
        )
        .map_err(|e| e.to_string())?;
        let end = Instant::now() + wait;
        let mut reader = BufReader::new(stream);
        let mut first = String::new();
        reader.read_line(&mut first).map_err(|e| e.to_string())?;
        let mut found = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let _ = reader.get_ref().set_read_timeout(Some(left));
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if let Ok(event) = serde_json::from_str::<Value>(&line) {
                        found.push(event);
                    }
                }
            }
        }
        Ok(found)
    }
}

fn tools() -> Value {
    let pid = json!({ "type": "integer", "description": "The client's pid (from list_instances); optional when only one is running." });
    json!([
        {
            "name": "list_instances",
            "description": "Running Eternal Client test builds: pid, harness port, instance name.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "spawn_client",
            "description": "Starts a client (a test-harness build, muted, settings read-only) and returns its pid and port.",
            "inputSchema": { "type": "object", "properties": {
                "name": { "type": "string", "description": "Instance name, shown in the window title." },
                "server": { "type": "string", "description": "A server address to join at launch." },
                "profile": { "type": "string", "description": "A profile folder under profiles/." },
                "width": { "type": "integer" },
                "height": { "type": "integer" },
            } },
        },
        {
            "name": "stop_client",
            "description": "Stops a running client.",
            "inputSchema": { "type": "object", "properties": { "pid": pid } },
        },
        {
            "name": "state",
            "description": "Phase, open screen, focus, window size and server; in a world also the player (health, position, rotation...) and what the crosshair points at.",
            "inputSchema": { "type": "object", "properties": { "pid": pid } },
        },
        {
            "name": "ui",
            "description": "Every button on screen: its label and rect in window pixels.",
            "inputSchema": { "type": "object", "properties": { "pid": pid } },
        },
        {
            "name": "click",
            "description": "Clicks the button with this exact label (see ui).",
            "inputSchema": { "type": "object", "properties": { "pid": pid, "label": { "type": "string" } }, "required": ["label"] },
        },
        {
            "name": "type_text",
            "description": "Types text into the focused text field.",
            "inputSchema": { "type": "object", "properties": { "pid": pid, "text": { "type": "string" } }, "required": ["text"] },
        },
        {
            "name": "chat",
            "description": "Sends a chat message or a /command to the server.",
            "inputSchema": { "type": "object", "properties": { "pid": pid, "text": { "type": "string" } }, "required": ["text"] },
        },
        {
            "name": "screenshot",
            "description": "A PNG of the next frame, scaled to at most max_width (default 640).",
            "inputSchema": { "type": "object", "properties": { "pid": pid, "max_width": { "type": "integer" } } },
        },
        {
            "name": "events",
            "description": "Waits wait_ms (default 2000, at most 60000) and returns what happened: phase, screen, chat, health, death.",
            "inputSchema": { "type": "object", "properties": {
                "pid": pid,
                "wait_ms": { "type": "integer" },
                "events": { "type": "array", "items": { "type": "string" } },
            } },
        },
        {
            "name": "command",
            "description": "Any harness command as JSON, e.g. {\"cmd\":\"press\",\"key\":\"key.keyboard.e\"} (pomme-client/src/harness/protocol.rs lists them).",
            "inputSchema": { "type": "object", "properties": { "pid": pid, "command": { "type": "object" } }, "required": ["command"] },
        },
    ])
}
