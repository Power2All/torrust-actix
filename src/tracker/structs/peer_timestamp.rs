/// When a peer last announced, as signed milliseconds from a process-wide origin.
///
/// 8 bytes where an [`Instant`](std::time::Instant) takes 16, in a struct stored once per peer.
/// Signed so that an `Instant` from before the origin (a test's aged peer) still converts.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct PeerTimestamp(pub i64);
