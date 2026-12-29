use serde::{
    Deserialize,
    Serialize
};

macro_rules! stats {
    ($($(#[$doc:meta])* $field:ident: $event:ident,)*) => {
        /// A point-in-time copy of the tracker statistics, served by `/api/stats`.
        #[derive(Serialize, Deserialize, Clone, Copy)]
        pub struct Stats {
            /// Unix timestamp (seconds) when the tracker process started.
            pub started: i64,
            /// Whether whitelist mode is on.
            pub whitelist_enabled: bool,
            /// Whether blacklist mode is on.
            pub blacklist_enabled: bool,
            /// Whether announce keys are required.
            pub keys_enabled: bool,
            $($(#[$doc])* pub $field: i64,)*
        }
    };
}
stats_counters!(stats);
