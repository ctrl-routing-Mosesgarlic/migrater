//! A TCP proxy a test can cut, to lose a connection at an exact moment.
use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Default)]
struct State {
    cut: bool,
    open: Vec<TcpStream>,
}

/// Forwards connections to one server until [`Proxy::cut`].
#[derive(Clone)]
pub struct Proxy {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
}

impl Proxy {
    /// Listens on a free local port and forwards to `server` (`host:port`).
    pub fn start(server: &str) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let proxy = Self {
            address: listener.local_addr()?,
            state: Arc::default(),
        };
        let (state, server) = (Arc::clone(&proxy.state), server.to_owned());
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                // A refused client sees its connection close, as from a
                // server that went away.
                let _ = forward(&state, client, &server);
            }
        });
        Ok(proxy)
    }

    /// The address to connect to instead of the server's.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Drops every connection now and accepts no more.
    pub fn cut(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.cut = true;
        for stream in state.open.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn forward(state: &Mutex<State>, client: TcpStream, server: &str) -> io::Result<()> {
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    if state.cut {
        return Ok(());
    }
    let upstream = TcpStream::connect(server)?;
    state.open.push(client.try_clone()?);
    state.open.push(upstream.try_clone()?);
    drop(state);
    copy(client.try_clone()?, upstream.try_clone()?);
    copy(upstream, client);
    Ok(())
}

fn copy(mut from: TcpStream, mut to: TcpStream) {
    std::thread::spawn(move || {
        let _ = io::copy(&mut from, &mut to);
        let _ = to.shutdown(Shutdown::Both);
    });
}
