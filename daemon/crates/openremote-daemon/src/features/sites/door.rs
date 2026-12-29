//! This computer's end of a site: it listens on loopback, and every connection
//! there becomes a channel to the machine.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use openremote_cloud::Mesh;
use openremote_cloud::channel::{ChannelReceiver, ChannelSender};
use openremote_core::DeviceId;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};

use super::{Trouble, answered, wanted};

/// A site nobody looks at gives its port back after this long.
const IDLE: Duration = Duration::from_secs(30 * 60);
/// How long a new connection may stay silent before the machine is asked all
/// the same: some programs wait for the other side to speak first.
const FIRST_WORDS: Duration = Duration::from_millis(300);
const PIECE: usize = 16 * 1024;

pub(super) struct Door {
    pub(super) at: u16,
    four: TcpListener,
    /// None where this computer has no IPv6.
    six: Option<TcpListener>,
}

impl Door {
    /// Listens on `at` if it is named, else on the machine's own `port` when
    /// that is free here, or a port close to it in looks.
    pub(super) async fn listen(port: u16, at: Option<u16>) -> Result<Self, Trouble> {
        if let Some(at) = at {
            return Self::on(at).await.ok_or(Trouble::Taken(at));
        }
        let alike = port.checked_add(10_000);
        for at in [Some(port), alike, Some(0), Some(0)].into_iter().flatten() {
            if let Some(door) = Self::on(at).await {
                return Ok(door);
            }
        }
        Err(Trouble::Taken(port))
    }

    async fn on(at: u16) -> Option<Self> {
        if at != 0 && is_taken(at).await {
            return None;
        }
        let four = TcpListener::bind((Ipv4Addr::LOCALHOST, at)).await.ok()?;
        let at = four.local_addr().ok()?.port();
        // `localhost` is both addresses, so the port has to be ours on both.
        let six = match TcpListener::bind((Ipv6Addr::LOCALHOST, at)).await {
            Ok(six) => Some(six),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => return None,
            Err(_) => None,
        };
        Some(Self { at, four, six })
    }

    /// Lets connections through until nobody has used it for a while.
    pub(super) async fn stand(self, mesh: Arc<Mesh>, machine: DeviceId, port: u16) {
        let Self { four, six, .. } = self;
        let mut visits = JoinSet::new();
        let mut used = Instant::now();
        loop {
            let next = async {
                match &six {
                    Some(six) => tokio::select! {
                        stream = four.accept() => stream,
                        stream = six.accept() => stream,
                    },
                    None => four.accept().await,
                }
            };
            tokio::select! {
                stream = next => match stream {
                    Ok((stream, _)) => {
                        visits.spawn(visit(Arc::clone(&mesh), machine, port, stream));
                    }
                    // Too many open files, for one: that passes.
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                },
                Some(_) = visits.join_next() => used = Instant::now(),
                () = tokio::time::sleep_until(used + IDLE), if visits.is_empty() => return,
            }
        }
    }
}

/// Whether another program listens on `port`, on loopback or everywhere. Our
/// own `bind` does not always say: next to a program that listens everywhere,
/// Windows and macOS let a second one have loopback, and it would take that
/// program's visitors.
async fn is_taken(port: u16) -> bool {
    #[cfg(windows)]
    {
        // Asking by connecting takes two seconds here when nobody listens.
        let free = |socket: std::io::Result<TcpSocket>, all: SocketAddr| match socket {
            Ok(socket) => !socket
                .bind(all)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::AddrInUse),
            Err(_) => true,
        };
        !(free(TcpSocket::new_v4(), (Ipv4Addr::UNSPECIFIED, port).into())
            && free(TcpSocket::new_v6(), (Ipv6Addr::UNSPECIFIED, port).into()))
    }
    #[cfg(not(windows))]
    {
        let answers = |socket: std::io::Result<TcpSocket>, at: SocketAddr| async move {
            let Ok(socket) = socket else { return false };
            matches!(
                timeout(Duration::from_millis(500), socket.connect(at)).await,
                Ok(Ok(_))
            )
        };
        let (four, six) = tokio::join!(
            answers(TcpSocket::new_v4(), (Ipv4Addr::LOCALHOST, port).into()),
            answers(TcpSocket::new_v6(), (Ipv6Addr::LOCALHOST, port).into()),
        );
        four || six
    }
}

