use crate::websocket::structs::cluster_response::ClusterResponse;
use tokio::sync::oneshot;

pub type PendingRequestSender = oneshot::Sender<ClusterResponse>;
