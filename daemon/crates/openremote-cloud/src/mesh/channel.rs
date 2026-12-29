//! Two-way streams between two of an account's devices, inside their link:
//! what a file transfer, a terminal and a forwarded port run over. A request
//! (`rpc`) is whole before it is read; a channel is read as it arrives.
//!
//! The frames are `rpc` frames of their own kinds. A stream id belongs to the
//! side that opened the channel, and the other side answers with the top bit
//! set, so two channels that got the same number from each side stay apart.
//!
//! Each side may have `WINDOW` bytes on the way that the other has not read
//! yet, and is told as they are read (CREDIT). The relay cuts off a device that
//! lets more than 2 MB wait and slows an account down past 2 MB a second, so a
//! bulk channel also shares `IN_FLIGHT` and `BYTES_PER_SECOND` with the others,
//! and waits while the frames of chats and terminals are still to be written.

use std::sync::Arc;
use std::time::Duration;

use openremote_core::DeviceId;
use serde_json::Value;
use tokio::sync::{Semaphore, mpsc};
use tokio::time::Instant;

use super::{Mesh, MeshError, PeerContext, State};
use crate::rpc;

/// JSON header: what is asked for.
pub(super) const OPEN: u8 = 0x30;
/// JSON header: the answer, once, before any data of the answering side.
pub(super) const HEAD: u8 = 0x31;
pub(super) const DATA: u8 = 0x32;
/// Bytes read, u32 big-endian: as many more may be sent.
pub(super) const CREDIT: u8 = 0x33;
/// This side sends no more.
pub(super) const END: u8 = 0x34;
/// The channel is over at once, with the reason.
pub(super) const RESET: u8 = 0x35;

/// Which version of this a device speaks, in its half of the handshake. One
/// that says nothing is never sent a channel: it would not answer.
pub(super) const VERSION: u64 = 1;

const ANSWERED: u32 = 1 << 31;
/// Unread bytes one channel may have on the way, each direction.
pub const WINDOW: usize = 256 * 1024;
/// Data bytes per frame. A keystroke waits behind one of these at most.
const CHUNK: usize = 16 * 1024;
const MAX_PER_PEER: usize = 64;
/// Unread bytes all bulk channels to one device may have on the way.
const IN_FLIGHT: usize = 1536 * 1024;
const BYTES_PER_SECOND: u64 = 1536 * 1024;
/// How far ahead of that rate a transfer may run, so a small file is quick.
const BURST: Duration = Duration::from_millis(250);
/// Written frames a bulk channel leaves waiting for the relay's socket.
const QUEUED: usize = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChannelError {
    /// The other side ended it, in its own words.
    #[error("{0}")]
    Refused(String),
    #[error("the link dropped")]
    Dropped,
}

pub(super) type Key = (DeviceId, u32, bool);

enum Event {
    Head(Value),
    Data(Vec<u8>),
    End,
    Reset(String),
}

/// One channel as the mesh keeps it.
pub(super) struct Entry {
    generation: u64,
    events: mpsc::UnboundedSender<Event>,
    credit: Arc<Semaphore>,
    /// Bytes the peer may still send before it is told of more.
    allowed: usize,
    /// Sent and not yet known to be read.
    unread: usize,
    /// The bulk budget `unread` was taken from, for a bulk channel.
    shared: Option<Arc<Semaphore>>,
    sent_end: bool,
    got_end: bool,
}

/// Dropped channels wake their two halves: the events end, the credit closes.
impl Drop for Entry {
    fn drop(&mut self) {
        self.credit.close();
        if let Some(shared) = &self.shared {
            shared.add_permits(self.unread);
        }
    }
}

/// Ends the channel when both halves are gone and it was not finished.
struct Open {
    mesh: Arc<Mesh>,
    key: Key,
    generation: u64,
}

impl Open {
    /// The channel, unless a lost link took it and its number.
    fn entry<'a>(&self, st: &'a mut State) -> Option<&'a mut Entry> {
        st.channels
            .get_mut(&self.key)
            .filter(|entry| entry.generation == self.generation)
    }

    fn frame(&self, kind: u8, body: &[u8]) -> Vec<u8> {
        let (_, stream, here) = self.key;
        rpc::frame(kind, if here { stream } else { stream | ANSWERED }, body)
    }

    fn send(&self, st: &mut State, kind: u8, body: &[u8]) -> Result<(), ChannelError> {
        let frame = self.frame(kind, body);
        if self.mesh.send_sealed(st, self.key.0, &frame) {
            Ok(())
        } else {
            Err(ChannelError::Dropped)
        }
    }

    fn reset(&self, why: &str) {
        let mut st = self.mesh.state();
        if self.entry(&mut st).is_some() {
            st.channels.remove(&self.key);
            let _ = self.send(&mut st, RESET, why.as_bytes());
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.reset("closed");
    }
}