/// One connection of a browser here to the site there.
async fn visit(mesh: Arc<Mesh>, machine: DeviceId, port: u16, stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let mut start = [0u8; 8];
    let said = timeout(FIRST_WORDS, stream.peek(&mut start)).await;
    let said = said.ok().and_then(Result::ok).unwrap_or(0);
    let is_web = is_request(&start[..said]);

    let mut channel = match mesh.open_channel(machine, &wanted(port)).await {
        Ok(channel) => channel,
        Err(e) => {
            if is_web {
                explain(stream, &name_of(&mesh, machine), &e.into()).await;
            }
            return;
        }
    };
    channel.sender.bulk();
    match channel.receiver.head().await {
        Ok(head) => match answered(head, port) {
            Ok(()) => {
                let (read, write) = stream.into_split();
                let _ = carry(read, write, channel.sender, channel.receiver).await;
            }
            Err(trouble) if is_web => explain(stream, &name_of(&mesh, machine), &trouble).await,
            Err(_) => {}
        },
        Err(e) if is_web => {
            let trouble = Trouble::Offline(e.to_string());
            explain(stream, &name_of(&mesh, machine), &trouble).await;
        }
        Err(_) => {}
    }
}

fn name_of(mesh: &Mesh, machine: DeviceId) -> String {
    let peer = mesh.peer(machine);
    peer.map_or_else(|| "That machine".into(), |peer| peer.name)
}

/// The bytes of one connection, both ways, until both sides said all they
/// have. An error on either side ends both.
pub(super) async fn carry(
    mut read: OwnedReadHalf,
    mut write: OwnedWriteHalf,
    mut sender: ChannelSender,
    mut receiver: ChannelReceiver,
) -> Result<(), ()> {
    let there = async {
        let mut piece = vec![0u8; PIECE];
        loop {
            match read.read(&mut piece).await.map_err(|_| ())? {
                0 => return sender.end().map_err(|_| ()),
                count => sender.send(&piece[..count]).await.map_err(|_| ())?,
            }
        }
    };
    let back = async {
        while let Some(bytes) = receiver.receive().await.map_err(|_| ())? {
            write.write_all(&bytes).await.map_err(|_| ())?;
        }
        write.shutdown().await.map_err(|_| ())
    };
    tokio::try_join!(there, back).map(|_| ())
}

/// Whether a connection begins the way a browser's does.
pub(super) fn is_request(start: &[u8]) -> bool {
    const METHODS: [&[u8]; 7] = [
        b"GET ",
        b"HEAD ",
        b"POST ",
        b"PUT ",
        b"PATCH ",
        b"DELETE ",
        b"OPTIONS ",
    ];
    METHODS.iter().any(|method| start.starts_with(method))
}

/// What a page shows while its machine does not answer. It asks again by
/// itself, so the site is back when the machine is.
pub(super) fn page(name: &str, trouble: &Trouble) -> String {
    let safe = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
    };
    let name = safe(name);
    let line = match trouble {
        Trouble::Silent(port) => format!("Nothing answers on port {port} on {name}."),
        Trouble::Offline(_) => format!("{name} does not answer."),
        other => safe(&other.to_string()),
    };
    let body = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <meta http-equiv=\"refresh\" content=\"3\"><title>{line}</title>\
         <style>:root{{color-scheme:light dark}}body{{font:14px/1.5 system-ui,sans-serif;\
         margin:20vh auto 0;max-width:36em;padding:0 24px}}p{{margin:0}}p+p{{opacity:.7}}</style>\
         <p>{line}</p><p>This page opens by itself when it does.</p></html>"
    );
    format!(
        "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/html; charset=utf-8\r\n\
         Cache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

async fn explain(mut stream: TcpStream, name: &str, trouble: &Trouble) {
    if stream
        .write_all(page(name, trouble).as_bytes())
        .await
        .is_err()
    {
        return;
    }
    let _ = stream.shutdown().await;
    // Closed with the request still unread, the page would be cut off.
    let mut rest = [0u8; 1024];
    let read = async { while matches!(stream.read(&mut rest).await, Ok(1..)) {} };
    let _ = timeout(Duration::from_secs(1), read).await;
}
