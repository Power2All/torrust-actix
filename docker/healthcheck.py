#!/usr/bin/env python3

import errno
import ssl
import sys
import tomllib
from datetime import datetime
from http.client import HTTPConnection, HTTPSConnection
from socket import socket, AF_INET, AF_INET6, SOCK_DGRAM


def log(kind, message):
    print("%s [%s] %s" % (kind, datetime.now().strftime("%Y-%m-%d %H:%M:%S"), message))


def binds(section, local=True):
    """(ip, port, block) of each enabled block; with local, a wildcard address becomes loopback."""
    found = []
    for block in data.get(section, []):
        if block['enabled']:
            host, port = block['bind_address'].rsplit(":", 1)
            host = host.strip("[]")
            if local:
                host = {"0.0.0.0": "127.0.0.1", "::": "::1"}.get(host, host)
            found.append((host, int(port), block))
    return found


def probe(ip, port, tls):
    """True if an HTTP(S) server answers a HEAD request; any answer counts. The certificate is
    not checked: it names the public host, not the loopback address probed here."""
    try:
        if tls:
            connection = HTTPSConnection(ip, port, timeout=2, context=ssl._create_unverified_context())
        else:
            connection = HTTPConnection(ip, port, timeout=2)
        connection.request('HEAD', '/')
        connection.getresponse()
        return True
    except Exception:
        return False


def udp_in_use(ip, port):
    """True if the address is in use, i.e. the tracker holds it. Any other failure to bind it
    (an address this host does not have) means the tracker cannot hold it either."""
    try:
        with socket(AF_INET6 if ":" in ip else AF_INET, SOCK_DGRAM) as s:
            s.bind((ip, port))
        return False
    except OSError as e:
        return e.errno == errno.EADDRINUSE


with open("./target/release/config.toml", "rb") as f:
    data = tomllib.load(f)

ok = True
for name, section in (("API(S)", 'api_server'), ("HTTP(S)", 'http_server')):
    for ip, port, block in binds(section):
        tls = block['ssl']
        log("I", "Checking %s binding %s:%s SSL=%s" % (name, ip, port, tls))
        if probe(ip, port, tls):
            log("I", "Connection is available")
        else:
            ok = False
            log("E", "Connection is unavailable")

for name, section in (("UDP", 'udp_server'), ("DHT", 'dht_server')):
    for ip, port, _ in binds(section, local=False):
        log("I", "Checking %s binding %s:%s" % (name, ip, port))
        if udp_in_use(ip, port):
            log("I", "Connection is available")
        else:
            ok = False
            log("E", "Connection is unavailable")

log("I" if ok else "E", "Exit Code %d" % (not ok))
sys.exit(0 if ok else 1)