/// One channel. Its halves can go to tasks of their own; it ends when both are
/// dropped.
pub struct Channel {
    pub sender: ChannelSender,
    pub receiver: ChannelReceiver,
}

pub struct ChannelSender {
    open: Arc<Open>,
    credit: Arc<Semaphore>,
    shared: Option<Arc<Semaphore>>,
}

pub struct ChannelReceiver {
    open: Arc<Open>,
    events: mpsc::UnboundedReceiver<Event>,
    /// Read, and the other side not yet told.
    read: usize,
    ended: bool,
}

impl ChannelSender {
    /// What this side answers with, before its first data.
    pub fn head(&self, head: &Value) -> Result<(), ChannelError> {
        let mut st = self.open.mesh.state();
        self.open.entry(&mut st).ok_or(ChannelError::Dropped)?;
        self.open.send(&mut st, HEAD, head.to_string().as_bytes())
    }

    /// Marks this as a transfer, which gives way to everything a person waits
    /// for. Before the first `send`.
    pub fn bulk(&mut self) {
        let mut st = self.open.mesh.state();
        let shared = Arc::clone(
            st.bulk
                .entry(self.open.key.0)
                .or_insert_with(|| Arc::new(Semaphore::new(IN_FLIGHT))),
        );
        if let Some(entry) = self.open.entry(&mut st) {
            entry.shared = Some(Arc::clone(&shared));
            self.shared = Some(shared);
        }
    }

    /// Returns once the bytes are on their way, which waits for the other side
    /// to read what was sent before.
    pub async fn send(&mut self, bytes: &[u8]) -> Result<(), ChannelError> {
        for chunk in bytes.chunks(CHUNK) {
            let count = chunk.len() as u32;
            let gone = |_| ChannelError::Dropped;
            let credit = self.credit.acquire_many(count).await.map_err(gone)?;
            let shared = match &self.shared {
                Some(shared) => {
                    let permit = shared.acquire_many(count).await.map_err(gone)?;
                    self.open.mesh.bulk_turn(chunk.len()).await;
                    Some(permit)
                }
                None => None,
            };
            let mut st = self.open.mesh.state();
            let entry = self.open.entry(&mut st).ok_or(ChannelError::Dropped)?;
            entry.unread += chunk.len();
            // The entry owes them from here on.
            credit.forget();
            if let Some(shared) = shared {
                shared.forget();
            }
            self.open.send(&mut st, DATA, chunk)?;
        }
        Ok(())
    }

    /// No more will be sent. The other direction stays open.
    pub fn end(&mut self) -> Result<(), ChannelError> {
        let mut st = self.open.mesh.state();
        let entry = self.open.entry(&mut st).ok_or(ChannelError::Dropped)?;
        if entry.sent_end {
            return Ok(());
        }
        entry.sent_end = true;
        let over = entry.got_end;
        self.open.send(&mut st, END, &[])?;
        if over {
            st.channels.remove(&self.open.key);
        }
        Ok(())
    }

    /// Ends both directions at once and says why.
    pub fn refuse(self, why: &str) {
        self.open.reset(why);
    }
}

impl ChannelReceiver {
    /// The other side's answer, before `receive`. `None` when it ended without
    /// one.
    pub async fn head(&mut self) -> Result<Option<Value>, ChannelError> {
        match self.events.recv().await {
            Some(Event::Head(head)) => Ok(Some(head)),
            Some(Event::Reset(why)) => Err(ChannelError::Refused(why)),
            Some(Event::End) => {
                self.ended = true;
                Ok(None)
            }
            Some(Event::Data(_)) => {
                Err(ChannelError::Refused("it did not say what it sends".into()))
            }
            None => Err(ChannelError::Dropped),
        }
    }

