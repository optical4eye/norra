use std::{
    collections::VecDeque,
    sync::{
        Arc,
        mpsc::{self, Receiver, TrySendError},
    },
    thread,
    time::Instant,
};

use super::{
    AppleHardware, CoreKind, CpuTier, Gpu, HISTORY_LENGTH, MemoryPressure, Refresh, Sensors,
};

pub(super) struct Collector {
    receiver: Receiver<AppleHardware>,
    last: Instant,
    current: Option<Arc<AppleHardware>>,
}

impl Collector {
    pub(super) fn new(refresh: &Arc<Refresh>) -> Self {
        Self {
            receiver: start(Arc::clone(refresh)),
            last: Instant::now(),
            current: None,
        }
    }

    pub(super) fn poll(&mut self, refresh: &Arc<Refresh>) -> Option<Arc<AppleHardware>> {
        match self.receiver.try_recv() {
            Ok(sample) => {
                self.current = Some(Arc::new(sample));
                self.last = Instant::now();
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.current = None;
                if self.last.elapsed() >= std::time::Duration::from_secs(30) {
                    *self = Self::new(refresh);
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                if self.last.elapsed() > *refresh.interval.lock().unwrap() * 3 {
                    self.current = None;
                }
            }
        }
        self.current.clone()
    }
}

fn start(refresh: Arc<Refresh>) -> Receiver<AppleHardware> {
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let Ok(mut sampler) = macmon::Sampler::new() else {
            return;
        };
        let mut history = VecDeque::with_capacity(HISTORY_LENGTH);
        // Give the first counter sample a full interval after initialization.
        refresh.wait(Instant::now());
        loop {
            let start = Instant::now();
            let metrics = sampler.get_metrics_now().ok();
            let snapshot = snapshot(sampler.get_soc_info(), metrics.as_ref(), &mut history);
            if let Err(TrySendError::Disconnected(_)) = sender.try_send(snapshot) {
                break;
            }
            refresh.wait(start);
        }
    });
    receiver
}

fn snapshot(
    soc: &macmon::SocInfo,
    metrics: Option<&macmon::Metrics>,
    history: &mut VecDeque<u8>,
) -> AppleHardware {
    let mut snapshot = AppleHardware {
        chip_name: (!soc.chip_name.is_empty()).then(|| soc.chip_name.clone()),
        gpu: Gpu {
            core_count: (soc.gpu_cores > 0).then_some(soc.gpu_cores),
            ..Gpu::default()
        },
        ..AppleHardware::default()
    };
    if let Some(metrics) = metrics {
        snapshot.uptime = metrics.uptime;
        snapshot.cpu_tiers = metrics
            .cpu_tiers
            .iter()
            .filter_map(|tier| {
                let kind = match tier.label.as_str() {
                    "S" => CoreKind::Super,
                    "P" => CoreKind::Performance,
                    "E" => CoreKind::Efficiency,
                    _ => return None,
                };
                if tier.cores.is_empty() {
                    return None;
                }
                Some(CpuTier {
                    kind,
                    frequency_mhz: (tier.freq_mhz > 0).then_some(tier.freq_mhz),
                    active_percent: percent(tier.active_ratio),
                    cores: tier
                        .cores
                        .iter()
                        .map(|core| percent(core.active_ratio))
                        .collect(),
                })
            })
            .collect();
        snapshot.cpu_tiers.sort_by_key(|tier| tier.kind);
        snapshot.memory_pressure = match metrics.memory.pressure_level {
            Some(0) => Some(MemoryPressure::Normal),
            Some(1) => Some(MemoryPressure::Warning),
            Some(2) => Some(MemoryPressure::Critical),
            _ => None,
        };
        snapshot.cpu = Sensors {
            temperature_c: metrics.temp.cpu_temp_avg.filter(|value| value.is_finite()),
            frequency_mhz: metrics
                .cpu_tiers
                .iter()
                .map(|tier| tier.freq_mhz)
                .filter(|&value| value > 0)
                .max(),
            power_w: positive(metrics.cpu_power),
        };
        snapshot.gpu.sensors = Sensors {
            temperature_c: metrics.temp.gpu_temp_avg.filter(|value| value.is_finite()),
            frequency_mhz: (metrics.gpu_freq_mhz > 0).then_some(metrics.gpu_freq_mhz),
            power_w: positive(metrics.gpu_power),
        };
        // macmon uses 0 MHz and 0% for both an idle GPU and a missing residency channel.
        if snapshot.gpu.sensors.frequency_mhz.is_some() {
            snapshot.gpu.active_percent = percent(metrics.gpu_active_ratio);
        }
    }

    if let Some(usage) = snapshot.gpu.active_percent {
        if history.len() == HISTORY_LENGTH {
            history.pop_front();
        }
        history.push_back(usage);
    } else {
        // Avoid drawing adjacent points for samples separated by an unknown interval.
        history.clear();
    }
    snapshot.gpu.history.extend(history.iter().copied());
    snapshot
}

fn percent(ratio: f32) -> Option<u8> {
    (0.0..=1.0)
        .contains(&ratio)
        .then_some((ratio * 100.0).round() as u8)
}

fn positive(value: f32) -> Option<f32> {
    (value.is_finite() && value > 0.0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polls_share_the_same_hardware_until_a_new_sample_arrives() {
        let refresh = Arc::new(Refresh::new(5000));
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut collector = Collector {
            receiver,
            last: Instant::now(),
            current: None,
        };
        sender.send(AppleHardware::default()).unwrap();
        let first = collector.poll(&refresh).unwrap();
        assert!(Arc::ptr_eq(&first, &collector.poll(&refresh).unwrap()));
        sender.send(AppleHardware::default()).unwrap();
        assert!(!Arc::ptr_eq(&first, &collector.poll(&refresh).unwrap()));
    }
}
