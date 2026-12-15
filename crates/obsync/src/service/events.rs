//! In-process event bus for the admin console's event stream.
//! See `docs/05-admin-plane.md` §5.
//!
//! Events carry only IDs and state summaries, never secrets. Each has an
//! ID `<boot>-<seq>`: `boot` changes on every start, so a console that
//! reconnects after a restart is told to reload instead of replaying.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};

use tokio::sync::broadcast;

/// Events kept for replay after a reconnect.
const RING_SIZE: usize = 1024;
/// Events buffered per subscriber before it is told to resynchronise.
const CHANNEL_SIZE: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminEvent {
    pub id: String,
    pub seq: u64,
    pub kind: &'static str,
    /// JSON object.
    pub data: String,
}

#[derive(Debug)]
struct Ring {
    next_seq: u64,
    events: VecDeque<Arc<AdminEvent>>,
}

#[derive(Debug)]
pub struct EventBus {
    boot: String,
    ring: Mutex<Ring>,
    tx: broadcast::Sender<Arc<AdminEvent>>,
}

/// A new subscription: events to replay first, then the live receiver.
#[derive(Debug)]
pub struct Subscription {
    /// The requested position could not be replayed; reload everything.
    pub resync: bool,
    pub replay: Vec<Arc<AdminEvent>>,
    pub live: broadcast::Receiver<Arc<AdminEvent>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        let boot = format!("{:08x}", rand_u32());
        let (tx, _) = broadcast::channel(CHANNEL_SIZE);
        Self {
            boot,
            ring: Mutex::new(Ring {
                next_seq: 1,
                events: VecDeque::new(),
            }),
            tx,
        }
    }

    fn ring(&self) -> std::sync::MutexGuard<'_, Ring> {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn publish(&self, kind: &'static str, data: serde_json::Value) {
        let mut ring = self.ring();
        let seq = ring.next_seq;
        ring.next_seq += 1;
        let event = Arc::new(AdminEvent {
            id: format!("{}-{seq}", self.boot),
            seq,
            kind,
            data: data.to_string(),
        });
        ring.events.push_back(Arc::clone(&event));
        if ring.events.len() > RING_SIZE {
            ring.events.pop_front();
        }
        // Sent under the lock so that subscribers see the ring's order.
        let _ = self.tx.send(event);
    }

    /// Subscribes, replaying events after `last_event_id` when possible.
    pub fn subscribe(&self, last_event_id: Option<&str>) -> Subscription {
        let ring = self.ring();
        let live = self.tx.subscribe();
        let Some(last) = last_event_id else {
            return Subscription {
                resync: false,
                replay: Vec::new(),
                live,
            };
        };
        let position = last
            .split_once('-')
            .filter(|(boot, _)| *boot == self.boot)
            .and_then(|(_, seq)| seq.parse::<u64>().ok())
            .filter(|seq| *seq < ring.next_seq);
        let oldest = ring.events.front().map_or(ring.next_seq, |e| e.seq);
        match position {
            Some(seq) if seq + 1 >= oldest => Subscription {
                resync: false,
                replay: ring
                    .events
                    .iter()
                    .filter(|e| e.seq > seq)
                    .cloned()
                    .collect(),
                live,
            },
            _ => Subscription {
                resync: true,
                replay: Vec::new(),
                live,
            },
        }
    }
}

fn rand_u32() -> u32 {
    crate::crypto::random::bytes::<4>().map_or_else(
        |_| {
            // Uniqueness across restarts is what matters; time is enough.
            u32::try_from(crate::domain::time::now_ms() & 0xffff_ffff).unwrap_or(0)
        },
        |bytes| u32::from_le_bytes(*bytes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replays_after_the_last_seen_event() {
        let bus = EventBus::new();
        for n in 0..3 {
            bus.publish("vault.updated", serde_json::json!({ "n": n }));
        }
        let first = format!("{}-1", bus.boot);
        let sub = bus.subscribe(Some(&first));
        assert!(!sub.resync);
        let seqs: Vec<u64> = sub.replay.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [2, 3]);

        let latest = format!("{}-3", bus.boot);
        assert!(bus.subscribe(Some(&latest)).replay.is_empty());
        assert!(!bus.subscribe(None).resync);
    }

    #[test]
    fn unknown_positions_ask_for_a_resync() {
        let bus = EventBus::new();
        bus.publish("vault.updated", serde_json::json!({}));
        for id in ["other-1", "garbage", &format!("{}-99", bus.boot)] {
            assert!(bus.subscribe(Some(id)).resync, "{id}");
        }
    }

    #[test]
    fn positions_older_than_the_ring_ask_for_a_resync() {
        let bus = EventBus::new();
        for _ in 0..RING_SIZE + 5 {
            bus.publish("vault.updated", serde_json::json!({}));
        }
        assert!(bus.subscribe(Some(&format!("{}-1", bus.boot))).resync);
        let recent = format!("{}-{}", bus.boot, RING_SIZE + 3);
        assert_eq!(bus.subscribe(Some(&recent)).replay.len(), 2);
    }

    #[tokio::test]
    async fn live_events_reach_subscribers() {
        let bus = EventBus::new();
        let mut sub = bus.subscribe(None);
        bus.publish("alert.raised", serde_json::json!({ "alert_id": "a" }));
        let event = sub.live.recv().await.unwrap();
        assert_eq!(event.kind, "alert.raised");
        assert_eq!(event.data, r#"{"alert_id":"a"}"#);
    }
}
