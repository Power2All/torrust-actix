# frozen_string_literal: true

# ruby test_spp_proxy.rb   (from this directory)
require 'minitest/autorun'
require_relative 'spp_proxy'

class SppProxyTest < Minitest::Test
  HEADER_HEX = '56ec00000000000000000000ffff0a00000100000000000000000000ffffc0000207c8d51b39'

  def test_header_layout
    assert_equal HEADER_HEX, SppProxy.header('10.0.0.1', 51_413, '192.0.2.7', 6969).unpack1('H*')
  end

  def test_addresses
    {
      '1.2.3.4' => '00000000000000000000ffff01020304',
      '2001:db8::1' => '20010db8000000000000000000000001',
      'fe80::1%eth0' => 'fe800000000000000000000000000001',
      '::ffff:10.0.0.5' => '00000000000000000000ffff0a000005',
      '::' => '00000000000000000000000000000000'
    }.each { |text, want| assert_equal want, SppProxy.address_bytes(text).unpack1('H*'), text }
  end

  def test_parse_returns_client_and_payload
    datagram = [HEADER_HEX].pack('H*') + 'reply'
    assert_equal ['10.0.0.1', 51_413, 'reply'], SppProxy.parse(datagram, true)
    assert_equal ['::ffff:10.0.0.1', 51_413, 'reply'], SppProxy.parse(datagram, false)
    v6 = SppProxy.header('2001:db8::1', 1, '::1', 2) + 'x'
    assert_equal ['2001:db8::1', 1, 'x'], SppProxy.parse(v6, false)
    assert_nil SppProxy.parse(v6, true)
  end

  def test_parse_rejects_a_datagram_without_header
    assert_nil SppProxy.parse("\0\0\0\1".b + ("\0" * 40), true)
    assert_nil SppProxy.parse("\x56\xEC".b, true)
  end

  def test_the_fast_path_builds_the_same_header
    client = Addrinfo.udp('10.0.0.1', 51_413)
    proxy = Addrinfo.udp('192.0.2.7', 6969)
    built = SppProxy::MAGIC + SppProxy.sockaddr_address(client) + SppProxy.sockaddr_address(proxy) +
            client.to_sockaddr.byteslice(2, 2) + [6969].pack('n')
    assert_equal HEADER_HEX, built.unpack1('H*')
    v6 = Addrinfo.udp('2001:db8::1', 1)
    assert_equal '20010db8000000000000000000000001', SppProxy.sockaddr_address(v6).unpack1('H*')
  end

  def test_replies_go_to_the_client_in_the_header
    datagram = [HEADER_HEX].pack('H*') + 'reply'
    assert_equal Socket.sockaddr_in(51_413, '10.0.0.1'), SppProxy.reply_sockaddr(datagram, true)
    assert_equal Socket.sockaddr_in(51_413, '::ffff:10.0.0.1'), SppProxy.reply_sockaddr(datagram, false)
    v6 = SppProxy.header('2001:db8::1', 1, '::1', 2)
    assert_nil SppProxy.reply_sockaddr(v6, true)
    assert_nil SppProxy.reply_sockaddr("\0\0\0\1".b + ("\0" * 40), true)
  end

  def test_split_address
    assert_equal ['::1', 6969], SppProxy.split_address('[::1]:6969')
    assert_equal ['1.2.3.4', 80], SppProxy.split_address('1.2.3.4:80')
  end
end
