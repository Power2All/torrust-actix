# Cloudflare SPP for NGINX

[`spp.js`](spp.js) makes an NGINX UDP proxy add the Cloudflare Simple Proxy Protocol header to
every datagram it forwards to the tracker, and remove it from every reply on its way back, so the
tracker sees each client's real address. It is an [njs](https://nginx.org/en/docs/njs/) script
for the stream module: no rebuild of NGINX.

## Requirements

NGINX with the stream module and the njs stream module (`ngx_stream_js_module`):

* **nginx.org packages** (`nginx` from nginx.org's own repository): install `nginx-module-njs`.
* **Official Docker images** (`nginx`, `nginx:alpine`, `nginxinc/nginx-unprivileged`): already
  included in `/usr/lib/nginx/modules/`.
* **Other builds**: anything that has `ngx_stream_js_module.so`. `nginx -V` lists the modules
  built in; loadable ones are in the modules directory.

Tested with NGINX 1.31.7 and njs 1.0.2 (`nginxinc/nginx-unprivileged:alpine`), and with Angie
1.12.7 (`docker.angie.software/angie:latest`). On Angie, the file is `/etc/angie/angie.conf`
and the `load_module` line stays the same.

## Install

1. Copy `spp.js` to a directory of its own, for instance `/etc/nginx/njs/`.
2. Add to the top of `nginx.conf`, outside any block:

   ```nginx
   load_module modules/ngx_stream_js_module.so;
   ```

3. Add a `stream` block next to the `http` block (one per `nginx.conf`):

   ```nginx
   stream {
       js_path /etc/nginx/njs/;
       js_import spp from spp.js;

       upstream torrust_udp {
           server 127.0.0.1:16969;
       }

       server {
           listen 6969 udp reuseport;
           listen [::]:6969 udp reuseport;
           proxy_pass torrust_udp;
           proxy_responses 1;
           proxy_timeout 10s;
           js_filter spp.filter;
       }
   }
   ```

   [`nginx.conf`](nginx.conf) is a complete configuration with only this in it.

4. On the tracker's `[[udp_server]]`, set `simple_proxy_protocol = true` and list the address
   NGINX connects from in `proxy_addresses` (see [the overview](../README.md#the-tracker-side)).
   NGINX takes the public port 6969, so the tracker listens elsewhere: this example sends to
   `bind_address = "127.0.0.1:16969"`.
5. `nginx -t && nginx -s reload`.

## Check it

With the tracker's `log_level = "debug"`, each proxied request logs
`[UDP SPP] Extracted real client address: <client> (proxy: <nginx>)`. Without the header the
tracker would record NGINX's address as the peer instead.

[`test.mjs`](test.mjs) checks the address encoding with the njs command line tool:

```sh
docker run --rm -v "$PWD":/t:ro nginxinc/nginx-unprivileged:alpine njs -p /t /t/test.mjs
```

## Notes

* Each client address and port is one stream session; its header is built once, then prepended
  to each of its datagrams.
* `proxy_responses 1` ends a session at its reply, which is right for BitTorrent's
  request/reply UDP protocol and keeps NGINX from holding sessions for `proxy_timeout`.
* A reply that does not start with the header is passed on as it is: a BitTorrent UDP reply
  starts with its action (0 to 3), never with the header's `0x56EC`.
* For many clients, raise `worker_connections` and the open file limit (`worker_rlimit_nofile`):
  each live UDP session holds one.
