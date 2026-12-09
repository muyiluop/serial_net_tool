//! MQTT 客户端通道（对应 Python 版 core/mqtt_channel.py），基于 `rumqttc`。
//!
//! - 发布（主题/QoS/保留）、运行期订阅管理、遗嘱（LWT）
//! - 断线自动重连（指数退避），重连后恢复订阅
//! - 所有 I/O 在独立线程的 tokio 运行时中执行

use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use rumqttc::{AsyncClient, Event, LastWill, MqttOptions as RumqttOptions, Packet, QoS, Transport};

use super::{Channel, ChannelCommand, ChannelEvent, LogLevel, cfg_bool, cfg_str, cfg_u64};
use crate::model::{ChannelKind, ChannelStatus, Subscription};

/// MQTT 通道配置。
pub struct MqttOptions {
    pub host: String,
    pub port: u16,
    pub client_id: String,
    pub username: String,
    pub password: String,
    pub keepalive: u64,
    pub use_tls: bool,
    pub lwt_enable: bool,
    pub lwt_topic: String,
    pub lwt_payload: String,
    pub lwt_qos: u8,
    pub lwt_retain: bool,
    pub publish_topic: String,
    pub publish_qos: u8,
    pub publish_retain: bool,
    pub subscriptions: Vec<Subscription>,
}

impl MqttOptions {
    pub fn from_cfg(cfg: &serde_json::Map<String, serde_json::Value>) -> Self {
        let mut subscriptions: Vec<Subscription> = cfg
            .get("subscriptions")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if subscriptions.is_empty() {
            // 兼容旧格式：subscribes 为换行分隔的主题列表
            if let Some(text) = cfg.get("subscribes").and_then(|v| v.as_str()) {
                subscriptions = text
                    .lines()
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty())
                    .map(|topic| Subscription {
                        topic: topic.into(),
                        qos: 0,
                    })
                    .collect();
            }
        }
        Self {
            host: cfg_str(cfg, "host", "test.mosquitto.org"),
            port: cfg_u64(cfg, "port", 1883) as u16,
            client_id: {
                let id = cfg_str(cfg, "client_id", "serial_net_tool");
                if id.trim().is_empty() {
                    format!("serial_net_tool-{}", crate::util::short_id())
                } else {
                    id
                }
            },
            username: cfg_str(cfg, "username", ""),
            password: cfg_str(cfg, "password", ""),
            keepalive: cfg_u64(cfg, "keepalive", 60),
            use_tls: cfg_bool(cfg, "use_tls", false),
            lwt_enable: cfg_bool(cfg, "lwt_enable", false),
            lwt_topic: cfg_str(cfg, "lwt_topic", ""),
            lwt_payload: cfg_str(cfg, "lwt_payload", ""),
            lwt_qos: cfg_u64(cfg, "lwt_qos", 0) as u8,
            lwt_retain: cfg_bool(cfg, "lwt_retain", false),
            publish_topic: cfg_str(cfg, "publish_topic", ""),
            publish_qos: cfg_u64(cfg, "publish_qos", 0) as u8,
            publish_retain: cfg_bool(cfg, "publish_retain", false),
            subscriptions,
        }
    }
}

pub fn open(options: MqttOptions) -> Channel {
    let (cmd_tx, cmd_rx) = bounded(64);
    let (evt_tx, evt_rx) = bounded(2048);
    let handle = std::thread::Builder::new()
        .name("mqtt-io".into())
        .spawn(move || run(options, cmd_rx, evt_tx))
        .expect("spawn mqtt thread");

    Channel {
        kind: ChannelKind::Mqtt,
        commands: cmd_tx,
        events: evt_rx,
        supports_peers: false,
        supports_subscriptions: true,
        handles: vec![handle],
    }
}

fn qos(value: u8) -> QoS {
    match value {
        1 => QoS::AtLeastOnce,
        2 => QoS::ExactlyOnce,
        _ => QoS::AtMostOnce,
    }
}

struct PublishTarget {
    topic: String,
    qos: u8,
    retain: bool,
}

