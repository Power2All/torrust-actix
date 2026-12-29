macro_rules! stats_event {
    ($($(#[$doc:meta])* $field:ident: $event:ident,)*) => {
        /// A statistics counter, named after its [`StatsAtomics`](crate::stats::structs::stats_atomics::StatsAtomics) field.
        #[derive(Debug, Clone, Copy)]
        pub enum StatsEvent {
            $($(#[$doc])* $event,)*
        }
    };
}
stats_counters!(stats_event);
