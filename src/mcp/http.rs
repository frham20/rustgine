//! As much of HTTP/1.1 as a client of the protocol needs: one request a connection,
//! which is closed once it is answered.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

/// The most bytes of the request line and the headers, and of a body.
const MAX_HEAD: u64 = 64 << 10;
const MAX_BODY: usize = 8 << 20;
/// How long a client may take to send its request.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Request {
    pub method: String,
    pub path: String,
    /// The names in lower case.
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// The value of the header `name`, given in lower case.
    pub fn header(&self, name: &str) -> Option<&str> {
        let (_, value) = self.headers.iter().find(|(header, _)| header == name)?;
        Some(value)
    }
}

pub struct Response {
    pub status: u16,
    /// A JSON text, or nothing.
    pub body: Vec<u8>,
}

impl Response {
    pub fn empty(status: u16) -> Self {
        Self {
            status,
            body: Vec::new(),
        }
    }
}

pub type Handler = Arc<dyn Fn(&Request) -> Response + Send + Sync>;

/// Answers the connections of `listener`, each on a thread of its own, until `stop` is
/// set and one more arrives.
pub fn serve(listener: &TcpListener, stop: &AtomicBool, handler: Handler) {
    for stream in listener.incoming() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(stream) = stream else {
            continue;
        };
        let handler = handler.clone();
        // A call can take a while, and another one must not wait for it to be read.
        let spawned = thread::Builder::new()
            .name("mcp request".into())
            .spawn(move || {
                if let Err(error) = answer(stream, &handler) {
                    eprintln!("MCP server: {error}");
                }
            });
        if let Err(error) = spawned {
            eprintln!("MCP server: {error}");
        }
    }
}

fn answer(mut stream: TcpStream, handler: &Handler) -> io::Result<()> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let response = match read(&mut BufReader::new(&stream), &stream)? {
        Ok(request) => handler(&request),
        Err(status) => Response::empty(status),
    };
    let reason = match response.status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        response.body.len()
    );
    if !response.body.is_empty() {
        head += "Content-Type: application/json\r\n";
    }
    if response.status == 405 {
        head += "Allow: POST\r\n";
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    stream.write_all(&response.body)?;
    stream.flush()
}

/// The request of a connection, or the status that refuses it.
fn read(reader: &mut impl BufRead, mut client: impl Write) -> io::Result<Result<Request, u16>> {
    let mut head = reader.by_ref().take(MAX_HEAD);
    let mut line = String::new();
    head.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let (Some(method), Some(path)) = (words.next(), words.next()) else {
        return Ok(Err(400));
    };
    let (method, path) = (method.to_owned(), path.to_owned());
    let mut headers = Vec::new();
    loop {
        line.clear();
        if head.read_line(&mut line)? == 0 {
            return Ok(Err(400));
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Ok(Err(400));
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }
    let mut request = Request {
        method,
        path,
        headers,
        body: Vec::new(),
    };
    if request.header("transfer-encoding").is_some() {
        return Ok(Err(411));
    }
    let length = match request.header("content-length") {
        Some(length) => match length.parse::<usize>() {
            Ok(length) => length,
            Err(_) => return Ok(Err(400)),
        },
        None => 0,
    };
    if length > MAX_BODY {
        return Ok(Err(413));
    }
    if request
        .header("expect")
        .is_some_and(|expect| expect.eq_ignore_ascii_case("100-continue"))
    {
        // The client waits for this before it sends the body.
        client.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    request.body = vec![0; length];
    reader.read_exact(&mut request.body)?;
    Ok(Ok(request))
}
