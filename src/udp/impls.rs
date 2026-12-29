pub mod request;
pub mod response;
pub mod udp_server;
pub mod parse_pool;
pub mod simple_proxy_protocol;
#[cfg(target_os = "linux")]
pub mod batch_recv;
#[cfg(target_os = "linux")]
pub mod batch_send;
#[cfg(target_os = "linux")]
pub mod io_uring_recv;
#[cfg(windows)]
pub mod rio_recv;