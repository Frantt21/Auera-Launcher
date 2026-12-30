use std::time::{Duration, Instant};

use gilrs::{Axis, Button, EventType, GamepadId, Gilrs, PowerInfo};
use serde::Serialize;

use crate::config::{GamepadBindings, GamepadLayout};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Menu,
    Context,
    PreviousSection,
    NextSection,
    Delete,
    Shift,
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ControllerFamily {
    Playstation,
    Xbox,
    Nintendo,
    Generic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BatteryState {
    Unknown,
    Wired,
    Discharging,
    Charging,
    Charged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct GamepadBattery {
    pub state: BatteryState,
    pub percent: Option<u8>,
}

impl Default for GamepadBattery {
    fn default() -> Self {
        Self {
            state: BatteryState::Unknown,
            percent: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GamepadEvent {
    Connected { name: String },
    Disconnected { name: String },
    LowBattery { name: String, percent: u8, threshold: u8 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GamepadInfo {
    pub name: String,
    pub family: ControllerFamily,
    pub bindings: GamepadBindings,
    pub battery: GamepadBattery,
}

#[derive(Debug, Clone, Copy)]
struct Bindings {
    confirm: Option<Button>,
    back: Option<Button>,
    menu: Option<Button>,
    context: Option<Button>,
    previous_section: Option<Button>,
    next_section: Option<Button>,
}

pub struct Gamepad {
    gilrs: Gilrs,
    pad_id: Option<GamepadId>,
    name: String,
    vendor: Option<u16>,
    product: Option<u16>,
    bindings: Bindings,
    battery: GamepadBattery,
    battery_alerts: BatteryAlerts,
    battery_at: Instant,
    battery_ready: bool,
    stick_x: bool,
    stick_y: bool,
    last_repeat: Instant,
    held: Option<Nav>,
    held_buttons: Vec<Nav>,
}

const PRESS: f32 = 0.55;
const RELEASE: f32 = 0.35;
const REPEAT: Duration = Duration::from_millis(180);
const BATTERY_REFRESH: Duration = Duration::from_secs(5);
const BATTERY_THRESHOLDS: [u8; 3] = [5, 15, 20];

#[derive(Default)]
struct BatteryAlerts {
    alerted: [bool; 3],
}

impl BatteryAlerts {
    fn reset(&mut self) {
        self.alerted = [false; 3];
    }

    fn observe(&mut self, battery: GamepadBattery) -> Option<(u8, u8)> {
        let percent = battery.percent?;
        for (index, threshold) in BATTERY_THRESHOLDS.iter().enumerate() {
            if percent > *threshold {
                self.alerted[index] = false;
            }
        }
        if battery.state != BatteryState::Discharging {
            return None;
        }
        let mut crossed = None;
        for (index, threshold) in BATTERY_THRESHOLDS.iter().enumerate() {
            if percent <= *threshold && !self.alerted[index] {
                if crossed.is_none() {
                    crossed = Some(*threshold);
                }
            }
        }
        let threshold = crossed?;
        for (index, limit) in BATTERY_THRESHOLDS.iter().enumerate() {
            if percent <= *limit {
                self.alerted[index] = true;
            }
        }
        Some((threshold, percent))
    }
}

impl Gamepad {
    pub fn new() -> Option<Self> {
        let gilrs = Gilrs::new().ok()?;
        let mut pad = Self {
            gilrs,
            pad_id: None,
            name: String::new(),
            vendor: None,
            product: None,
            bindings: resolve_bindings(&GamepadBindings::default()),
            battery: GamepadBattery::default(),
            battery_alerts: BatteryAlerts::default(),
            battery_at: Instant::now(),
            battery_ready: false,
            stick_x: false,
            stick_y: false,
            last_repeat: Instant::now(),
            held: None,
            held_buttons: Vec::new(),
        };
        pad.refresh_identity();
        Some(pad)
    }

    fn refresh_identity(&mut self) {
        let next = self.gilrs.gamepads().next().map(|(id, pad)| {
            (
                Some(id),
                pad.name().to_string(),
                pad.vendor_id(),
                pad.product_id(),
            )
        });
        let (next_id, next_name, next_vendor, next_product) = match next {
            Some((id, name, vendor, product)) => (id, name, vendor, product),
            None => (None, String::new(), None, None),
        };
        if next_id != self.pad_id || next_name != self.name {
            self.stick_x = false;
            self.stick_y = false;
            self.held = None;
            self.held_buttons.clear();
            self.battery = GamepadBattery::default();
            self.battery_alerts.reset();
            self.battery_ready = false;
        }
        self.pad_id = next_id;
        self.name = next_name;
        self.vendor = next_vendor;
        self.product = next_product;
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn family(&self, layout: GamepadLayout) -> ControllerFamily {
        match layout {
            GamepadLayout::Playstation => ControllerFamily::Playstation,
            GamepadLayout::Xbox => ControllerFamily::Xbox,
            GamepadLayout::Nintendo => ControllerFamily::Nintendo,
            GamepadLayout::Generic => ControllerFamily::Generic,
            GamepadLayout::Auto => self.detected_family(),
        }
    }

    fn detected_family(&self) -> ControllerFamily {
        match self.vendor {
            Some(0x054c) => return ControllerFamily::Playstation,
            Some(0x045e) => return ControllerFamily::Xbox,
            Some(0x057e) => return ControllerFamily::Nintendo,
            _ => {}
        }
        let name = self.name.to_lowercase();
        if name.contains("dualshock")
            || name.contains("dualsense")
            || name.contains("playstation")
            || name.contains("sony")
        {
            ControllerFamily::Playstation
        } else if name.contains("xbox") || name.contains("xinput") {
            ControllerFamily::Xbox
        } else if name.contains("nintendo")
            || name.contains("switch")
            || name.contains("joy-con")
        {
            ControllerFamily::Nintendo
        } else {
            ControllerFamily::Generic
        }
    }

    pub fn info(
        &mut self,
        family: ControllerFamily,
        bindings: GamepadBindings,
    ) -> (GamepadInfo, Option<GamepadEvent>) {
        let mut event = None;
        if !self.battery_ready || self.battery_at.elapsed() >= BATTERY_REFRESH {
            self.battery = self
                .gilrs
                .gamepads()
                .next()
                .map(|(_, pad)| battery_from_power(pad.power_info()))
                .unwrap_or_default();
            self.battery_at = Instant::now();
            self.battery_ready = true;
            if let Some((threshold, percent)) = self.battery_alerts.observe(self.battery) {
                if !self.name.is_empty() {
                    event = Some(GamepadEvent::LowBattery {
                        name: self.name.clone(),
                        percent,
                        threshold,
                    });
                }
            }
        }
        (
            GamepadInfo {
                name: self.name.clone(),
                family,
                bindings,
                battery: self.battery,
            },
            event,
        )
    }

    pub fn set_bindings(&mut self, keys: &GamepadBindings) {
        self.bindings = resolve_bindings(keys);
    }

    /// Mapeado común para mandos XInput/DualShock/DualSense.
    pub fn poll(&mut self) -> (Vec<Nav>, Vec<GamepadEvent>) {
        let mut navs = Vec::new();
        let mut events = Vec::new();
        while let Some(event) = self.gilrs.next_event() {
            match event.event {
                EventType::ButtonPressed(button, _) => {
                    if let Some(nav) = map_button(button, &self.bindings) {
                        if is_direction(nav) {
                            self.held_buttons.retain(|held| *held != nav);
                            self.held_buttons.push(nav);
                            self.last_repeat = Instant::now();
                        }
                        navs.push(nav);
                    }
                }
                EventType::ButtonReleased(button, _) => {
                    if let Some(nav) = map_button(button, &self.bindings) {
                        if is_direction(nav) {
                            self.held_buttons.retain(|held| *held != nav);
                        }
                    }
                }
                EventType::AxisChanged(axis, value, _) => {
                    self.handle_axis(axis, value, &mut navs);
                }
                EventType::Connected => {
                    let next_name = self
                        .gilrs
                        .connected_gamepad(event.id)
                        .map(|pad| pad.name().to_string())
                        .unwrap_or_default();
                    self.refresh_identity();
                    if self.pad_id == Some(event.id) && !next_name.is_empty() {
                        events.push(GamepadEvent::Connected { name: next_name });
                    }
                }
                EventType::Disconnected => {
                    let previous = (self.pad_id == Some(event.id)).then(|| self.name.clone());
                    self.refresh_identity();
                    if let Some(name) = previous.filter(|name| !name.is_empty()) {
                        events.push(GamepadEvent::Disconnected { name });
                        if !self.name.is_empty() {
                            events.push(GamepadEvent::Connected {
                                name: self.name.clone(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        self.repeat(&mut navs);
        (navs, events)
    }

    fn handle_axis(&mut self, axis: Axis, value: f32, navs: &mut Vec<Nav>) {
        let (positive, negative, state) = match axis {
            Axis::LeftStickX => (Nav::Right, Nav::Left, &mut self.stick_x),
            Axis::LeftStickY => (Nav::Up, Nav::Down, &mut self.stick_y),
            _ => return,
        };
        let nav = if value > PRESS {
            Some(positive)
        } else if value < -PRESS {
            Some(negative)
        } else {
            None
        };
        match nav {
            Some(nav) if !*state => {
                *state = true;
                self.held = Some(nav);
                self.last_repeat = Instant::now();
                navs.push(nav);
            }
            None if value.abs() < RELEASE => *state = false,
            _ => {}
        }
    }

    fn repeat(&mut self, navs: &mut Vec<Nav>) {
        let stick = if self.stick_x || self.stick_y {
            self.held
        } else {
            self.held = None;
            None
        };
        let Some(nav) = stick.or_else(|| self.held_buttons.last().copied()) else { return };
        if self.last_repeat.elapsed() < REPEAT {
            return;
        }
        navs.push(nav);
        self.last_repeat = Instant::now();
    }
}

pub fn effective_bindings(custom: &GamepadBindings, family: ControllerFamily) -> GamepadBindings {
    let defaults = default_bindings(family);
    GamepadBindings {
        confirm: pick_binding(&custom.confirm, &defaults.confirm),
        back: pick_binding(&custom.back, &defaults.back),
        menu: pick_binding(&custom.menu, &defaults.menu),
        context: pick_binding(&custom.context, &defaults.context),
        previous_section: pick_binding(&custom.previous_section, &defaults.previous_section),
        next_section: pick_binding(&custom.next_section, &defaults.next_section),
    }
}

fn pick_binding(custom: &str, default: &str) -> String {
    if custom == "none" || button_from_key(custom).is_some() {
        custom.to_string()
    } else {
        default.to_string()
    }
}

fn default_bindings(family: ControllerFamily) -> GamepadBindings {
    let (confirm, back) = match family {
        ControllerFamily::Nintendo => ("east", "south"),
        _ => ("south", "east"),
    };
    GamepadBindings {
        confirm: confirm.to_string(),
        back: back.to_string(),
        menu: "start".to_string(),
        context: "north".to_string(),
        previous_section: "left_trigger".to_string(),
        next_section: "right_trigger".to_string(),
    }
}

fn resolve_bindings(keys: &GamepadBindings) -> Bindings {
    Bindings {
        confirm: button_from_key(&keys.confirm),
        back: button_from_key(&keys.back),
        menu: button_from_key(&keys.menu),
        context: button_from_key(&keys.context),
        previous_section: button_from_key(&keys.previous_section),
        next_section: button_from_key(&keys.next_section),
    }
}

fn button_from_key(key: &str) -> Option<Button> {
    match key {
        "south" => Some(Button::South),
        "east" => Some(Button::East),
        "north" => Some(Button::North),
        "west" => Some(Button::West),
        "start" => Some(Button::Start),
        "select" => Some(Button::Select),
        "mode" => Some(Button::Mode),
        "left_trigger" => Some(Button::LeftTrigger),
        "left_trigger2" => Some(Button::LeftTrigger2),
        "right_trigger" => Some(Button::RightTrigger),
        "right_trigger2" => Some(Button::RightTrigger2),
        "left_thumb" => Some(Button::LeftThumb),
        "right_thumb" => Some(Button::RightThumb),
        _ => None,
    }
}

fn battery_from_power(power: PowerInfo) -> GamepadBattery {
    match power {
        PowerInfo::Unknown => GamepadBattery::default(),
        PowerInfo::Wired => GamepadBattery {
            state: BatteryState::Wired,
            percent: None,
        },
        PowerInfo::Discharging(level) => GamepadBattery {
            state: BatteryState::Discharging,
            percent: Some(level.min(100)),
        },
        PowerInfo::Charging(level) => GamepadBattery {
            state: BatteryState::Charging,
            percent: Some(level.min(100)),
        },
        PowerInfo::Charged => GamepadBattery {
            state: BatteryState::Charged,
            percent: Some(100),
        },
    }
}

fn is_direction(nav: Nav) -> bool {
    matches!(nav, Nav::Up | Nav::Down | Nav::Left | Nav::Right)
}

fn map_button(button: Button, bindings: &Bindings) -> Option<Nav> {
    match button {
        Button::DPadUp => Some(Nav::Up),
        Button::DPadDown => Some(Nav::Down),
        Button::DPadLeft => Some(Nav::Left),
        Button::DPadRight => Some(Nav::Right),
        _ if Some(button) == bindings.confirm => Some(Nav::Confirm),
        _ if Some(button) == bindings.back => Some(Nav::Back),
        _ if Some(button) == bindings.menu => Some(Nav::Menu),
        _ if Some(button) == bindings.context => Some(Nav::Context),
        _ if Some(button) == bindings.previous_section => Some(Nav::PreviousSection),
        _ if Some(button) == bindings.next_section => Some(Nav::NextSection),
        // Acciones extra del teclado virtual. Si el usuario las reasigna,
        // los bindings anteriores tienen prioridad.
        Button::West => Some(Nav::Delete),
        Button::LeftTrigger2 => Some(Nav::Shift),
        // R2 acompaña a R1 al cambiar de sección.
        Button::RightTrigger2 => Some(Nav::NextSection),
        // Home/Guide queda para el sistema salvo que el usuario lo reasigne.
        Button::Mode => Some(Nav::Home),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nintendo_swaps_face_defaults() {
        let bindings = effective_bindings(&GamepadBindings::default(), ControllerFamily::Nintendo);
        assert_eq!(bindings.confirm, "east");
        assert_eq!(bindings.back, "south");
        assert_eq!(bindings.context, "north");
    }

    #[test]
    fn custom_bindings_override_defaults() {
        let custom = GamepadBindings {
            confirm: "north".into(),
            back: "none".into(),
            ..GamepadBindings::default()
        };
        let bindings = effective_bindings(&custom, ControllerFamily::Xbox);
        assert_eq!(bindings.confirm, "north");
        assert_eq!(bindings.back, "none");
        assert_eq!(bindings.menu, "start");
    }

    #[test]
    fn north_opens_context_menu_by_default() {
        let keys = effective_bindings(&GamepadBindings::default(), ControllerFamily::Xbox);
        let bindings = resolve_bindings(&keys);
        assert_eq!(map_button(Button::North, &bindings), Some(Nav::Context));
    }

    #[test]
    fn rear_buttons_map_keyboard_actions() {
        let bindings = resolve_bindings(&effective_bindings(&GamepadBindings::default(), ControllerFamily::Xbox));
        assert_eq!(map_button(Button::West, &bindings), Some(Nav::Delete));
        assert_eq!(map_button(Button::LeftTrigger2, &bindings), Some(Nav::Shift));
        assert_eq!(map_button(Button::RightTrigger2, &bindings), Some(Nav::NextSection));
    }

    #[test]
    fn unbound_mode_button_maps_to_home() {
        let bindings = resolve_bindings(&effective_bindings(&GamepadBindings::default(), ControllerFamily::Xbox));
        assert_eq!(map_button(Button::Mode, &bindings), Some(Nav::Home));
    }

    #[test]
    fn maps_power_info_to_battery() {
        assert_eq!(battery_from_power(PowerInfo::Unknown), GamepadBattery::default());
        assert_eq!(
            battery_from_power(PowerInfo::Wired),
            GamepadBattery { state: BatteryState::Wired, percent: None }
        );
        assert_eq!(
            battery_from_power(PowerInfo::Discharging(85)),
            GamepadBattery { state: BatteryState::Discharging, percent: Some(85) }
        );
        assert_eq!(
            battery_from_power(PowerInfo::Charging(150)),
            GamepadBattery { state: BatteryState::Charging, percent: Some(100) }
        );
        assert_eq!(
            battery_from_power(PowerInfo::Charged),
            GamepadBattery { state: BatteryState::Charged, percent: Some(100) }
        );
    }

    #[test]
    fn invalid_binding_falls_back_to_default() {
        let custom = GamepadBindings {
            confirm: "not-a-button".into(),
            ..GamepadBindings::default()
        };
        let bindings = effective_bindings(&custom, ControllerFamily::Playstation);
        assert_eq!(bindings.confirm, "south");
    }

    fn battery(state: BatteryState, percent: Option<u8>) -> GamepadBattery {
        GamepadBattery { state, percent }
    }

    #[test]
    fn avisa_una_vez_por_cada_umbral_de_bateria() {
        let mut alerts = BatteryAlerts::default();
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(80))),
            None
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(20))),
            Some((20, 20))
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(19))),
            None
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(15))),
            Some((15, 15))
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(14))),
            None
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(5))),
            Some((5, 5))
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(4))),
            None
        );
    }

    #[test]
    fn bateria_baja_salta_umbrales_y_se_rearma() {
        let mut alerts = BatteryAlerts::default();
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(18))),
            Some((20, 18))
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(12))),
            Some((15, 12))
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(9))),
            None
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Charging, Some(30))),
            None
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Discharging, Some(18))),
            Some((20, 18))
        );
        assert_eq!(
            alerts.observe(battery(BatteryState::Wired, None)),
            None
        );
    }
}