    /// The next bytes, or `None` when the other side has sent them all.
    pub async fn receive(&mut self) -> Result<Option<Vec<u8>>, ChannelError> {
        if self.ended {
            return Ok(None);
        }
        loop {
            match self.events.recv().await {
                Some(Event::Data(data)) => {
                    self.credit(data.len());
                    return Ok(Some(data));
                }
                Some(Event::End) => {
                    self.ended = true;
                    return Ok(None);
                }
                Some(Event::Reset(why)) => return Err(ChannelError::Refused(why)),
                Some(Event::Head(_)) => {}
                None => return Err(ChannelError::Dropped),
            }
        }
    }

    /// Lets the other side send as much again, a quarter of the window at a
    /// time so that reading small pieces does not cost a frame each.
    fn credit(&mut self, count: usize) {
        self.read += count;
        if self.read < WINDOW / 4 {
            return;
        }
        let mut st = self.open.mesh.state();
        if let Some(entry) = self.open.entry(&mut st) {
            entry.allowed += self.read;
            let read = (self.read as u32).to_be_bytes();
            self.read = 0;
            let _ = self.open.send(&mut st, CREDIT, &read);
        }
    }
}

impl Mesh {
    /// Opens a channel to a peer. `header` says what for; the peer's daemon
    /// decides whether this device may.
    pub async fn open_channel(
        self: &Arc<Self>,
        peer: DeviceId,
        header: &Value,
    ) -> Result<Channel, MeshError> {
        self.ensure_link(peer).await?;
        let mut st = self.state();
        if !st.speaks_channels.contains(&peer) {
            let name = st.peers.get(&peer).map(|p| p.name.clone());
            return Err(MeshError::TooOld(name.unwrap_or_default()));
        }
        st.next_stream = st.next_stream.wrapping_add(1) % ANSWERED;
        let key = (peer, st.next_stream, true);
        let channel = self.keep_channel(&mut st, key);
        let sent = channel
            .sender
            .open
            .send(&mut st, OPEN, header.to_string().as_bytes());
        drop(st);
        sent.map_err(|_| MeshError::Reset(String::new()))?;
        Ok(channel)
    }

    fn keep_channel(self: &Arc<Self>, st: &mut State, key: Key) -> Channel {
        let (events_tx, events) = mpsc::unbounded_channel();
        let credit = Arc::new(Semaphore::new(WINDOW));
        let generation = st.next_generation;
        st.next_generation += 1;
        st.channels.insert(
            key,
            Entry {
                generation,
                events: events_tx,
                credit: Arc::clone(&credit),
                allowed: WINDOW,
                unread: 0,
                shared: None,
                sent_end: false,
                got_end: false,
            },
        );
        let open = Arc::new(Open {
            mesh: Arc::clone(self),
            key,
            generation,
        });
        Channel {
            sender: ChannelSender {
                open: Arc::clone(&open),
                credit,
                shared: None,
            },
            receiver: ChannelReceiver {
                open,
                events,
                read: 0,
                ended: false,
            },
        }
    }

    /// A frame of a channel. `false` when `kind` is not one.
    pub(super) fn on_channel(
        self: &Arc<Self>,
        from: DeviceId,
        kind: u8,
        stream: u32,
        body: &[u8],
    ) -> bool {
        if !(OPEN..=RESET).contains(&kind) {
            return false;
        }
        let key = (from, stream % ANSWERED, stream >= ANSWERED);
        let mut st = self.state();
        if kind == OPEN {
            self.accept(st, key, body);
            return true;
        }
        let Some(entry) = st.channels.get_mut(&key) else {
            return true;
        };
        match kind {
            HEAD => {
                let head = serde_json::from_slice(body).unwrap_or(Value::Null);
                let _ = entry.events.send(Event::Head(head));
            }
            DATA if entry.got_end || body.len() > entry.allowed => {
                // More than it was given room for: nobody would be reading it.
                let _ = entry
                    .events
                    .send(Event::Reset("it sent more than was asked for".into()));
                st.channels.remove(&key);
                let answer = if key.2 { key.1 } else { key.1 | ANSWERED };
                let reset = rpc::frame(RESET, answer, b"too much at once");
                self.send_sealed(&mut st, from, &reset);
            }
            DATA => {
                entry.allowed -= body.len();
                let _ = entry.events.send(Event::Data(body.to_vec()));
            }
            CREDIT => {
                let count = <[u8; 4]>::try_from(body).map_or(0, u32::from_be_bytes) as usize;
                // Never more than was sent, whatever the peer says.
                let count = count.min(entry.unread);
                entry.unread -= count;
                entry.credit.add_permits(count);
                if let Some(shared) = &entry.shared {
                    shared.add_permits(count);
                }
            }
            END => {
                entry.got_end = true;
                let _ = entry.events.send(Event::End);
                if entry.sent_end {
                    st.channels.remove(&key);
                }
            }
            _ => {
                let why = String::from_utf8_lossy(body).into_owned();
                let _ = entry.events.send(Event::Reset(why));
                st.channels.remove(&key);
            }
        }
        true
    }

