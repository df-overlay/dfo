use super::*;

impl WindowGate {
    pub(super) fn inputs(
        &mut self,
        foreground: HWND,
        eligible: bool,
        input: Option<&mut RawInput>,
    ) -> bool {
        let view = read_view(&self.view);
        let settings = view == OverlayView::Settings
            && self
                .visible
                .is_some_and(|game| foreground == game.hwnd || foreground == self.overlay);
        let panel_wheel = (view == OverlayView::Match
            || view == OverlayView::Lobby && self.fullscreen_menu)
            && self
                .visible
                .is_some_and(|game| foreground == game.hwnd || foreground == self.overlay);
        let eligible = eligible || settings || panel_wheel;
        let shortcuts = eligible && !settings;
        if shortcuts
            && self
                .bindings_checked
                .is_none_or(|last| last.elapsed() >= Duration::from_millis(150))
        {
            let stamp = self
                .settings_file
                .metadata()
                .and_then(|file| Ok((file.modified()?, file.len())))
                .ok();
            if (stamp.is_none() || stamp != self.bindings_stamp)
                && let Ok(changed) = self.bindings.refresh(&self.dir)
            {
                self.bindings_stamp = stamp;
                if changed {
                    self.previous_keys = None;
                    self.map_cursor.reset();
                    self.held.fill(false);
                }
            }
            self.bindings_checked = Some(Instant::now());
        }
        let mut events = Vec::new();
        let mut escape_pressed = false;
        let mut mouse_listening = false;
        let mut lobby_hotkey = (false, false);
        let raw_enabled = input.is_some_and(|input| {
            let chord = shortcuts
                .then(|| self.bindings.overlay.windows_hotkey())
                .flatten();
            lobby_hotkey = input.lobby_hotkey(chord);
            let enabled = input.listen(shortcuts || settings, settings || panel_wheel);
            mouse_listening = input.mouse_listening();
            input.drain(
                (eligible && (enabled || settings || panel_wheel)).then_some(foreground),
                |event| match event {
                    InputEvent::Key(key) if settings && key.key == VK_ESCAPE => {
                        escape_pressed |= key.down;
                    }
                    InputEvent::Key(key) if shortcuts && self.bindings.uses(key.key) => {
                        events.push(event)
                    }
                    InputEvent::Primary(_) | InputEvent::Wheel(_) if settings => events.push(event),
                    InputEvent::Wheel(_) if panel_wheel => events.push(event),
                    _ => (),
                },
            );
            enabled
        });
        self.panel_raw_wheel
            .store(panel_wheel && mouse_listening, Ordering::Release);
        if !eligible {
            self.previous_keys = None;
            self.bindings_checked = None;
            self.held.fill(false);
            return raw_enabled;
        }
        if unsafe { GetForegroundWindow() } != foreground {
            self.map_cursor.reset();
            return raw_enabled;
        }
        if settings && (escape_pressed || unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE)) } < 0) {
            self.hide(false);
            return raw_enabled;
        }
        if settings {
            let pointer = self.placement.as_ref().and_then(Placement::pointer);
            if pointer != self.previous_pointer {
                self.previous_pointer = pointer;
                self.settings_activity = Some(Instant::now());
                self.send_pointer(pointer, PointerAction::Move);
            }
        }
        let now = Instant::now();
        let (registered, pressed) = lobby_hotkey;
        if pressed {
            self.toggle_lobby();
        }
        if raw_enabled {
            self.previous_keys.get_or_insert_with(PressedKeys::default);
        } else if shortcuts {
            self.apply_keys(self.bindings.keys_down(), true, now, registered);
        }
        for event in events {
            match event {
                InputEvent::Key(key) => {
                    if shortcuts && raw_enabled {
                        let held = &mut self.held[usize::from(key.key)];
                        if *held == key.down {
                            continue;
                        }
                        *held = key.down;
                        self.apply_keys(
                            self.bindings.keys_from(|key| self.held[usize::from(key)]),
                            key.down,
                            now,
                            registered
                                && (pressed || !matches!(key.key, VK_CONTROL | VK_MENU | VK_SHIFT)),
                        );
                    }
                }
                InputEvent::Primary(down) => {
                    self.settings_activity = Some(now);
                    self.chrome_checked = None;
                    self.send_pointer(self.previous_pointer, PointerAction::Primary(down));
                }
                InputEvent::Wheel(delta) => {
                    if settings {
                        self.settings_activity = Some(now);
                        self.chrome_checked = None;
                    }
                    let pointer = self.placement.as_ref().and_then(Placement::pointer);
                    self.send_pointer(pointer, PointerAction::Wheel(delta));
                }
            }
        }
        self.check_map_cursor(foreground, now);
        raw_enabled
    }

    pub(super) fn map_input_enabled(&self) -> bool {
        self.foreground_game.is_some()
            && (self.visible.is_none() || read_view(&self.view) == OverlayView::Match)
    }

    fn check_map_cursor(&mut self, foreground: HWND, now: Instant) {
        if !self.map_input_enabled() || !self.map_cursor.needs_sample(self.visible.is_some(), now) {
            return;
        }
        let visible = cursor_visible();
        if unsafe { GetForegroundWindow() } != foreground {
            self.map_cursor.reset();
            return;
        }
        match self.map_cursor.observe(visible, now) {
            Some(MapAction::Open { toggle_panels }) => {
                if toggle_panels {
                    self.toggle_match_panels();
                }
                self.show(OverlayView::Match);
            }
            Some(MapAction::Close) => self.hide(false),
            None => (),
        }
    }

    fn toggle_lobby(&mut self) {
        if self.visible.is_some() && read_view(&self.view) == OverlayView::Lobby {
            self.hide(true);
        } else {
            self.show(OverlayView::Lobby);
        }
    }

    fn apply_keys(&mut self, keys: PressedKeys, key_pressed: bool, now: Instant, registered: bool) {
        let Some(previous) = self.previous_keys.replace(keys) else {
            return;
        };
        let visible = self.visible.map(|_| read_view(&self.view));
        let lobby_open = visible == Some(OverlayView::Lobby);
        let map_open = visible == Some(OverlayView::Match);
        let follow_map = self.map_input_enabled();
        if visible == Some(OverlayView::Settings) {
            return;
        }
        if key_pressed && keys.overlay && !previous.overlay {
            if !registered {
                self.toggle_lobby();
            }
            return;
        }
        if key_pressed && follow_map {
            let key = if keys.map && !previous.map {
                Some(MapKey::Map)
            } else if keys.back && !previous.back {
                Some(MapKey::Escape)
            } else if keys.inventory && !previous.inventory {
                Some(MapKey::Inventory)
            } else {
                None
            };
            if let Some(key) = key
                && self.map_cursor.key(key, map_open, now) == Some(MapAction::Close)
            {
                self.hide(false);
                return;
            }
        }
        if key_pressed && keys.back && !previous.back && lobby_open {
            self.back_requested.store(true, Ordering::Release);
            self.ctx.request_repaint();
        } else if key_pressed
            && follow_map
            && keys.shift
            && !previous.shift
            && self.map_cursor.shift(map_open, now)
        {
            self.toggle_match_panels();
        }
    }

    fn toggle_match_panels(&self) {
        self.match_toggle_requested
            .fetch_xor(true, Ordering::AcqRel);
        self.ctx.request_repaint();
    }
}
