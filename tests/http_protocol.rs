//! End-to-end check over Streamable HTTP: `server/discover` advertises the
//! Skills extension, `skills/list`/`skills/get` return a complete manifest,
//! and `resources/read` serves bytes whose SHA-256 matches the manifest.
//!
//! MCP 2026-07-28 stateless requests require `_meta` (protocol version and
//! client capabilities) plus the `MCP-Protocol-Version` and `Mcp-Method`
//! headers; `Mcp-Name` carries the resource URI or tool name when relevant.
//! The client below is a minimal HTTP/1.1 POST over a raw socket.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    process::{Child, Command, Stdio},
};

use serde_json::{Value, json};

struct Client {
    child: Child,
    base: String,
    next_id: u64,
}

impl Client {
    // Reaped in `Drop` (kill + wait).
    #[allow(clippy::zombie_processes)]
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_hello-skills-mcp"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["--bind", "127.0.0.1:0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn server");
        // The server prints its resolved address once bound (port 0 => free).
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        loop {
            line.clear();
            assert!(stderr.read_line(&mut line).unwrap() > 0, "server exited");
            if let Some(base) = line.strip_prefix("listening on ") {
                return Self {
                    child,
                    base: base.trim().to_string(),
                    next_id: 0,
                };
            }
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let mut params = params.as_object().cloned().unwrap_or_default();
        params.insert(
            "_meta".into(),
            json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {
                    "extensions": { "io.modelcontextprotocol/skills": {} },
                    "resources": {},
                    "tools": {}
                }
            }),
        );
        let body = json!({
            "jsonrpc": "2.0",
            "id": self.next_id,
            "method": method,
            "params": params,
        })
        .to_string();

        let mut headers = vec![
            ("MCP-Protocol-Version", "2026-07-28".to_string()),
            ("Mcp-Method", method.to_string()),
        ];
        if let Some(uri) = params.get("uri").and_then(Value::as_str) {
            headers.push(("Mcp-Name", uri.to_string()));
        } else if let Some(name) = params.get("name").and_then(Value::as_str) {
            headers.push(("Mcp-Name", name.to_string()));
        }

        let mut request = format!(
            "POST /mcp HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\n",
            self.base
                .strip_prefix("http://")
                .unwrap()
                .trim_end_matches("/mcp")
        );
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));

        let addr = self
            .base
            .strip_prefix("http://")
            .unwrap()
            .trim_end_matches("/mcp");
        let mut stream = TcpStream::connect(addr).expect("connect to server");
        stream.write_all(request.as_bytes()).unwrap();
        stream.write_all(body.as_bytes()).unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8(raw).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").expect("HTTP response");
        let status: u16 = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        assert_eq!(status, 200, "{method}: {head}\n{body}");
        let response: Value = serde_json::from_str(body).unwrap();
        assert_eq!(response["id"], self.next_id, "{method} response id");
        assert!(
            response.get("error").is_none(),
            "{method} failed: {response}"
        );
        response["result"].clone()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn discover_advertises_skills_extension() {
    let mut client = Client::spawn();
    let result = client.request("server/discover", json!({}));
    assert!(
        result["supportedVersions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "2026-07-28"),
        "{result}"
    );
    assert_eq!(
        result["capabilities"]["extensions"]["io.modelcontextprotocol/skills"]["directoryRead"],
        json!(true)
    );
}

#[test]
fn skills_list_get_and_read_round_trip() {
    let mut client = Client::spawn();

    let list = client.request("skills/list", json!({}));
    assert_eq!(list["resultType"], json!("complete"));
    let skills = list["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 1);
    let entry = &skills[0];
    assert_eq!(entry["uri"], json!("skill://greet/SKILL.md"));
    assert_eq!(entry["frontmatter"]["name"], json!("greet"));

    // Manifest lists every file, each with a sha256 digest and byte size.
    let manifest: Vec<&Value> = entry["resources"].as_array().unwrap().iter().collect();
    assert_eq!(manifest.len(), 2);
    for file in &manifest {
        let digest = file["digest"].as_str().unwrap();
        assert!(
            digest.starts_with("sha256:") && digest.len() == 7 + 64,
            "{digest}"
        );
    }

    // skills/get by URI returns the same entry, independent of the listing.
    let got = client.request("skills/get", json!({ "uri": "skill://greet/SKILL.md" }));
    assert_eq!(got["skill"], *entry);

    // resources/read serves bytes that verify against the manifest.
    for file in &manifest {
        let uri = file["uri"].as_str().unwrap();
        let read = client.request("resources/read", json!({ "uri": uri }));
        let content = &read["contents"][0];
        assert_eq!(content["uri"], json!(uri));
        let text = content["text"].as_str().unwrap();
        assert_eq!(
            text.len() as u64,
            file["size"].as_u64().unwrap(),
            "{uri} size"
        );
        assert_eq!(
            format!("sha256:{}", sha256_hex(text.as_bytes())),
            file["digest"].as_str().unwrap(),
            "{uri} digest"
        );
    }

    // Directory reads list direct children only.
    let dir = client.request(
        "resources/directory/read",
        json!({ "uri": "skill://greet/references" }),
    );
    assert_eq!(dir["resources"].as_array().unwrap().len(), 1);
    assert_eq!(
        dir["resources"][0]["uri"],
        json!("skill://greet/references/tone.md")
    );
}

#[test]
fn tools_are_listed_and_callable() {
    let mut client = Client::spawn();
    let list = client.request("tools/list", json!({}));
    let names: Vec<&str> = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"greet") && names.contains(&"reverse_text"));

    let result = client.request(
        "tools/call",
        json!({ "name": "greet", "arguments": { "name": "Ada", "style": "formal" } }),
    );
    assert_eq!(result["content"][0]["text"], json!("Good day, Ada."));
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
