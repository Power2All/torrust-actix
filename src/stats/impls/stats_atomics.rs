use crate::stats::enums::stats_event::StatsEvent;
use crate::stats::structs::stats_atomics::{
    StatsAtomics,
    StatsCounters
};
use crossbeam_utils::CachePadded;
use std::sync::atomic::{
    AtomicI64,
    AtomicUsize,
    Ordering
};

/// Stripes of per-thread deltas. Threads past this many share stripes, which is still correct.
const STRIPES: usize = 64;

/// Deltas up to this size go to a stripe. Larger ones carry client- or API-supplied magnitudes
/// (`completed` off the API path) and go to `base`, saturating; a stripe only ever sees deltas
/// this small, so it cannot wrap in practice.
const STRIPE_MAX_DELTA: u64 = u32::MAX as u64;

thread_local! {
    /// This thread's stripe, handed out round-robin on first use.
    static STRIPE: usize = {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        NEXT.fetch_add(1, Ordering::Relaxed) % STRIPES
    };
}

macro_rules! counter {
    ($($(#[$doc:meta])* $field:ident: $event:ident,)*) => {
        impl StatsCounters {
            /// The atomic behind `event`.
            #[inline]
            fn counter(&self, event: StatsEvent) -> &AtomicI64
            {
                match event {
                    $(StatsEvent::$event => &self.$field,)*
                }
            }
        }
    };
}
stats_counters!(counter);

impl Default for StatsAtomics {
    fn default() -> Self
    {
        StatsAtomics {
            started: AtomicI64::default(),
            base: StatsCounters::default(),
            stripes: (0..STRIPES).map(|_| CachePadded::default()).collect(),
        }
    }
}

/// Adds `value` to `counter`, saturating: a wrapping add could drive it negative, and `-value`
/// overflowed on `i64::MIN`.
#[inline]
fn saturating_add(counter: &AtomicI64, value: i64)
{
    let _ = counter.fetch_update(Ordering::Release, Ordering::Acquire, |current| Some(current.saturating_add(value)));
}

impl StatsAtomics {
    /// Adjusts a statistics counter by `value` (negative values decrement); `0` is a no-op.
    ///
    /// Gauges (`UdpQueueLen`) are stored instead of accumulated.
    #[inline]
    pub fn update_stats(&self, event: StatsEvent, value: i64)
    {
        match event {
            StatsEvent::UdpQueueLen => self.base.counter(event).store(value, Ordering::Release),
            _ if value == 0 => {}
            // One exact counter: `try_claim_torrent_slot` checks it against `max_torrents`.
            StatsEvent::Torrents => saturating_add(&self.base.torrents, value),
            _ if value.unsigned_abs() <= STRIPE_MAX_DELTA => STRIPE.with(|&stripe| {
                self.stripes[stripe].counter(event).fetch_add(value, Ordering::Relaxed);
            }),
            _ => saturating_add(self.base.counter(event), value),
        }
    }

    /// The counter's current value: `base` plus every stripe's delta, clamped to `i64`.
    pub fn get(&self, event: StatsEvent) -> i64
    {
        let total = self.stripes.iter().fold(i128::from(self.base.counter(event).load(Ordering::Acquire)), |total, stripe| {
            total + i128::from(stripe.counter(event).load(Ordering::Relaxed))
        });
        total.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
    }

    /// Overwrites a statistics counter with an absolute value.
    ///
    /// A delta another thread adds while this runs may be lost, as it could be before striping.
    pub fn set_stats(&self, event: StatsEvent, value: i64)
    {
        self.base.counter(event).store(value, Ordering::Release);
        for stripe in self.stripes.iter() {
            stripe.counter(event).store(0, Ordering::Relaxed);
        }
    }
}
