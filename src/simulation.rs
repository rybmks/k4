use crate::rng::RandomGenerator;
use serde::Deserialize;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, VecDeque};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimulationConfig {
    /// Mean arrival rate, in laundry orders per hour.
    pub arrival_rate_per_hour: f64,
    pub washer_count: usize,
    pub wash_duration_minutes: f64,
    pub opening_hours: f64,
    /// Maximum number of orders waiting; orders in service do not use queue slots.
    pub max_queue_length: usize,
    pub handling_time_min_minutes: f64,
    pub handling_time_max_minutes: f64,
}

impl Default for SimulationConfig {
    fn default() -> Self {
        Self {
            arrival_rate_per_hour: 2.5,
            washer_count: 3,
            wash_duration_minutes: 40.0,
            opening_hours: 12.0,
            max_queue_length: 5,
            handling_time_min_minutes: 1.0,
            handling_time_max_minutes: 5.0,
        }
    }
}

impl SimulationConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !self.arrival_rate_per_hour.is_finite() || self.arrival_rate_per_hour <= 0.0 {
            return Err("Інтенсивність надходження має бути додатним числом.".into());
        }
        if self.washer_count == 0 {
            return Err("Кількість пральних машин має бути більшою за нуль.".into());
        }
        if !self.wash_duration_minutes.is_finite() || self.wash_duration_minutes <= 0.0 {
            return Err("Тривалість циклу прання має бути додатним числом.".into());
        }
        if !self.opening_hours.is_finite() || self.opening_hours <= 0.0 {
            return Err("Тривалість роботи пральні має бути додатним числом.".into());
        }
        if !self.handling_time_min_minutes.is_finite()
            || self.handling_time_min_minutes < 0.0
            || !self.handling_time_max_minutes.is_finite()
            || self.handling_time_max_minutes < self.handling_time_min_minutes
        {
            return Err(
                "Межі додаткового часу мають бути скінченними, невід'ємними та впорядкованими."
                    .into(),
            );
        }
        Ok(())
    }

    fn closing_time_minutes(&self) -> f64 {
        self.opening_hours * 60.0
    }
}

#[derive(Clone, Debug)]
pub struct SimulationStats {
    pub arrivals: u64,
    pub accepted: u64,
    pub rejected: u64,
    pub rejection_fraction: f64,
    pub completed: u64,
    pub completed_after_close: u64,
    pub mean_wait_minutes: f64,
    /// Time-weighted mean queue length during the opening period only.
    pub mean_queue_length_open: f64,
    /// Fraction of washer capacity used during the opening period.
    pub washer_utilization_open: f64,
    pub simulation_end_minutes: f64,
    pub max_queue_length_observed: usize,
    pub min_service_duration_minutes: f64,
    pub max_service_duration_minutes: f64,
}

#[derive(Debug)]
struct Order {
    id: u64,
    arrival_time: f64,
}

#[derive(Clone, Debug)]
enum EventKind {
    Arrival,
    WasherComplete { washer_id: usize, order_id: u64 },
    Closing,
}

impl EventKind {
    // At an exact timestamp, complete service before accepting an arrival.
    fn priority(&self) -> u8 {
        match self {
            Self::WasherComplete { .. } => 0,
            Self::Arrival => 1,
            Self::Closing => 2,
        }
    }
}

#[derive(Clone, Debug)]
struct ScheduledEvent {
    time: f64,
    sequence: u64,
    kind: EventKind,
}

impl PartialEq for ScheduledEvent {
    fn eq(&self, other: &Self) -> bool {
        self.time.to_bits() == other.time.to_bits() && self.sequence == other.sequence
    }
}

impl Eq for ScheduledEvent {}

impl PartialOrd for ScheduledEvent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScheduledEvent {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .time
            .total_cmp(&self.time)
            .then_with(|| other.kind.priority().cmp(&self.kind.priority()))
            .then_with(|| other.sequence.cmp(&self.sequence))
    }
}

#[derive(Debug)]
struct Marking {
    free_washers: VecDeque<usize>,
    waiting_orders: VecDeque<Order>,
    busy_washers: HashMap<usize, u64>,
    completed_orders: u64,
}

pub struct Simulator {
    config: SimulationConfig,
    arrival_rng: RandomGenerator,
    service_rng: RandomGenerator,
    events: BinaryHeap<ScheduledEvent>,
    marking: Marking,
    now: f64,
    next_event_sequence: u64,
    next_order_id: u64,
    arrivals: u64,
    accepted: u64,
    rejected: u64,
    started_orders: u64,
    completed_after_close: u64,
    total_wait_minutes: f64,
    queue_area_open: f64,
    washer_busy_minutes_open: f64,
    max_queue_length_observed: usize,
    min_service_duration_minutes: f64,
    max_service_duration_minutes: f64,
    arrivals_closed: bool,
}

