use crate::udp::impls::batch_recv::BATCH;
use std::net::SocketAddr;
use std::os::unix::io::RawFd;

/// Replies to one socket, sent with one `sendmmsg` per batch instead of one `sendto` each.
///
/// The buffers are reused from batch to batch, so encoding a reply allocates nothing once they
/// have grown to the largest reply seen.
pub struct SendBatch {
    bufs: Vec<Vec<u8>>,
    addrs: Vec<socket2::SockAddr>,
    len: usize,
}

impl Default for SendBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl SendBatch {
    /// Creates an empty batch.
    pub fn new() -> Self {
        SendBatch { bufs: Vec::new(), addrs: Vec::new(), len: 0 }
    }

    /// Queued replies.
    pub fn len(&self) -> usize {
        self.len
    }

    /// `true` when nothing is queued.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// `true` when the batch cannot take another reply.
    pub fn is_full(&self) -> bool {
        self.len >= BATCH
    }

    /// Queues a reply to `addr`: returns its emptied buffer to encode it into. The caller must
    /// flush first when the batch [is full](Self::is_full).
    pub fn push(&mut self, addr: SocketAddr) -> &mut Vec<u8> {
        debug_assert!(!self.is_full());
        if self.len == self.bufs.len() {
            self.bufs.push(Vec::with_capacity(128));
            self.addrs.push(addr.into());
        } else {
            self.addrs[self.len] = addr.into();
        }
        let buf = &mut self.bufs[self.len];
        buf.clear();
        self.len += 1;
        buf
    }

    /// Drops the reply queued last, for one that failed to encode.
    pub fn pop(&mut self) {
        self.len = self.len.saturating_sub(1);
    }

    /// Sends the queued replies from `start` on in one `sendmmsg`; returns how many went out.
    ///
    /// # Errors
    ///
    /// Returns the socket error of the reply at `start`, which was not sent; `WouldBlock` when
    /// the send buffer is full.
    pub fn send(&self, fd: RawFd, start: usize) -> std::io::Result<usize> {
        let count = self.len.saturating_sub(start);
        if count == 0 {
            return Ok(0);
        }
        // SAFETY: all-zero is a valid `iovec` and `mmsghdr` (null pointers, zero lengths).
        let mut iovecs: [libc::iovec; BATCH] = unsafe { std::mem::zeroed() };
        let mut msgs: [libc::mmsghdr; BATCH] = unsafe { std::mem::zeroed() };
        for i in 0..count {
            let buf = &self.bufs[start + i];
            let addr = &self.addrs[start + i];
            iovecs[i].iov_base = buf.as_ptr() as *mut libc::c_void;
            iovecs[i].iov_len = buf.len();
            let hdr = &mut msgs[i].msg_hdr;
            hdr.msg_name = addr.as_ptr() as *mut libc::c_void;
            hdr.msg_namelen = addr.len();
            hdr.msg_iov = &mut iovecs[i];
            hdr.msg_iovlen = 1;
        }
        // SAFETY: every header points into `iovecs`, `self.bufs` and `self.addrs`, which outlive
        // the call; the kernel only reads them (it writes `msg_len`, in `msgs`).
        let ret = unsafe { libc::sendmmsg(fd, msgs.as_mut_ptr(), count as libc::c_uint, libc::MSG_DONTWAIT as _) };
        if ret < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(ret as usize)
    }

    /// Empties the batch, keeping its buffers.
    pub fn clear(&mut self) {
        self.len = 0;
    }
}