fn run(
    options: MqttOptions,
    cmd_rx: crossbeam_channel::Receiver<ChannelCommand>,
    evt: Sender<ChannelEvent>,
) {
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connecting));

    let mut mqtt_options = RumqttOptions::new(&options.client_id, &options.host, options.port);
    mqtt_options.set_keep_alive(Duration::from_secs(options.keepalive.max(5)));
    if !options.username.is_empty() {
        mqtt_options.set_credentials(&options.username, &options.password);
    }
    if options.use_tls {
        mqtt_options.set_transport(Transport::tls_with_default_config());
    }
    if options.lwt_enable && !options.lwt_topic.is_empty() {
        mqtt_options.set_last_will(LastWill::new(
            &options.lwt_topic,
            options.lwt_payload.clone(),
            qos(options.lwt_qos),
            options.lwt_retain,
        ));
    }

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            let _ = evt.send(ChannelEvent::Error(format!("tokio runtime failed: {e}")));
            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
            let _ = evt.send(ChannelEvent::Closed);
            return;
        }
    };

    let mut subscriptions = options.subscriptions.clone();
    let publish = PublishTarget {
        topic: options.publish_topic.clone(),
        qos: options.publish_qos,
        retain: options.publish_retain,
    };
    let _ = evt.send(ChannelEvent::Subscriptions(subscriptions.clone()));
    let host = options.host.clone();
    let port = options.port;
    let use_tls = options.use_tls;

    runtime.block_on(async move {
        let (client, mut eventloop) = AsyncClient::new(mqtt_options, 128);
        let (cmd_tx, mut cmd_rx_async) = tokio::sync::mpsc::unbounded_channel::<ChannelCommand>();

        // crossbeam -> tokio 桥接线程：关闭后 200ms 内自行退出
        let bridge_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let bridge_stop_thread = bridge_stop.clone();
        let bridge = std::thread::spawn(move || {
            while !bridge_stop_thread.load(std::sync::atomic::Ordering::Relaxed) {
                match cmd_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(cmd) => {
                        if cmd_tx.send(cmd).is_err() {
                            break;
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        let mut publish = publish;
        let mut attempts: u32 = 0;

        loop {
            tokio::select! {
                cmd = cmd_rx_async.recv() => {
                    match cmd {
                        Some(ChannelCommand::Send { data, target }) => {
                            let topic = target.filter(|t| !t.is_empty()).unwrap_or_else(|| publish.topic.clone());
                            if topic.is_empty() {
                                let _ = evt.send(ChannelEvent::Log {
                                    level: LogLevel::Warn,
                                    message: "mqtt: no publish topic configured".into(),
                                });
                            } else if let Err(e) = client.publish(&topic, qos(publish.qos), publish.retain, data).await {
                                let _ = evt.send(ChannelEvent::Error(format!("mqtt publish failed: {e}")));
                            } else {
                                let _ = evt.send(ChannelEvent::Log {
                                    level: LogLevel::Info,
                                    message: format!("mqtt published to {topic}"),
                                });
                            }
                        }
                        Some(ChannelCommand::SetPublish { topic, qos: q, retain }) => {
                            publish = PublishTarget { topic, qos: q, retain };
                        }
                        Some(ChannelCommand::Subscribe { topic, qos: q }) => {
                            if !subscriptions.iter().any(|s| s.topic == topic) {
                                subscriptions.push(Subscription { topic: topic.clone(), qos: q });
                            }
                            if let Err(e) = client.subscribe(&topic, qos(q)).await {
                                let _ = evt.send(ChannelEvent::Error(format!("mqtt subscribe failed: {e}")));
                            }
                            let _ = evt.send(ChannelEvent::Subscriptions(subscriptions.clone()));
                        }
                        Some(ChannelCommand::Unsubscribe { topic }) => {
                            subscriptions.retain(|s| s.topic != topic);
                            if let Err(e) = client.unsubscribe(&topic).await {
                                let _ = evt.send(ChannelEvent::Error(format!("mqtt unsubscribe failed: {e}")));
                            }
                            let _ = evt.send(ChannelEvent::Subscriptions(subscriptions.clone()));
                        }
                        Some(ChannelCommand::Close) | None => {
                            let _ = client.disconnect().await;
                            break;
                        }
                    }
                }
                event = eventloop.poll() => {
                    match event {
                        Ok(Event::Incoming(Packet::ConnAck(_))) => {
                            attempts = 0;
                            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connected));
                            let _ = evt.send(ChannelEvent::Log {
                                level: LogLevel::Info,
                                message: format!("mqtt connected to {host}:{port}{}", if use_tls { " (tls)" } else { "" }),
                            });
                            // 重连后恢复订阅
                            let subs = subscriptions.clone();
                            for sub in subs {
                                let _ = client.subscribe(&sub.topic, qos(sub.qos)).await;
                                let _ = evt.send(ChannelEvent::Log {
                                    level: LogLevel::Info,
                                    message: format!("mqtt subscribed: {}", sub.topic),
                                });
                            }
                            let _ = evt.send(ChannelEvent::Subscriptions(subscriptions.clone()));
                        }
                        Ok(Event::Incoming(Packet::Publish(msg))) => {
                            let _ = evt.send(ChannelEvent::Data {
                                data: msg.payload.to_vec(),
                                peer: None,
                                topic: Some(msg.topic.clone()),
                            });
                        }
                        Ok(Event::Incoming(Packet::Disconnect)) => {
                            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Reconnecting));
                        }
                        Ok(_) => {}
                        Err(e) => {
                            attempts = attempts.saturating_add(1);
                            let backoff = (1000u64 << attempts.min(5)).min(30_000);
                            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Reconnecting));
                            let _ = evt.send(ChannelEvent::Log {
                                level: LogLevel::Warn,
                                message: format!(
                                    "mqtt connection lost (attempt {attempts}): {e}; retrying in {}s",
                                    backoff / 1000
                                ),
                            });
                            tokio::time::sleep(Duration::from_millis(backoff)).await;
                        }
                    }
                }
            }
        }

        let _ = evt.send(ChannelEvent::Subscriptions(Vec::new()));
        let _ = evt.send(ChannelEvent::Status(ChannelStatus::Disconnected));
        let _ = evt.send(ChannelEvent::Closed);
        bridge_stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = bridge.join();
    });
}
