use crate::tracker::structs::info_hash::InfoHash;

#[derive(Clone, Debug)]
pub struct ScrapeQueryRequest {
    pub(crate) info_hash: Vec<InfoHash>,
}