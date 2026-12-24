use super::*;

const SETTINGS_CHROME_ACTIVE: Duration = Duration::from_millis(33);
const SETTINGS_CHROME_IDLE: Duration = Duration::from_millis(100);
const SETTINGS_LOST_GRACE: Duration = Duration::from_millis(500);
#[derive(Default)]
pub(super) struct SettingsWatch {
    last: Option<SettingsChrome>,
    unrecognized_since: Option<Instant>,
    header_missing: bool,
    confirmed: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum SettingsChange {
    Keep,
    Display(SettingsChrome),
    Suspend,
    Close,
}

impl SettingsWatch {
    pub(super) fn has_tab(&self) -> bool {
        self.last.is_some()
    }

    fn observe(&mut self, sample: Sample, now: Instant) -> SettingsChange {
        if let Ok(chrome) = sample {
            self.confirmed = true;
            self.header_missing = false;
            self.unrecognized_since = None;
            return if self.last.replace(chrome) == Some(chrome) {
                SettingsChange::Keep
            } else {
                SettingsChange::Display(chrome)
            };
        }
        let missing = sample == Err(Miss::NoHeader);
        let was_missing = std::mem::replace(&mut self.header_missing, missing);
        if self.confirmed && missing && was_missing {
            return SettingsChange::Close;
        }
        let since = *self.unrecognized_since.get_or_insert(now);
        if now.duration_since(since) < SETTINGS_LOST_GRACE {
            return SettingsChange::Keep;
        }
        if !self.confirmed {
            return SettingsChange::Close;
        }
        if self.last.take().is_some() {
            return SettingsChange::Suspend;
        }
        SettingsChange::Keep
    }
}

impl WindowGate {
    pub(super) fn chrome_interval(&self) -> Duration {
        if self.settings_watch.header_missing
            || self
                .settings_activity
                .is_some_and(|last| last.elapsed() < Duration::from_millis(350))
        {
            SETTINGS_CHROME_ACTIVE
        } else {
            SETTINGS_CHROME_IDLE
        }
    }

    pub(super) fn check_settings_chrome(&mut self) {
        if self
            .chrome_checked
            .is_some_and(|last| last.elapsed() < self.chrome_interval())
        {
            return;
        }
        self.chrome_checked = Some(Instant::now());
        let data = self.settings_data.lock().unwrap().clone();
        let sample = self.chrome.as_mut().zip(self.placement).zip(data).map_or(
            Err(Miss::CaptureFailed),
            |((sampler, placement), data)| {
                sampler.sample(placement.client, &data.settings_layout().pages)
            },
        );
        match self.settings_watch.observe(sample, Instant::now()) {
            SettingsChange::Keep => {}
            SettingsChange::Display(chrome) => {
                self.send_pointer(self.previous_pointer, PointerAction::Chrome(chrome));
            }
            SettingsChange::Suspend => {
                self.send_pointer(self.previous_pointer, PointerAction::ChromeLost)
            }
            SettingsChange::Close => self.hide(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_transition_and_exit_are_distinct() {
        let mut watch = SettingsWatch::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let tab = |main| SettingsChrome {
            main,
            sub: None,
            scroll: None,
            frame: Default::default(),
        };
        assert_eq!(
            watch.observe(Ok(tab(1)), start),
            SettingsChange::Display(tab(1))
        );
        assert_eq!(
            watch.observe(Err(Miss::NoActiveTab), at(30)),
            SettingsChange::Keep
        );
        assert_eq!(
            watch.observe(Ok(tab(4)), at(90)),
            SettingsChange::Display(tab(4))
        );
        assert_eq!(
            watch.observe(Err(Miss::NoHeader), at(120)),
            SettingsChange::Keep
        );
        assert_eq!(
            watch.observe(Err(Miss::CaptureFailed), at(160)),
            SettingsChange::Keep
        );
        assert_eq!(
            watch.observe(Err(Miss::NoActiveTab), at(1100)),
            SettingsChange::Suspend
        );
        assert_eq!(
            watch.observe(Ok(tab(4)), at(1150)),
            SettingsChange::Display(tab(4))
        );
        assert_eq!(
            watch.observe(Err(Miss::NoHeader), at(1200)),
            SettingsChange::Keep
        );
        assert_eq!(
            watch.observe(Err(Miss::NoHeader), at(1240)),
            SettingsChange::Close
        );
    }
}