    fn accept(self: &Arc<Self>, mut st: std::sync::MutexGuard<'_, State>, key: Key, body: &[u8]) {
        let (from, stream, answered) = key;
        let open = st.channels.keys().filter(|k| k.0 == from && !k.2).count();
        let header = serde_json::from_slice::<Value>(body).ok();
        let Some(header) =
            header.filter(|_| !answered && open < MAX_PER_PEER && !st.channels.contains_key(&key))
        else {
            let reset = rpc::frame(RESET, stream | ANSWERED, b"busy");
            self.send_sealed(&mut st, from, &reset);
            return;
        };
        let context: PeerContext = self.context(&st, from);
        let channel = self.keep_channel(&mut st, key);
        // Dropping a refused channel takes this lock.
        drop(st);
        self.host.channel(context, header, channel);
    }

    /// Waits until a transfer may put `count` more bytes on the way: after what
    /// is already waiting to be written, and at the shared rate.
    async fn bulk_turn(&self, count: usize) {
        loop {
            let written = self.written.notified();
            if self.queued.load(std::sync::atomic::Ordering::Relaxed) < QUEUED {
                break;
            }
            // The timeout covers a frame written between the two lines above.
            let _ = tokio::time::timeout(Duration::from_millis(50), written).await;
        }
        let turn = {
            let mut st = self.state();
            let now = Instant::now();
            let turn = st.bulk_next.map_or(now, |next| next.max(now));
            let took = Duration::from_micros(count as u64 * 1_000_000 / BYTES_PER_SECOND);
            st.bulk_next = Some(turn + took);
            turn
        };
        tokio::time::sleep_until(turn.checked_sub(BURST).unwrap_or(turn)).await;
    }
}

