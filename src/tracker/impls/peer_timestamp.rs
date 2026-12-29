use crate::tracker::structs::peer_timestamp::PeerTimestamp;
use std::sync::LazyLock;
use std::time::{
    Duration,
    Instant
};

/// What a [`PeerTimestamp`] counts from: the first time one is made.
static ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);

impl PeerTimestamp {
    /// The current time.
    #[inline]
    pub fn now() -> Self {
        Self::from(Instant::now())
    }

    /// Time since this timestamp; zero for one in the future.
    #[inline]
    pub fn elapsed(self) -> Duration {
        Duration::from_millis(Self::now().0.saturating_sub(self.0).max(0) as u64)
    }
}

impl From<Instant> for PeerTimestamp {
    #[inline]
    fn from(instant: Instant) -> Self {
        let origin = *ORIGIN;
        PeerTimestamp(match instant.checked_duration_since(origin) {
            Some(after) => after.as_millis() as i64,
            None => -(origin.duration_since(instant).as_millis() as i64),
        })
    }
}
