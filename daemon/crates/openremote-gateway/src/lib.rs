//! Lets an App use a model source that speaks another API format.
//!
//! [`wire`] holds the translators. They are pure: a request goes in and comes
//! out in the other format, and a reply's events do the same on the way back.
//! Nothing in there opens a connection, reads a file or writes a log.
//!
//! [`server`] is the loopback server an App is pointed at when its requests
//! need translating, or when the credential must stay in RMA.

pub mod server;
pub mod wire;
