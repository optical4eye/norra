use norra::metrics::{self, Snapshot};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
pub(crate) struct Stream {
    refresh: Arc<metrics::Refresh>,
    receiver: Option<std::sync::mpsc::Receiver<Snapshot>>,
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
        if self.receiver.is_none() && self.retry.is_none_or(|at| Instant::now() >= at) {
            self.receiver = metrics::start(Arc::clone(&self.refresh));
            self.retry = Some(Instant::now() + Duration::from_secs(5));
        }
        match self.receiver.as_ref()?.try_recv() {
            Ok(snapshot) => {
                self.last = snapshot.sampled_at.unwrap_or_else(Instant::now);
                self.retry = None;
                Some(snapshot)
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.receiver = None;
                self.retry = Some(Instant::now() + Duration::from_secs(5));
                None
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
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
}
