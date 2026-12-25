//! The messages of the protocol, which are JSON-RPC 2.0. Both of its forms are
//! answered: that of 2026-07-28, where each request says its version and nothing is
//! kept between two, and the older one that starts with `initialize`.

use super::http::{Handler, Request, Response};
use serde_json::{json, Value};
use std::{
    sync::{
        mpsc::{channel, Sender},
        Arc, Mutex, PoisonError,
    },
    time::Duration,
};

/// The version without a handshake, and those with one, the latest first.
const VERSION: &str = "2026-07-28";
const HANDSHAKE_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const HEADER_MISMATCH: i32 = -32020;
const UNSUPPORTED_VERSION: i32 = -32022;
/// How long a call may wait for its answer.
const CALL_TIMEOUT: Duration = Duration::from_secs(900);

/// What the server offers.
pub struct Service {
    pub name: &'static str,
    pub version: &'static str,
    /// What a model reads about how to use the tools.
    pub instructions: &'static str,
    /// The list of the tools, as `tools/list` returns it.
    pub tools: Value,
}

/// A call of a tool, which waits for its reply.
pub struct Call {
    pub tool: String,
    pub arguments: Value,
    pub reply: Sender<Reply>,
}

/// A part of the answer to a call.
pub enum Content {
    Text(String),
    /// A picture, as the bytes of a PNG file.
    Png(Vec<u8>),
}

/// The answer to a call.
pub struct Reply {
    pub content: Vec<Content>,
    pub failed: bool,
}

impl Reply {
    /// A value, as the text of its JSON.
    pub fn json(value: &Value) -> Self {
        Self {
            content: vec![Content::Text(value.to_string())],
            failed: false,
        }
    }

    /// Why the call did nothing, or not all of it.
    pub fn failure(why: impl Into<String>) -> Self {
        Self {
            content: vec![Content::Text(why.into())],
            failed: true,
        }
    }

    fn result(self) -> Value {
        let content: Vec<Value> = self
            .content
            .into_iter()
            .map(|content| match content {
                Content::Text(text) => json!({ "type": "text", "text": text }),
                Content::Png(bytes) => {
                    json!({ "type": "image", "data": base64(&bytes), "mimeType": "image/png" })
                }
            })
            .collect();
        json!({ "content": content, "isError": self.failed })
    }
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut word = [0; 4];
        word[1..=chunk.len()].copy_from_slice(chunk);
        let word = u32::from_be_bytes(word);
        for digit in 0..4 {
            // A chunk of one byte has two digits, one of two has three.
            text.push(if digit <= chunk.len() {
                char::from(DIGITS[(word >> (18 - 6 * digit)) as usize & 63])
            } else {
                '='
            });
        }
    }
    text
}

/// Whether `host`, with or without a port, is this computer.
fn is_local(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .any(|local| name.eq_ignore_ascii_case(local))
}

/// Whether a web page of elsewhere sent the request, which a browser says, or reached
/// this computer under a name of its own.
fn is_foreign(request: &Request) -> bool {
    let origin = request.header("origin").is_some_and(|origin| {
        !origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .is_some_and(is_local)
    });
    origin || !request.header("host").is_some_and(is_local)
}

fn respond(status: u16, message: &Value) -> Response {
    Response {
        status,
        body: message.to_string().into_bytes(),
    }
}

fn success(id: &Value, result: Value) -> Response {
    respond(
        200,
        &json!({ "jsonrpc": "2.0", "id": id, "result": result }),
    )
}

fn error(status: u16, id: &Value, code: i32, message: &str, data: Option<Value>) -> Response {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    respond(
        status,
        &json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    )
}

/// Hands a call to whoever serves them, and waits for the answer.
fn call(calls: &Mutex<Sender<Call>>, tool: &str, arguments: Value) -> Reply {
    let (reply, answer) = channel();
    let sent = calls
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .send(Call {
            tool: tool.to_owned(),
            arguments,
            reply,
        });
    if sent.is_err() {
        return Reply::failure("The editor is closing.");
    }
    answer.recv_timeout(CALL_TIMEOUT).unwrap_or_else(|_| {
        Reply::failure("The editor did not answer. It may be closing, or be waiting for its user.")
    })
}

