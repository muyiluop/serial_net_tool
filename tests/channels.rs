//! 通道集成测试：验证真实 socket 收发与事件线程。

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

use serial_net_tool::channel::{self, Channel, ChannelEvent};
use serial_net_tool::model::{ChannelKind, ChannelStatus};

fn cfg(pairs: &[(&str, serde_json::Value)]) -> serde_json::Map<String, serde_json::Value> {
    let mut map = serde_json::Map::new();
    for (k, v) in pairs {
        map.insert((*k).to_owned(), v.clone());
    }
    map
}

/// 等待满足条件的事件（其余事件丢弃），带超时。
fn wait_for(
    ch: &Channel,
    mut pred: impl FnMut(&ChannelEvent) -> bool,
    timeout: Duration,
) -> Option<ChannelEvent> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        match ch.events.recv_timeout(left.min(Duration::from_millis(200))) {
            Ok(ev) if pred(&ev) => return Some(ev),
            Ok(_) => continue,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return None,
        }
    }
    None
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

#[test]
fn udp_sends_and_receives_datagrams() {
    let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
    receiver
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let target_port = receiver.local_addr().unwrap().port();

    let ch = channel::open(
        ChannelKind::Udp,
        &cfg(&[
            ("host", serde_json::Value::String("127.0.0.1".into())),
            ("port", serde_json::Value::from(target_port)),
            ("local_port", serde_json::Value::from(0)),
        ]),
    );
    assert!(
        wait_for(
            &ch,
            |e| matches!(e, ChannelEvent::Status(ChannelStatus::Connected)),
            Duration::from_secs(3)
        )
        .is_some()
    );

    ch.send(b"hello-udp".to_vec(), None);
    let mut buf = [0u8; 64];
    let (n, _) = receiver.recv_from(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"hello-udp");

    // 反向：给通道的本地端口发数据，应收到 Data 事件
    let local_port = wait_for(&ch, |_| false, Duration::from_millis(10));
    let _ = local_port;
    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    // 通道没有绑定固定端口时收不到单播，这里只验证发送方向
    sender.send_to(b"x", ("127.0.0.1", target_port)).unwrap();
    drop(ch);
}

#[test]
fn udp_receives_on_fixed_local_port() {
    // 先占一个端口拿到号，再释放给通道绑定
    let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
    let local_port = probe.local_addr().unwrap().port();
    drop(probe);

    let ch = channel::open(
        ChannelKind::Udp,
        &cfg(&[
            ("host", serde_json::Value::String("127.0.0.1".into())),
            ("port", serde_json::Value::from(9)),
            ("local_port", serde_json::Value::from(local_port)),
        ]),
    );
    assert!(
        wait_for(
            &ch,
            |e| matches!(e, ChannelEvent::Status(ChannelStatus::Connected)),
            Duration::from_secs(3)
        )
        .is_some()
    );

    let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
    sender
        .send_to(b"inbound", ("127.0.0.1", local_port))
        .unwrap();
    let ev = wait_for(
        &ch,
        |e| matches!(e, ChannelEvent::Data { .. }),
        Duration::from_secs(3),
    );
    match ev {
        Some(ChannelEvent::Data { data, peer, .. }) => {
            assert_eq!(data, b"inbound");
            assert_eq!(peer.as_deref(), Some("127.0.0.1"));
        }
        other => panic!("expected data event, got {other:?}"),
    }
}

#[test]
fn tcp_server_accepts_and_routes_bidirectional_data() {
    let port = free_port();
    let ch = channel::open(
        ChannelKind::TcpServer,
        &cfg(&[("port", serde_json::Value::from(port))]),
    );
    assert!(
        wait_for(
            &ch,
            |e| matches!(e, ChannelEvent::Status(ChannelStatus::Listening)),
            Duration::from_secs(3)
        )
        .is_some(),
        "server should start listening"
    );

    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    client.write_all(b"from-client").unwrap();

    let ev = wait_for(
        &ch,
        |e| matches!(e, ChannelEvent::Data { .. }),
        Duration::from_secs(3),
    );
    let peer = match ev {
        Some(ChannelEvent::Data { data, peer, .. }) => {
            assert_eq!(data, b"from-client");
            peer.expect("peer tag")
        }
        other => panic!("expected data, got {other:?}"),
    };
    assert!(peer.starts_with("127.0.0.1:"));

    // 服务端定向回写
    ch.send(b"from-server".to_vec(), Some(peer));
    let mut buf = [0u8; 32];
    let n = client.read(&mut buf).unwrap();
    assert_eq!(&buf[..n], b"from-server");
    drop(ch);
}

#[test]
fn tcp_client_connects_and_receives() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 32];
        let n = stream.read(&mut buf).unwrap();
        stream.write_all(&buf[..n]).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    });

    let ch = channel::open(
        ChannelKind::TcpClient,
        &cfg(&[
            ("host", serde_json::Value::String("127.0.0.1".into())),
            ("port", serde_json::Value::from(port)),
        ]),
    );
    assert!(
        wait_for(
            &ch,
            |e| matches!(e, ChannelEvent::Status(ChannelStatus::Connected)),
            Duration::from_secs(3)
        )
        .is_some()
    );
    ch.send(b"ping-tcp".to_vec(), None);

    let ev = wait_for(
        &ch,
        |e| matches!(e, ChannelEvent::Data { .. }),
        Duration::from_secs(3),
    );
    match ev {
        Some(ChannelEvent::Data { data, .. }) => assert_eq!(data, b"ping-tcp"),
        other => panic!("expected echoed data, got {other:?}"),
    }
    let _ = server.join();
    drop(ch);
}

#[test]
fn tcp_client_reports_connection_error() {
    let port = free_port();
    let ch = channel::open(
        ChannelKind::TcpClient,
        &cfg(&[
            ("host", serde_json::Value::String("127.0.0.1".into())),
            ("port", serde_json::Value::from(port)),
        ]),
    );
    assert!(
        wait_for(
            &ch,
            |e| matches!(e, ChannelEvent::Error(_)),
            Duration::from_secs(5)
        )
        .is_some(),
        "expected an error event for refused connection"
    );
}

#[test]
fn delimiter_reassembly_splits_server_stream() {
    let port = free_port();
    let ch = channel::open(
        ChannelKind::TcpServer,
        &cfg(&[
            ("port", serde_json::Value::from(port)),
            ("pkt_mode", serde_json::Value::String("delimiter".into())),
            ("pkt_delimiter", serde_json::Value::String("0A".into())),
        ]),
    );
    assert!(
        wait_for(
            &ch,
            |e| matches!(e, ChannelEvent::Status(ChannelStatus::Listening)),
            Duration::from_secs(3)
        )
        .is_some()
    );
    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client.write_all(b"a\nb\nc").unwrap();

    let mut frames: VecDeque<Vec<u8>> = VecDeque::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while frames.len() < 2 && Instant::now() < deadline {
        if let Some(ChannelEvent::Data { data, .. }) = wait_for(
            &ch,
            |e| matches!(e, ChannelEvent::Data { .. }),
            Duration::from_millis(500),
        ) {
            frames.push_back(data);
        }
    }
    assert_eq!(frames.pop_front().as_deref(), Some(&b"a"[..]));
    assert_eq!(frames.pop_front().as_deref(), Some(&b"b"[..]));
    drop(ch);
}