/// Whether a device's half of the handshake says it takes channels.
pub(super) fn spoken_by(hello: &[u8]) -> bool {
    serde_json::from_slice::<Value>(hello)
        .is_ok_and(|hello| hello["channels"].as_u64().is_some_and(|v| v >= VERSION))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::{Nop, wired_to};
    use crate::{CloudHost, rpc::Request, rpc::Response};
    use futures_util::future::BoxFuture;
    use serde_json::json;
    use tokio::sync::oneshot;

    /// Hands every channel that is opened to the test.
    struct Takes(mpsc::UnboundedSender<(Value, Channel)>);
    impl CloudHost for Takes {
        fn dispatch(&self, _: PeerContext, _: Request) -> BoxFuture<'static, Response> {
            Box::pin(std::future::ready(Response::json(200, &json!({}))))
        }
        fn note(&self, _: PeerContext, _: Value) {}
        fn channel(&self, _: PeerContext, header: Value, channel: Channel) {
            let _ = self.0.send((header, channel));
        }
        fn linked(&self, _: DeviceId) {}
        fn online(&self, _: DeviceId) {}
        fn revoked(&self) {}
    }

    type Opened = mpsc::UnboundedReceiver<(Value, Channel)>;

    fn pair() -> (Arc<Mesh>, Arc<Mesh>, Opened) {
        let (tx, opened) = mpsc::unbounded_channel();
        let (low, high) = wired_to(Arc::new(Nop), Arc::new(Takes(tx)), |_| false);
        (low, high, opened)
    }

    async fn within<T>(work: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(20), work)
            .await
            .expect("it takes too long")
    }

    #[tokio::test]
    async fn both_sides_talk_until_each_has_ended() {
        let (low, high, mut opened) = pair();
        let mut here = within(low.open_channel(high.me, &json!({"op": "echo"})))
            .await
            .unwrap();
        let (header, mut there) = within(opened.recv()).await.unwrap();
        assert_eq!(header["op"], "echo");
        there.sender.head(&json!({"status": 200})).unwrap();
        assert_eq!(
            within(here.receiver.head()).await.unwrap(),
            Some(json!({"status": 200}))
        );
        here.sender.send(b"question").await.unwrap();
        here.sender.end().unwrap();
        assert_eq!(
            within(there.receiver.receive()).await.unwrap().unwrap(),
            b"question"
        );
        assert_eq!(within(there.receiver.receive()).await, Ok(None));
        there.sender.send(b"answer").await.unwrap();
        there.sender.end().unwrap();
        assert_eq!(
            within(here.receiver.receive()).await.unwrap().unwrap(),
            b"answer"
        );
        assert_eq!(within(here.receiver.receive()).await, Ok(None));
        assert!(low.state().channels.is_empty() && high.state().channels.is_empty());
    }

    /// Nothing piles up for a reader that stands still, and it goes on where
    /// it was once it reads.
    #[tokio::test]
    async fn a_reader_that_stands_still_stops_the_sender_at_the_window() {
        let (low, high, mut opened) = pair();
        let mut here = within(low.open_channel(high.me, &json!({}))).await.unwrap();
        let (_, mut there) = within(opened.recv()).await.unwrap();
        let total = WINDOW * 2 + 5000;
        let (done, mut sent) = oneshot::channel();
        tokio::spawn(async move {
            here.sender.bulk();
            let body: Vec<u8> = (0..total).map(|i| i as u8).collect();
            here.sender.send(&body).await.unwrap();
            here.sender.end().unwrap();
            let _ = done.send(());
            // Keeps the channel until the other side has read it.
            let _ = here.receiver.receive().await;
        });
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(sent.try_recv().is_err(), "it waits for the reader");
        let on_the_way: usize = low.state().channels.values().map(|e| e.unread).sum();
        assert_eq!(on_the_way, WINDOW);
        let mut got = Vec::new();
        while let Some(part) = within(there.receiver.receive()).await.unwrap() {
            got.extend(part);
        }
        assert_eq!(got.len(), total);
        assert!(got.iter().enumerate().all(|(i, byte)| *byte == i as u8));
        drop(there);
        within(async {
            while !low.state().channels.is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        let left = low.state().bulk[&high.me].available_permits();
        assert_eq!(left, IN_FLIGHT, "the shared room is given back");
    }

    #[tokio::test]
    async fn a_refusal_says_why_and_a_lost_link_ends_both_halves() {
        let (low, high, mut opened) = pair();
        let mut here = within(low.open_channel(high.me, &json!({}))).await.unwrap();
        let (_, there) = within(opened.recv()).await.unwrap();
        there.sender.refuse("this folder is gone");
        assert_eq!(
            within(here.receiver.head()).await,
            Err(ChannelError::Refused("this folder is gone".into()))
        );
        assert_eq!(here.sender.send(b"x").await, Err(ChannelError::Dropped));

        let mut here = within(low.open_channel(high.me, &json!({}))).await.unwrap();
        let _there = within(opened.recv()).await.unwrap();
        low.drop_links();
        assert_eq!(
            within(here.receiver.receive()).await,
            Err(ChannelError::Dropped)
        );
        assert_eq!(here.sender.send(b"x").await, Err(ChannelError::Dropped));
    }

    #[tokio::test]
    async fn a_device_that_does_not_know_channels_is_not_sent_one() {
        let (low, high, mut opened) = pair();
        within(low.open_channel(high.me, &json!({}))).await.unwrap();
        within(opened.recv()).await.unwrap();
        // As if its half of the handshake had said nothing of them.
        low.state().speaks_channels.clear();
        let refused = within(low.open_channel(high.me, &json!({}))).await;
        assert!(matches!(refused, Err(MeshError::TooOld(_))));
        assert!(spoken_by(&low.hello()));
        assert!(!spoken_by(br#"{"v":1,"kind":"desktop"}"#));
    }

    #[tokio::test]
    async fn a_peer_that_sends_past_its_room_is_cut_off() {
        let (low, high, mut opened) = pair();
        let mut here = within(low.open_channel(high.me, &json!({}))).await.unwrap();
        within(opened.recv()).await.unwrap();
        let stream = *low.state().channels.keys().next().unwrap();
        for _ in 0..=WINDOW / CHUNK {
            low.on_channel(high.me, DATA, stream.1 | ANSWERED, &[0; CHUNK]);
        }
        let mut read = 0;
        let end = loop {
            match within(here.receiver.receive()).await {
                Ok(Some(part)) => read += part.len(),
                other => break other,
            }
        };
        assert!(matches!(end, Err(ChannelError::Refused(_))));
        assert_eq!(read, WINDOW);
    }
}
