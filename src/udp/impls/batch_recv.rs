use crate::udp::udp::MAX_PACKET_SIZE;
use std::net::SocketAddr;
use std::os::unix::io::RawFd;

pub const BATCH: usize = 64;

pub struct RecvBatch {
    bufs: Box<[[u8; MAX_PACKET_SIZE]; BATCH]>,
    addrs: Box<[libc::sockaddr_storage; BATCH]>,
    iovecs: Box<[libc::iovec; BATCH]>,
    msgs: Box<[libc::mmsghdr; BATCH]>,
}

unsafe impl Send for RecvBatch {}

impl Default for RecvBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl RecvBatch {
    /// Allocates the reusable buffers for one `recvmmsg` batch.
    pub fn new() -> Self {
        RecvBatch {
            bufs: Box::new([[0u8; MAX_PACKET_SIZE]; BATCH]),
            addrs: Box::new(unsafe { std::mem::zeroed() }),
            iovecs: Box::new(unsafe { std::mem::zeroed() }),
            msgs: Box::new(unsafe { std::mem::zeroed() }),
        }
    }

    /// Receives up to a full batch of datagrams in one `recvmmsg` call.
    ///
    /// # Errors
    ///
    /// Returns the socket error reported by the kernel.
    pub fn recv(&mut self, fd: RawFd) -> std::io::Result<usize> {
        for i in 0..BATCH {
            let buf_ptr = self.bufs[i].as_mut_ptr() as *mut libc::c_void;
            let addr_ptr = (&mut self.addrs[i] as *mut libc::sockaddr_storage) as *mut libc::c_void;
            self.iovecs[i].iov_base = buf_ptr;
            self.iovecs[i].iov_len = MAX_PACKET_SIZE;
            let iov_ptr = &mut self.iovecs[i] as *mut libc::iovec;
            let hdr = &mut self.msgs[i].msg_hdr;
            hdr.msg_name = addr_ptr;
            hdr.msg_namelen = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
            hdr.msg_iov = iov_ptr;
            hdr.msg_iovlen = 1;
            hdr.msg_control = std::ptr::null_mut();
            hdr.msg_controllen = 0;
            hdr.msg_flags = 0;
            self.msgs[i].msg_len = 0;
        }
        let ret = unsafe {
            libc::recvmmsg(
                fd,
                self.msgs.as_mut_ptr(),
                BATCH as libc::c_uint,
                libc::MSG_DONTWAIT as _,
                std::ptr::null_mut(),
            )
        };
        if ret < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(ret as usize)
    }

    /// Returns the payload slice and source address of the `index`-th datagram of the last batch.
    pub fn datagram(&self, index: usize) -> Option<(&[u8], SocketAddr)> {
        let len = (self.msgs[index].msg_len as usize).min(MAX_PACKET_SIZE);
        let buf = &self.bufs[index][..len];
        let addr = sockaddr_to_socketaddr(&self.addrs[index])?;
        Some((buf, addr))
    }
}

/// Converts a raw `sockaddr_storage` filled by the kernel into a Rust [`SocketAddr`] (`None` for
/// a family other than IPv4/IPv6).
pub(crate) fn sockaddr_to_socketaddr(storage: &libc::sockaddr_storage) -> Option<SocketAddr> {
    let mut copy = socket2::SockAddrStorage::zeroed();
    // SAFETY: `SockAddrStorage` is a transparent wrapper over this platform's `sockaddr_storage`,
    // and the kernel set the family the address is read by.
    let addr = unsafe {
        *copy.view_as::<libc::sockaddr_storage>() = *storage;
        socket2::SockAddr::new(copy, std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t)
    };
    // IP and port only, without the IPv6 flow info and scope id, as before.
    addr.as_socket().map(|addr| SocketAddr::new(addr.ip(), addr.port()))
}