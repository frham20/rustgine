//! A server of the Model Context Protocol, which lets Claude Code and other clients
//! call tools. It speaks Streamable HTTP on this computer only. It knows nothing of the
//! editor: each call goes to whoever serves `Server::next`, which answers it in its own
//! time (`editor/mcp.rs`).

mod http;
mod protocol;

pub use protocol::{Call, Content, Reply, Service};

use std::{
    io,
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver},
        Arc,
    },
    thread,
    time::Duration,
};

/// The port of the server, unless `RG_MCP` names another.
pub const PORT: u16 = 47831;

pub struct Server {
    address: SocketAddr,
    calls: Receiver<Call>,
    stop: Arc<AtomicBool>,
}

impl Server {
    /// Listens on `port` of this computer, or on a free one for 0.
    pub fn start(port: u16, service: Service) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (send, calls) = channel();
        let handler = protocol::handler(service, send);
        let stopped = stop.clone();
        thread::Builder::new()
            .name("mcp server".into())
            .spawn(move || http::serve(&listener, &stopped, handler))?;
        Ok(Self {
            address,
            calls,
            stop,
        })
    }

    /// Where a client connects.
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.address)
    }

    /// The next call that waits for an answer.
    pub fn next(&self) -> Option<Call> {
        self.calls.try_recv().ok()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the thread, which waits for a connection.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_millis(200));
    }
}