impl Simulator {
    pub fn new(config: SimulationConfig, seed: u64) -> Self {
        let free_washers = (0..config.washer_count).collect();
        Self {
            config,
            arrival_rng: RandomGenerator::new(seed),
            service_rng: RandomGenerator::new(seed ^ 0xD1B5_4A32_D192_ED03),
            events: BinaryHeap::new(),
            marking: Marking {
                free_washers,
                waiting_orders: VecDeque::new(),
                busy_washers: HashMap::new(),
                completed_orders: 0,
            },
            now: 0.0,
            next_event_sequence: 0,
            next_order_id: 1,
            arrivals: 0,
            accepted: 0,
            rejected: 0,
            started_orders: 0,
            completed_after_close: 0,
            total_wait_minutes: 0.0,
            queue_area_open: 0.0,
            washer_busy_minutes_open: 0.0,
            max_queue_length_observed: 0,
            min_service_duration_minutes: f64::INFINITY,
            max_service_duration_minutes: 0.0,
            arrivals_closed: false,
        }
    }

    pub fn run(mut self) -> Result<SimulationStats, String> {
        self.config.validate()?;
        let closing_time = self.config.closing_time_minutes();
        self.schedule_event(closing_time, EventKind::Closing)?;

        let first_arrival = self.sample_interarrival_minutes();
        if first_arrival < closing_time {
            self.schedule_event(first_arrival, EventKind::Arrival)?;
        }

        while let Some(event) = self.events.pop() {
            self.accumulate_queue_area(event.time, closing_time);
            self.now = event.time;

            match event.kind {
                EventKind::Arrival => self.handle_arrival(closing_time)?,
                EventKind::WasherComplete {
                    washer_id,
                    order_id,
                } => {
                    self.handle_washer_complete(washer_id, order_id, closing_time)?;
                }
                EventKind::Closing => self.arrivals_closed = true,
            }

            self.start_waiting_orders(closing_time)?;
            self.check_washer_invariant()?;
        }

        if !self.arrivals_closed
            || !self.marking.waiting_orders.is_empty()
            || !self.marking.busy_washers.is_empty()
        {
            return Err("Симуляція завершилася з незавершеними замовленнями.".into());
        }
        if self.arrivals != self.accepted + self.rejected
            || self.started_orders != self.accepted
            || self.marking.completed_orders != self.accepted
        {
            return Err("Порушено баланс arrivals = accepted + rejected = completed.".into());
        }

        let mean_wait = if self.started_orders == 0 {
            0.0
        } else {
            self.total_wait_minutes / self.started_orders as f64
        };
        let closing_time = self.config.closing_time_minutes();
        let mean_queue_length_open = self.queue_area_open / closing_time;
        let capacity_minutes = self.config.washer_count as f64 * closing_time;
        let washer_utilization_open = self.washer_busy_minutes_open / capacity_minutes;
        let rejection_fraction = if self.arrivals == 0 {
            0.0
        } else {
            self.rejected as f64 / self.arrivals as f64
        };

        Ok(SimulationStats {
            arrivals: self.arrivals,
            accepted: self.accepted,
            rejected: self.rejected,
            rejection_fraction,
            completed: self.marking.completed_orders,
            completed_after_close: self.completed_after_close,
            mean_wait_minutes: mean_wait,
            mean_queue_length_open,
            washer_utilization_open,
            simulation_end_minutes: self.now,
            max_queue_length_observed: self.max_queue_length_observed,
            min_service_duration_minutes: if self.started_orders == 0 {
                0.0
            } else {
                self.min_service_duration_minutes
            },
            max_service_duration_minutes: self.max_service_duration_minutes,
        })
    }

    fn handle_arrival(&mut self, closing_time: f64) -> Result<(), String> {
        if self.arrivals_closed || self.now >= closing_time {
            return Ok(());
        }

        let order_id = self.next_order_id;
        self.next_order_id = self.next_order_id.wrapping_add(1);
        self.arrivals += 1;
        let must_wait = self.marking.free_washers.is_empty();
        if must_wait && self.marking.waiting_orders.len() >= self.config.max_queue_length {
            self.rejected += 1;
        } else {
            self.accepted += 1;
            self.marking.waiting_orders.push_back(Order {
                id: order_id,
                arrival_time: self.now,
            });
            if must_wait {
                self.max_queue_length_observed = self
                    .max_queue_length_observed
                    .max(self.marking.waiting_orders.len());
            }
        }

        let next_arrival = self.now + self.sample_interarrival_minutes();
        if next_arrival < closing_time {
            self.schedule_event(next_arrival, EventKind::Arrival)?;
        }
        Ok(())
    }

