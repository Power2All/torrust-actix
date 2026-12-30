use sentry::{
    Transaction,
    TransactionContext
};

/// Starts a Sentry performance transaction when trace-level logging is enabled; returns
/// `None` otherwise so instrumentation is free in production.
pub fn start_trace_transaction(name: &str, operation: &str) -> Option<Transaction> {
    if log::max_level() >= log::LevelFilter::Trace {
        let ctx = TransactionContext::new(name, operation);
        Some(sentry::start_transaction(ctx))
    } else {
        None
    }
}

/// Removes the query string from an event's request before it goes to Sentry: API clients may
/// pass the API key as `?token=`, which Sentry's request data would otherwise carry.
pub fn without_query(mut event: sentry::protocol::Event<'static>) -> Option<sentry::protocol::Event<'static>> {
    if let Some(request) = event.request.as_mut() {
        request.query_string = None;
        if let Some(url) = request.url.as_mut() { url.set_query(None); }
    }
    Some(event)
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_the_api_key_in_a_query_does_not_reach_sentry() {
        let event = sentry::protocol::Event {
            request: Some(sentry::protocol::Request {
                url: "https://tracker.example/api/stats?token=SECRET".parse().ok(),
                query_string: Some("token=SECRET".to_string()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let event = super::without_query(event).unwrap();
        let request = event.request.unwrap();
        assert_eq!(request.url.unwrap().as_str(), "https://tracker.example/api/stats");
        assert_eq!(request.query_string, None);
    }
}
