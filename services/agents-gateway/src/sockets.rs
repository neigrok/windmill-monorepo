use std::io;
use std::net::SocketAddr;

use tokio::net::{TcpListener, TcpSocket, TcpStream, lookup_host};

// The gateway's connections, to those who ask it and to the services. What the kernel holds of one counts in the container's memory, and left to itself grows to megabytes where an answer is not read.
pub struct Sockets;

impl Sockets {
    // The bytes the kernel is let hold of a connection each way, which Linux doubles for its own notes. Both ends are on one host, so more would be no faster.
    pub const HELD: u32 = 16 * 1024;

    // How many connections may wait to be accepted.
    pub const WAITING: u32 = 1_024;

    // Each connection it accepts is bounded as the listener is.
    pub async fn listen(address: &str) -> Result<TcpListener, io::Error> {
        let mut refused = io::Error::from(io::ErrorKind::AddrNotAvailable);
        for address in lookup_host(address).await? {
            let socket = Self::bounded(address)?;
            socket.set_reuseaddr(true)?;
            match socket.bind(address).and_then(|()| socket.listen(Self::WAITING)) {
                Ok(listener) => return Ok(listener),
                Err(error) => refused = error,
            }
        }
        Err(refused)
    }

    pub async fn connect(authority: &str) -> Result<TcpStream, io::Error> {
        let mut refused = io::Error::from(io::ErrorKind::HostUnreachable);
        for address in lookup_host(authority).await? {
            match Self::bounded(address)?.connect(address).await {
                Ok(service) => return Ok(service),
                Err(error) => refused = error,
            }
        }
        Err(refused)
    }

    pub fn bounded(address: SocketAddr) -> Result<TcpSocket, io::Error> {
        let socket = match address {
            SocketAddr::V4(_) => TcpSocket::new_v4()?,
            SocketAddr::V6(_) => TcpSocket::new_v6()?,
        };
        socket.set_recv_buffer_size(Self::HELD)?;
        socket.set_send_buffer_size(Self::HELD)?;
        Ok(socket)
    }
}