    fn handle_washer_complete(
        &mut self,
        washer_id: usize,
        order_id: u64,
        closing_time: f64,
    ) -> Result<(), String> {
        match self.marking.busy_washers.remove(&washer_id) {
            Some(active_order_id) if active_order_id == order_id => {}
            Some(active_order_id) => {
                return Err(format!(
                    "Пральна машина {washer_id} завершила замовлення {active_order_id}, очікувалося {order_id}."
                ));
            }
            None => {
                return Err(format!(
                    "Подія завершення для вільної пральної машини {washer_id}."
                ));
            }
        }

        self.marking.free_washers.push_back(washer_id);
        self.marking.completed_orders += 1;
        if self.now > closing_time {
            self.completed_after_close += 1;
        }
        Ok(())
    }

    fn start_waiting_orders(&mut self, closing_time: f64) -> Result<(), String> {
        while !self.marking.free_washers.is_empty() && !self.marking.waiting_orders.is_empty() {
            let washer_id = self
                .marking
                .free_washers
                .pop_front()
                .expect("перевірено, що є вільна машина");
            let order = self
                .marking
                .waiting_orders
                .pop_front()
                .expect("перевірено, що черга не порожня");

            self.total_wait_minutes += self.now - order.arrival_time;
            self.started_orders += 1;
            self.marking.busy_washers.insert(washer_id, order.id);

            let handling_time = self.service_rng.uniform_inclusive(
                self.config.handling_time_min_minutes,
                self.config.handling_time_max_minutes,
            );
            let service_duration = self.config.wash_duration_minutes + handling_time;
            self.min_service_duration_minutes =
                self.min_service_duration_minutes.min(service_duration);
            self.max_service_duration_minutes =
                self.max_service_duration_minutes.max(service_duration);
            let finish_time = self.now + service_duration;
            let busy_until_close = (closing_time - self.now).clamp(0.0, service_duration);
            self.washer_busy_minutes_open += busy_until_close;
            self.schedule_event(
                finish_time,
                EventKind::WasherComplete {
                    washer_id,
                    order_id: order.id,
                },
            )?;
        }
        Ok(())
    }

    fn sample_interarrival_minutes(&mut self) -> f64 {
        self.arrival_rng
            .exponential(self.config.arrival_rate_per_hour / 60.0)
    }

    fn schedule_event(&mut self, time: f64, kind: EventKind) -> Result<(), String> {
        if !time.is_finite() || time < self.now {
            return Err(format!("Некоректний час модельної події: {time}."));
        }
        let sequence = self.next_event_sequence;
        self.next_event_sequence = self.next_event_sequence.wrapping_add(1);
        self.events.push(ScheduledEvent {
            time,
            sequence,
            kind,
        });
        Ok(())
    }

    fn accumulate_queue_area(&mut self, event_time: f64, closing_time: f64) {
        let open_start = self.now.min(closing_time);
        let open_end = event_time.min(closing_time);
        if open_end > open_start {
            self.queue_area_open +=
                self.marking.waiting_orders.len() as f64 * (open_end - open_start);
        }
    }

    fn check_washer_invariant(&self) -> Result<(), String> {
        let total = self.marking.free_washers.len() + self.marking.busy_washers.len();
        if total != self.config.washer_count {
            return Err(format!(
                "Порушено інваріант ресурсів: вільні + зайняті = {total}, очікується {}.",
                self.config.washer_count
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{SimulationConfig, Simulator};

    fn config() -> SimulationConfig {
        SimulationConfig {
            arrival_rate_per_hour: 120.0,
            washer_count: 1,
            wash_duration_minutes: 40.0,
            opening_hours: 1.0,
            max_queue_length: 0,
            handling_time_min_minutes: 1.0,
            handling_time_max_minutes: 5.0,
        }
    }

    #[test]
    fn zero_queue_capacity_still_uses_free_washer_and_rejects_when_busy() {
        let stats = Simulator::new(config(), 31415).run().unwrap();

        assert!(stats.accepted > 0);
        assert!(stats.rejected > 0);
        assert_eq!(stats.arrivals, stats.accepted + stats.rejected);
        assert_eq!(stats.accepted, stats.completed);
        assert_eq!(stats.max_queue_length_observed, 0);
    }

    #[test]
    fn sampled_service_durations_stay_within_configured_bounds() {
        let stats = Simulator::new(config(), 27182).run().unwrap();

        assert!(stats.min_service_duration_minutes >= 41.0);
        assert!(stats.max_service_duration_minutes <= 45.0);
        assert!(stats.min_service_duration_minutes <= stats.max_service_duration_minutes);
    }
}
