use crate::udp::structs::transaction_id::TransactionId;

/// Why a datagram could not be parsed, reduced to what decides the answer.
#[derive(Debug)]
pub enum RequestParseError {
    /// Answered with a `BadRequest` error packet: the transaction id is known.
    Sendable {
        transaction_id: TransactionId,
    },
    /// Dropped without an answer.
    Unsendable,
}