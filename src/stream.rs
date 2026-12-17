use norra::metrics::{self, Snapshot};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};
pub(crate) struct Stream {
    refresh: Arc<metrics::Refresh>,
    receiver: Option<Receiver<Snapshot>>,
    last: Instant,
    retry: Option<Instant>,
}

impl Stream {
    pub(crate) fn new(refresh: Arc<metrics::Refresh>) -> Self {
        Self {
            receiver: metrics::start(Arc::clone(&refresh)),
            refresh,
            last: Instant::now(),
            retry: None,
        }
    }
    pub(crate) fn unavailable(&self, interval: u64) -> bool {
        self.retry.is_some()
            || self.last.elapsed() > Duration::from_millis(interval.saturating_mul(3).max(3000))
    }
    pub(crate) fn poll(&mut self) -> Option<Snapshot> {
        self.poll_with(metrics::start)
    }

    fn poll_with(
        &mut self,
        start: impl FnOnce(Arc<metrics::Refresh>) -> Option<Receiver<Snapshot>>,
    ) -> Option<Snapshot> {
        if self.receiver.is_none() && self.retry.is_none_or(|at| Instant::now() >= at) {
            self.receiver = start(Arc::clone(&self.refresh));
            self.retry = Some(Instant::now() + Duration::from_secs(5));
        }
        match self.receiver.as_ref()?.try_recv() {
            Ok(snapshot) => {
                self.last = snapshot.sampled_at.unwrap_or_else(Instant::now);
                self.retry = None;
                Some(snapshot)
            }
            Err(TryRecvError::Disconnected) => {
                self.receiver = None;
                self.retry = Some(Instant::now() + Duration::from_secs(5));
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stalled_and_disconnected_collectors_are_detected() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut stream = Stream {
            refresh: Arc::new(metrics::Refresh::new(1000)),
            receiver: Some(receiver),
            last: Instant::now() - Duration::from_secs(8),
            retry: None,
        };
        assert!(stream.unavailable(1000));
        sender.send(Snapshot::default()).unwrap();
        assert!(stream.poll().is_some());
        assert!(!stream.unavailable(1000));
        drop(sender);
        assert!(stream.poll().is_none());
        assert!(stream.unavailable(1000));
        assert!(stream.retry.unwrap() > Instant::now());
        assert!(stream.receiver.is_none());
    }

    #[test]
    fn disconnected_collector_restarts_only_after_backoff() {
        let (sender, receiver) = std::sync::mpsc::channel();
        drop(sender);
        let mut stream = Stream {
            refresh: Arc::new(metrics::Refresh::new(1000)),
            receiver: Some(receiver),
            last: Instant::now(),
            retry: None,
        };
        assert!(stream.poll().is_none());
        assert!(stream.poll_with(|_| panic!("early restart")).is_none());
        stream.retry = Some(Instant::now());
        let (sender, receiver) = std::sync::mpsc::channel();
        let refresh = Arc::clone(&stream.refresh);
        assert!(
            stream
                .poll_with(|r| {
                    assert!(Arc::ptr_eq(&r, &refresh));
                    Some(receiver)
                })
                .is_none()
        );
        assert!(stream.unavailable(1000));
        sender
            .send(Snapshot {
                uptime: Some(42),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(stream.poll().unwrap().uptime, Some(42));
        assert!(stream.retry.is_none());
        assert!(!stream.unavailable(1000));
    }
}
