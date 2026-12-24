use std::time::{Duration, Instant};

const OBSERVATION_WINDOW: Duration = Duration::from_millis(1000);
const BASELINE_INTERVAL: Duration = Duration::from_millis(50);
const CONFIRMATION_INTERVAL: Duration = Duration::from_millis(8);
const OPEN_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Clone, Copy)]
pub enum MapKey {
    Map,
    Escape,
    Inventory,
}

#[derive(Debug, Eq, PartialEq)]
pub enum MapAction {
    Open { toggle_panels: bool },
    Close,
}

#[derive(Clone, Copy)]
enum Probe {
    Open,
    Track,
}

#[derive(Clone, Copy)]
struct Pending {
    probe: Probe,
    deadline: Instant,
    toggle_panels: bool,
}

#[derive(Default)]
pub struct MapCursor {
    last_sample: Option<Instant>,
    visible: Option<bool>,
    pending: Option<Pending>,
    open: bool,
    hidden_since: Option<Instant>,
}

impl MapCursor {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn key(&mut self, key: MapKey, map_open: bool, now: Instant) -> Option<MapAction> {
        self.open = map_open;
        if map_open && matches!(key, MapKey::Map | MapKey::Escape) {
            self.open = false;
            self.hidden_since = None;
            self.pending = Some(Pending {
                probe: Probe::Track,
                deadline: now + OBSERVATION_WINDOW,
                toggle_panels: false,
            });
            return Some(MapAction::Close);
        }
        let pending = self.pending_at(now).map(|pending| pending.probe);
        let probe = match key {
            MapKey::Inventory if map_open => return None,

            MapKey::Map if matches!(pending, Some(Probe::Open)) => Probe::Track,
            MapKey::Map => Probe::Open,
            MapKey::Escape | MapKey::Inventory => Probe::Track,
        };
        self.pending = Some(Pending {
            probe,
            deadline: now + OBSERVATION_WINDOW,
            toggle_panels: false,
        });
        None
    }

    pub fn shift(&mut self, map_open: bool, now: Instant) -> bool {
        if map_open {
            return true;
        }
        if let Some(pending) = self.pending.as_mut()
            && now < pending.deadline
            && matches!(pending.probe, Probe::Open)
        {
            pending.toggle_panels = !pending.toggle_panels;
        }
        false
    }

    pub fn observe(&mut self, visible: Option<bool>, now: Instant) -> Option<MapAction> {
        self.last_sample = Some(now);
        self.pending = self.pending_at(now);
        let visible = visible?;
        let previous = self.visible.replace(visible);
        if visible {
            self.hidden_since = None;
        }
        if self.pending.is_none() && self.open && !visible {
            let since = *self.hidden_since.get_or_insert(now);
            if now.duration_since(since) >= OPEN_INTERVAL {
                self.open = false;
                self.hidden_since = None;
                return Some(MapAction::Close);
            }
        }
        let pending = self.pending?;
        let action = match pending.probe {
            Probe::Open if visible && previous == Some(false) => Some(MapAction::Open {
                toggle_panels: pending.toggle_panels,
            }),
            Probe::Track if previous != Some(visible) => None,
            _ => return None,
        };
        self.pending = None;
        if let Some(action) = &action {
            self.open = matches!(action, MapAction::Open { .. });
        }
        action
    }

    pub fn needs_sample(&self, map_open: bool, now: Instant) -> bool {
        self.pending_at(now).is_some()
            || self.last_sample.is_none_or(|last| {
                now.duration_since(last)
                    >= if map_open {
                        OPEN_INTERVAL
                    } else {
                        BASELINE_INTERVAL
                    }
            })
    }

    pub fn opening(&self, now: Instant) -> bool {
        self.pending_at(now)
            .is_some_and(|p| matches!(p.probe, Probe::Open))
    }

    pub fn next_sample_delay(&self, map_open: bool, now: Instant) -> Option<Duration> {
        if self.pending_at(now).is_some() {
            return Some(CONFIRMATION_INTERVAL);
        }
        Some(self.last_sample.map_or(Duration::ZERO, |last| {
            (if map_open {
                OPEN_INTERVAL
            } else {
                BASELINE_INTERVAL
            })
            .saturating_sub(now.duration_since(last))
        }))
    }

    fn pending_at(&self, now: Instant) -> Option<Pending> {
        self.pending.filter(|pending| now < pending.deadline)
    }
}