fn tool_names(service: &Service) -> impl Iterator<Item = &str> {
    let tools = service.tools.as_array().into_iter().flatten();
    tools.filter_map(|tool| tool["name"].as_str())
}

fn handle(service: &Service, calls: &Mutex<Sender<Call>>, request: &Request) -> Response {
    if is_foreign(request) {
        return Response::empty(403);
    }
    if request.path != "/mcp" {
        return Response::empty(404);
    }
    if request.method != "POST" {
        return Response::empty(405);
    }
    let Ok(message) = serde_json::from_slice::<Value>(&request.body) else {
        return error(400, &Value::Null, -32700, "Parse error", None);
    };
    let Some(method) = message["method"].as_str() else {
        // A reply to a question that this server never asks.
        return Response::empty(202);
    };
    let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
        return Response::empty(202);
    };
    let params = &message["params"];
    let version = params["_meta"][META_VERSION].as_str();
    let server = json!({ "name": service.name, "version": service.version });
    let capabilities = json!({ "tools": {} });
    if let Some(version) = version {
        if version != VERSION {
            let data = json!({ "supported": [VERSION], "requested": version });
            let why = "Unsupported protocol version";
            return error(400, id, UNSUPPORTED_VERSION, why, Some(data));
        }
        // What the headers say has to be what the body says.
        let named = (method == "tools/call").then(|| params["name"].as_str());
        let header = |name| request.header(name);
        let mismatch = header("mcp-protocol-version") != Some(version)
            || header("mcp-method") != Some(method)
            || named.is_some_and(|name| header("mcp-name") != name);
        if mismatch {
            let why = "Header mismatch";
            return error(400, id, HEADER_MISMATCH, why, None);
        }
    }
    let mut result = match method {
        "initialize" if version.is_none() => {
            let asked = params["protocolVersion"].as_str();
            let spoken = asked
                .filter(|asked| HANDSHAKE_VERSIONS.contains(asked))
                .unwrap_or(HANDSHAKE_VERSIONS[0]);
            json!({
                "protocolVersion": spoken,
                "capabilities": capabilities,
                "serverInfo": server,
                "instructions": service.instructions,
            })
        }
        "ping" if version.is_none() => json!({}),
        "server/discover" if version.is_some() => json!({
            "supportedVersions": [VERSION],
            "capabilities": capabilities,
            "instructions": service.instructions,
            "ttlMs": 0,
            "cacheScope": "private",
        }),
        "tools/list" => {
            let mut list = json!({ "tools": service.tools });
            if version.is_some() {
                list["ttlMs"] = json!(0);
                list["cacheScope"] = json!("private");
            }
            list
        }
        "tools/call" => {
            let Some(tool) = params["name"].as_str() else {
                return error(200, id, INVALID_PARAMS, "A call names its tool.", None);
            };
            if !tool_names(service).any(|name| name == tool) {
                let why = format!("There is no tool named {tool}.");
                return error(200, id, INVALID_PARAMS, &why, None);
            }
            let arguments = match &params["arguments"] {
                Value::Null => json!({}),
                arguments => arguments.clone(),
            };
            call(calls, tool, arguments).result()
        }
        _ => {
            // The form without a handshake says it with the status too.
            let status = if version.is_some() { 404 } else { 200 };
            return error(status, id, METHOD_NOT_FOUND, "Method not found", None);
        }
    };
    if version.is_some() {
        result["resultType"] = json!("complete");
        result["_meta"][META_SERVER] = server;
    }
    success(id, result)
}

/// What answers the requests of the server.
pub fn handler(service: Service, calls: Sender<Call>) -> Handler {
    let calls = Mutex::new(calls);
    Arc::new(move |request: &Request| handle(&service, &calls, request))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each length of the end of a text is padded as it should be.
    #[test]
    fn bytes_are_written_in_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    /// Only a name of this computer is taken for one, whatever its port.
    #[test]
    fn only_this_computer_is_local() {
        for host in ["localhost", "127.0.0.1:47831", "[::1]:80", "LOCALHOST:1"] {
            assert!(is_local(host), "{host}");
        }
        for host in [
            "example.com",
            "127.0.0.1.example.com",
            "localhost.example.com:80",
            "",
        ] {
            assert!(!is_local(host), "{host}");
        }
    }
}
