//! The keyboard and the mouse as the title's controller: which key or mouse
//! button presses which pad control, and how mouse movement becomes the
//! right stick. Read from a TOML file the player edits ([`file`], written
//! with [`DEFAULT_FILE`] when there is none); a saved change is read again
//! while the title runs ([`Watch`]).

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

/// What a new controls file holds: the stock key table (the layer's keys
/// before this file existed), the mouse on the right stick and triggers,
/// and every name a key can have. [`Bindings::default`] is this file.
pub const DEFAULT_FILE: &str = r#"# Foxhound controls: what the keyboard and the mouse do in the game.
#
# The game only knows an Xbox controller, so every key and mouse button here
# presses a controller button or moves a stick, and the game's hints show
# controller buttons. A real controller works beside all of this.
#
# Saved changes apply at once, also while the game runs. A mistake in the file
# is named in the game's log, and the controls from before stay. Delete this
# file to get the defaults back: it is written again at the next start.

[mouse]
# Moving the mouse moves the right stick (looking around). false: it does not,
# and the cursor is left alone.
look = true
# How far the stick goes for a given speed of the mouse: higher turns faster.
sensitivity = 1.0
# Up and down against left and right (0.5: half as fast).
vertical = 1.0
invert_y = false
# The game ignores the first stretch of the stick (its dead zone). The mouse
# starts past it, so that slow movements still turn. Raise this if slow
# movements do nothing; lower it if the view creeps or starts with a jerk.
# 0 to 0.9.
deadzone = 0.2
# Above 1, slow movements turn more against fast ones (2 undoes a game that
# squares its stick). 0.2 to 5.
curve = 1.0
# How many milliseconds of mouse movement make one stick position. The game
# reads its controller about 30 times a second: much under 35 loses movement,
# more is smoother but answers later. 1 to 500.
smoothing_ms = 40
# How long one notch of the wheel holds what it is bound to, in milliseconds.
wheel_hold_ms = 60
# Lets the cursor go (the mouse then does nothing in the game) and catches it
# again. It is let go by itself while another window is in front (F1 too).
# "" for no key.
toggle = "F4"

[keyboard]
# How far the left stick goes while "walk" (below) is held: walking, not running.
walk_amount = 0.5

# Each control takes one key or a list:  a = "Enter"  or  a = ["Enter", "Space"]
# A control left out keeps its default; [] gives it no key. One key may be in
# several controls.
[controls]
left_stick_up = "W"
left_stick_down = "S"
left_stick_left = "A"
left_stick_right = "D"
# Held with the keys above: the left stick goes only walk_amount far.
walk = []

right_stick_up = "I"
right_stick_down = "K"
right_stick_left = "J"
right_stick_right = "L"

a = ["Enter", "Space"]
b = "Backspace"
x = "X"
y = "Y"
left_bumper = "Q"
right_bumper = "E"
left_trigger = ["Z", "MouseRight"]
right_trigger = ["C", "MouseLeft"]
left_stick_click = "F"
right_stick_click = ["H", "MouseMiddle"]
dpad_up = "Up"
dpad_down = "Down"
dpad_left = "Left"
dpad_right = "Right"
menu = "Esc"
view = "Tab"

# Key names (any case):
#   A to Z, 0 to 9, F1 to F24
#   Space Enter Esc Tab Backspace CapsLock Insert Delete Home End PageUp PageDown
#   Up Down Left Right
#   Shift Ctrl Alt (either side), LeftShift RightShift LeftCtrl RightCtrl LeftAlt RightAlt
#   Numpad0 to Numpad9, NumpadAdd NumpadSubtract NumpadMultiply NumpadDivide NumpadDecimal
#   Minus Equals LeftBracket RightBracket Backslash Semicolon Quote Backquote Comma Period
#   Slash (by their place on a US keyboard)
#   MouseLeft MouseRight MouseMiddle Mouse4 Mouse5 WheelUp WheelDown
# Alt+Tab, Alt+Esc, Ctrl+Esc and the Windows key belong to Windows, not the game.
"#;

/// A key, a mouse button or a turn of the wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    /// A virtual key: a keyboard key, or a mouse button (below 0x08).
    Vk(u8),
    /// Either of two keys (a modifier, on either side).
    Either(u8, u8),
    WheelUp,
    WheelDown,
}

/// Named keys besides letters, digits, F1-F24 and Numpad0-9.
const NAMES: &[(&str, Key)] = &[
    ("Space", Key::Vk(0x20)),
    ("Enter", Key::Vk(0x0D)),
    ("Return", Key::Vk(0x0D)),
    ("Esc", Key::Vk(0x1B)),
    ("Escape", Key::Vk(0x1B)),
    ("Tab", Key::Vk(0x09)),
    ("Backspace", Key::Vk(0x08)),
    ("CapsLock", Key::Vk(0x14)),
    ("Insert", Key::Vk(0x2D)),
    ("Delete", Key::Vk(0x2E)),
    ("Home", Key::Vk(0x24)),
    ("End", Key::Vk(0x23)),
    ("PageUp", Key::Vk(0x21)),
    ("PageDown", Key::Vk(0x22)),
    ("Up", Key::Vk(0x26)),
    ("Down", Key::Vk(0x28)),
    ("Left", Key::Vk(0x25)),
    ("Right", Key::Vk(0x27)),
    ("Shift", Key::Either(0xA0, 0xA1)),
    ("Ctrl", Key::Either(0xA2, 0xA3)),
    ("Alt", Key::Either(0xA4, 0xA5)),
    ("LeftShift", Key::Vk(0xA0)),
    ("RightShift", Key::Vk(0xA1)),
    ("LeftCtrl", Key::Vk(0xA2)),
    ("RightCtrl", Key::Vk(0xA3)),
    ("LeftAlt", Key::Vk(0xA4)),
    ("RightAlt", Key::Vk(0xA5)),
    ("NumpadMultiply", Key::Vk(0x6A)),
    ("NumpadAdd", Key::Vk(0x6B)),
    ("NumpadSubtract", Key::Vk(0x6D)),
    ("NumpadDecimal", Key::Vk(0x6E)),
    ("NumpadDivide", Key::Vk(0x6F)),
    ("Semicolon", Key::Vk(0xBA)),
    ("Equals", Key::Vk(0xBB)),
    ("Comma", Key::Vk(0xBC)),
    ("Minus", Key::Vk(0xBD)),
    ("Period", Key::Vk(0xBE)),
    ("Slash", Key::Vk(0xBF)),
    ("Backquote", Key::Vk(0xC0)),
    ("LeftBracket", Key::Vk(0xDB)),
    ("Backslash", Key::Vk(0xDC)),
    ("RightBracket", Key::Vk(0xDD)),
    ("Quote", Key::Vk(0xDE)),
    ("MouseLeft", Key::Vk(0x01)),
    ("MouseRight", Key::Vk(0x02)),
    ("MouseMiddle", Key::Vk(0x04)),
    ("Mouse4", Key::Vk(0x05)),
    ("Mouse5", Key::Vk(0x06)),
    ("WheelUp", Key::WheelUp),
    ("WheelDown", Key::WheelDown),
];

const F1: u8 = 0x70;
const NUMPAD0: u8 = 0x60;

impl Key {
    /// The key a name in the file stands for (any case).
    fn named(name: &str) -> Option<Key> {
        let name = name.trim();
        if let [c] = name.as_bytes()
            && c.is_ascii_alphanumeric()
        {
            return Some(Key::Vk(c.to_ascii_uppercase()));
        }
        let lower = name.to_ascii_lowercase();
        if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
            && (1..=24).contains(&n)
        {
            return Some(Key::Vk(F1 + n - 1));
        }
        if let Some(n) = lower
            .strip_prefix("numpad")
            .and_then(|n| n.parse::<u8>().ok())
            && n <= 9
        {
            return Some(Key::Vk(NUMPAD0 + n));
        }
        NAMES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|&(_, key)| key)
    }

    /// A key of the keyboard (not of the mouse).
    fn on_keyboard(self) -> bool {
        match self {
            Key::Vk(vk) => vk >= 0x08,
            Key::Either(..) => true,
            Key::WheelUp | Key::WheelDown => false,
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((name, _)) = NAMES.iter().find(|(_, k)| k == self) {
            return f.write_str(name);
        }
        match *self {
            // (Lower-case letters' codes are the numpad's.)
            Key::Vk(vk) if vk.is_ascii_uppercase() || vk.is_ascii_digit() => {
                write!(f, "{}", vk as char)
            }
            Key::Vk(vk) if (F1..F1 + 24).contains(&vk) => write!(f, "F{}", vk - F1 + 1),
            Key::Vk(vk) if (NUMPAD0..NUMPAD0 + 10).contains(&vk) => {
                write!(f, "Numpad{}", vk - NUMPAD0)
            }
            other => write!(f, "{other:?}"),
        }
    }
}

/// What a key can do on the pad.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Control {
    Button(u32),
    LeftTrigger,
    RightTrigger,
    /// A stick pushed one way: `x`, `y` are -1, 0 or 1 (up positive).
    Stick {
        right: bool,
        x: i8,
        y: i8,
    },
    /// The left stick held to `walk_amount`.
    Walk,
}

/// The controls by their names in the file, in the order a summary lists them.
const CONTROLS: [(&str, Control); 25] = [
    (
        "left_stick_up",
        Control::Stick {
            right: false,
            x: 0,
            y: 1,
        },
    ),
    (
        "left_stick_down",
        Control::Stick {
            right: false,
            x: 0,
            y: -1,
        },
    ),
    (
        "left_stick_left",
        Control::Stick {
            right: false,
            x: -1,
            y: 0,
        },
    ),
    (
        "left_stick_right",
        Control::Stick {
            right: false,
            x: 1,
            y: 0,
        },
    ),
    ("walk", Control::Walk),
    (
        "right_stick_up",
        Control::Stick {
            right: true,
            x: 0,
            y: 1,
        },
    ),
    (
        "right_stick_down",
        Control::Stick {
            right: true,
            x: 0,
            y: -1,
        },
    ),
    (
        "right_stick_left",
        Control::Stick {
            right: true,
            x: -1,
            y: 0,
        },
    ),
    (
        "right_stick_right",
        Control::Stick {
            right: true,
            x: 1,
            y: 0,
        },
    ),
    ("a", Control::Button(A)),
    ("b", Control::Button(B)),
    ("x", Control::Button(X)),
    ("y", Control::Button(Y)),
    ("left_bumper", Control::Button(LEFT_SHOULDER)),
    ("right_bumper", Control::Button(RIGHT_SHOULDER)),
    ("left_trigger", Control::LeftTrigger),
    ("right_trigger", Control::RightTrigger),
    ("left_stick_click", Control::Button(LEFT_STICK)),
    ("right_stick_click", Control::Button(RIGHT_STICK)),
    ("dpad_up", Control::Button(UP)),
    ("dpad_down", Control::Button(DOWN)),
    ("dpad_left", Control::Button(LEFT)),
    ("dpad_right", Control::Button(RIGHT)),
    ("menu", Control::Button(MENU)),
    ("view", Control::Button(VIEW)),
];

/// How the mouse looks around (the `[mouse]` table).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mouse {
    pub look: bool,
    pub sensitivity: f32,
    pub vertical: f32,
    pub invert_y: bool,
    pub deadzone: f32,
    pub curve: f32,
    pub smoothing_ms: f32,
    pub wheel_hold_ms: f32,
    pub toggle: Option<Key>,
}

impl Default for Mouse {
    /// As [`DEFAULT_FILE`] says (a test holds them together).
    fn default() -> Mouse {
        Mouse {
            look: true,
            sensitivity: 1.0,
            vertical: 1.0,
            invert_y: false,
            deadzone: 0.2,
            curve: 1.0,
            smoothing_ms: 40.0,
            wheel_hold_ms: 60.0,
            toggle: Some(Key::Vk(F1 + 3)),
        }
    }
}

/// The whole file, checked.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bindings {
    pub mouse: Mouse,
    pub walk_amount: f32,
    /// Each control (in [`CONTROLS`] order) and its keys.
    controls: Vec<(Control, Vec<Key>)>,
}

static DEFAULTS: LazyLock<Bindings> = LazyLock::new(|| {
    let none = Bindings {
        mouse: Mouse::default(),
        walk_amount: 0.5,
        controls: CONTROLS.iter().map(|&(_, c)| (c, Vec::new())).collect(),
    };
    parse_over(DEFAULT_FILE, &none).expect("the default controls file reads")
});

impl Default for Bindings {
    fn default() -> Bindings {
        DEFAULTS.clone()
    }
}

/// The file's form, before it is checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Form {
    #[serde(default)]
    mouse: MouseForm,
    #[serde(default)]
    keyboard: KeyboardForm,
    #[serde(default)]
    controls: BTreeMap<String, Keys>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct MouseForm {
    look: Option<bool>,
    sensitivity: Option<f32>,
    vertical: Option<f32>,
    invert_y: Option<bool>,
    deadzone: Option<f32>,
    curve: Option<f32>,
    smoothing_ms: Option<f32>,
    wheel_hold_ms: Option<f32>,
    toggle: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyboardForm {
    walk_amount: Option<f32>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Keys {
    One(String),
    Many(Vec<String>),
}

/// A number of the file, kept to `low..=high`.
fn number(
    name: &str,
    value: Option<f32>,
    otherwise: f32,
    low: f32,
    high: f32,
) -> Result<f32, String> {
    match value {
        None => Ok(otherwise),
        Some(v) if v.is_finite() && (low..=high).contains(&v) => Ok(v),
        Some(v) => Err(format!("{name} = {v}: it must be from {low} to {high}")),
    }
}

/// Reads a controls file; what it leaves out is as the defaults have it.
pub(super) fn parse(text: &str) -> Result<Bindings, String> {
    parse_over(text, &DEFAULTS)
}

fn parse_over(text: &str, base: &Bindings) -> Result<Bindings, String> {
    let form: Form = toml::from_str(text).map_err(|e| e.to_string().trim_end().to_owned())?;
    let (m, d) = (&form.mouse, &base.mouse);
    let toggle = match &m.toggle {
        None => d.toggle,
        Some(name) if name.trim().is_empty() => None,
        Some(name) => match Key::named(name) {
            Some(key) if key.on_keyboard() => Some(key),
            Some(_) => {
                return Err(format!(
                    "mouse.toggle = \"{name}\": it must be a key of the keyboard"
                ));
            }
            None => {
                return Err(format!(
                    "mouse.toggle = \"{name}\": no key has that name (the names are at the end of the default file)"
                ));
            }
        },
    };
    let mouse = Mouse {
        look: m.look.unwrap_or(d.look),
        sensitivity: number(
            "mouse.sensitivity",
            m.sensitivity,
            d.sensitivity,
            0.01,
            100.0,
        )?,
        vertical: number("mouse.vertical", m.vertical, d.vertical, 0.01, 100.0)?,
        invert_y: m.invert_y.unwrap_or(d.invert_y),
        deadzone: number("mouse.deadzone", m.deadzone, d.deadzone, 0.0, 0.9)?,
        curve: number("mouse.curve", m.curve, d.curve, 0.2, 5.0)?,
        smoothing_ms: number(
            "mouse.smoothing_ms",
            m.smoothing_ms,
            d.smoothing_ms,
            1.0,
            500.0,
        )?,
        wheel_hold_ms: number(
            "mouse.wheel_hold_ms",
            m.wheel_hold_ms,
            d.wheel_hold_ms,
            10.0,
            1000.0,
        )?,
        toggle,
    };
    let walk_amount = number(
        "keyboard.walk_amount",
        form.keyboard.walk_amount,
        base.walk_amount,
        0.05,
        1.0,
    )?;
    let mut controls = base.controls.clone();
    for (name, keys) in &form.controls {
        let Some(at) = CONTROLS.iter().position(|(n, _)| n == name) else {
            let all: Vec<&str> = CONTROLS.iter().map(|(n, _)| *n).collect();
            return Err(format!(
                "controls.{name}: there is no such control; the controls are {}",
                all.join(", ")
            ));
        };
        let names = match keys {
            Keys::One(name) => std::slice::from_ref(name),
            Keys::Many(names) => names.as_slice(),
        };
        controls[at].1 = names
            .iter()
            .map(|key| {
                Key::named(key).ok_or_else(|| {
                    format!("controls.{name}: \"{key}\" is no key name (the names are at the end of the default file)")
                })
            })
            .collect::<Result<_, _>>()?;
    }
    Ok(Bindings {
        mouse,
        walk_amount,
        controls,
    })
}

impl Bindings {
    /// One line per control with keys, then the mouse: what `victory input` prints.
    pub(super) fn summary(&self) -> String {
        let mut lines = Vec::new();
        let m = &self.mouse;
        lines.push(if m.look {
            format!(
                "mouse look: on, sensitivity {}, vertical {}, {}, dead zone {}, curve {}, smoothing {} ms",
                m.sensitivity,
                m.vertical,
                if m.invert_y { "inverted" } else { "not inverted" },
                m.deadzone,
                m.curve,
                m.smoothing_ms
            )
        } else {
            "mouse look: off".to_owned()
        });
        lines.push(format!(
            "toggle key: {}",
            m.toggle.map_or("none".to_owned(), |k| k.to_string())
        ));
        for ((name, _), (_, keys)) in CONTROLS.iter().zip(&self.controls) {
            if !keys.is_empty() {
                let keys: Vec<String> = keys.iter().map(Key::to_string).collect();
                lines.push(format!("{name:<18} {}", keys.join(", ")));
            }
        }
        lines.join("\n")
    }
}

/// What the mouse did since the last poll.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct MouseInput {
    /// The title's window is in front: the mouse is the title's. Without
    /// it the rest is empty.
    pub front: bool,
    /// Movement in the mouse's own counts (right and down positive).
    pub dx: i32,
    pub dy: i32,
    /// Whole notches of the wheel, up positive.
    pub wheel: i32,
    /// Mouse buttons held, as virtual keys (1, 2, 4, 5, 6).
    pub buttons: Vec<u8>,
}

/// The stick's travel for a mouse speed of one count a millisecond, at
/// sensitivity 1: full at 10 counts a millisecond (about 30 cm a second at
/// 800 dpi).
const STICK_PER_SPEED: f32 = 0.1;

/// Mouse movement to the right stick. The stick sets how fast the view
/// turns, so it follows the mouse's speed: the movement of the last
/// `smoothing_ms`, spread over that time, so that each of the title's reads
/// (30 a second) sees what moved since the one before.
#[derive(Debug, Default)]
struct Look {
    /// Movement by when it was polled (microseconds).
    moves: VecDeque<(u64, i32, i32)>,
}

impl Look {
    fn stick(&mut self, now: u64, dx: i32, dy: i32, m: &Mouse) -> (f32, f32) {
        let window = (m.smoothing_ms * 1000.0) as u64;
        if dx != 0 || dy != 0 {
            if self.moves.len() == 4096 {
                self.moves.pop_front();
            }
            self.moves.push_back((now, dx, dy));
        }
        while self
            .moves
            .front()
            .is_some_and(|&(at, ..)| at + window <= now)
        {
            self.moves.pop_front();
        }
        let (sx, sy) = self
            .moves
            .iter()
            .fold((0_i64, 0_i64), |(x, y), &(_, dx, dy)| {
                (x + i64::from(dx), y + i64::from(dy))
            });
        // Counts a millisecond.
        let vx = sx as f32 / m.smoothing_ms;
        let vy = sy as f32 / m.smoothing_ms * m.vertical;
        let speed = vx.hypot(vy);
        if speed <= 0.0 {
            return (0.0, 0.0);
        }
        let push = (speed * m.sensitivity * STICK_PER_SPEED)
            .min(1.0)
            .powf(1.0 / m.curve);
        let out = (m.deadzone + (1.0 - m.deadzone) * push).min(1.0);
        // Mouse down is stick down unless inverted (the stick's up is positive).
        let up = if m.invert_y { 1.0 } else { -1.0 };
        (vx / speed * out, vy / speed * out * up)
    }
}

/// Wheel notches as presses of what `WheelUp` and `WheelDown` are bound to:
/// each held for `wheel_hold_ms`, then as long released, so that the title
/// sees every one; a few at most wait.
#[derive(Debug, Default)]
struct Wheel {
    waiting: i32,
    /// Which way is pressed and until when.
    down: Option<(i32, u64)>,
    released_until: u64,
}

impl Wheel {
    fn update(&mut self, notches: i32, now: u64, hold: u64) {
        self.waiting = (self.waiting + notches).clamp(-3, 3);
        if let Some((_, until)) = self.down
            && now >= until
        {
            self.down = None;
            self.released_until = now + hold;
        }
        if self.down.is_none() && now >= self.released_until && self.waiting != 0 {
            let way = self.waiting.signum();
            self.waiting -= way;
            self.down = Some((way, now + hold));
        }
    }

    fn held(&self, way: i32) -> bool {
        self.down.is_some_and(|(w, _)| w == way)
    }
}

/// The stick pushed further of two.
pub(super) fn further(a: f32, b: f32) -> f32 {
    if b.abs() > a.abs() { b } else { a }
}

/// The bindings and what the keyboard-and-mouse pad remembers between polls.
#[derive(Debug)]
pub(super) struct Controls {
    bindings: Bindings,
    look: Look,
    wheel: Wheel,
    /// The mouse is let go (toggle key): no looking, no buttons.
    free: bool,
    toggle_was_down: bool,
    /// The mouse was the title's at the last poll.
    was_active: bool,
    /// Buttons held when the mouse became the title's (the click that
    /// brought its window to the front): they count once let go.
    ignored: Vec<u8>,
}

impl Controls {
    pub(super) fn new(bindings: Bindings) -> Controls {
        Controls {
            bindings,
            look: Look::default(),
            wheel: Wheel::default(),
            free: false,
            toggle_was_down: false,
            was_active: false,
            ignored: Vec::new(),
        }
    }

    /// New bindings, from a changed file.
    pub(super) fn set(&mut self, bindings: Bindings) {
        self.bindings = bindings;
        self.look = Look::default();
    }

    /// Whether the cursor is to be caught (hidden and held in the title's
    /// window) while that window is in front.
    pub(super) fn capture(&self) -> bool {
        self.bindings.mouse.look && !self.free
    }

    /// The pad the keyboard and the mouse make now (`now` in microseconds).
    pub(super) fn pad(&mut self, keys: &[KeyState], mouse: &MouseInput, now: u64) -> PadState {
        let down = |vk: u8| keys.iter().any(|k| k.virtual_key == vk);
        let toggle = self.bindings.mouse.toggle.is_some_and(|k| match k {
            Key::Vk(vk) => down(vk),
            Key::Either(a, b) => down(a) || down(b),
            Key::WheelUp | Key::WheelDown => false,
        });
        if toggle && !self.toggle_was_down {
            self.free = !self.free;
            tracing::info!(
                "mouse {} (toggle key)",
                if self.free { "let go" } else { "caught" }
            );
        }
        self.toggle_was_down = toggle;

        let active = mouse.front && !self.free;
        if active && !self.was_active {
            self.ignored = mouse.buttons.clone();
        }
        self.ignored.retain(|b| mouse.buttons.contains(b));
        self.was_active = active;
        let buttons: Vec<u8> = if active {
            mouse
                .buttons
                .iter()
                .copied()
                .filter(|b| !self.ignored.contains(b))
                .collect()
        } else {
            Vec::new()
        };
        if active {
            let hold = (self.bindings.mouse.wheel_hold_ms * 1000.0) as u64;
            self.wheel.update(mouse.wheel, now, hold);
        } else {
            self.wheel = Wheel::default();
        }

        let held = |key: &Key| match *key {
            Key::Vk(vk) if vk < 0x08 => buttons.contains(&vk),
            Key::Vk(vk) => down(vk),
            Key::Either(a, b) => down(a) || down(b),
            Key::WheelUp => self.wheel.held(1),
            Key::WheelDown => self.wheel.held(-1),
        };
        let mut pad = PadState::default();
        let mut walk = false;
        for (control, keys) in &self.bindings.controls {
            if !keys.iter().any(&held) {
                continue;
            }
            match *control {
                Control::Button(bit) => pad.buttons |= bit,
                Control::LeftTrigger => pad.left_trigger = 1.0,
                Control::RightTrigger => pad.right_trigger = 1.0,
                Control::Stick { right: false, x, y } => {
                    pad.left_x += f32::from(x);
                    pad.left_y += f32::from(y);
                }
                Control::Stick { right: true, x, y } => {
                    pad.right_x += f32::from(x);
                    pad.right_y += f32::from(y);
                }
                Control::Walk => walk = true,
            }
        }
        for axis in [
            &mut pad.left_x,
            &mut pad.left_y,
            &mut pad.right_x,
            &mut pad.right_y,
        ] {
            *axis = axis.clamp(-1.0, 1.0);
        }
        if walk {
            pad.left_x *= self.bindings.walk_amount;
            pad.left_y *= self.bindings.walk_amount;
        }
        if active && self.bindings.mouse.look {
            let (x, y) = self
                .look
                .stick(now, mouse.dx, mouse.dy, &self.bindings.mouse);
            pad.right_x = further(pad.right_x, x);
            pad.right_y = further(pad.right_y, y);
        } else {
            self.look = Look::default();
        }
        pad
    }
}

/// The controls file: `VICTORY_INPUT`, else `%LOCALAPPDATA%\foxhound\input.toml`
/// (beside the launcher's settings); `None` without either.
pub fn file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("VICTORY_INPUT")
        && !path.is_empty()
    {
        return Some(PathBuf::from(path));
    }
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("foxhound").join("input.toml"))
}

/// Writes [`DEFAULT_FILE`] to `path` if nothing is there; true if it did.
pub fn ensure_file(path: &Path) -> std::io::Result<bool> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut f) => {
            // Line ends as Notepad writes them.
            f.write_all(DEFAULT_FILE.replace('\n', "\r\n").as_bytes())?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// Reads and checks the file at `path`: its summary, or what is wrong.
pub fn check(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map(|b| b.summary())
}

/// The controls file, looked at once a second for a saved change.
pub(super) struct Watch {
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
    next: Instant,
}

impl Watch {
    fn stamp(&self) -> Option<(SystemTime, u64)> {
        let meta = std::fs::metadata(&self.path).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    /// The file's bindings if it changed since it was last read and reads
    /// well (a mistake is logged and changes nothing).
    pub(super) fn changed(&mut self) -> Option<Bindings> {
        let now = Instant::now();
        if now < self.next {
            return None;
        }
        self.next = now + Duration::from_secs(1);
        let stamp = self.stamp();
        if stamp.is_none() || stamp == self.stamp {
            return None;
        }
        self.stamp = stamp;
        let bindings = self.read()?;
        tracing::info!(file = %self.path.display(), "controls read again (the file changed)");
        Some(bindings)
    }

    fn read(&self) -> Option<Bindings> {
        let text = std::fs::read_to_string(&self.path)
            .inspect_err(|e| tracing::warn!(file = %self.path.display(), error = %e, "controls file not read"))
            .ok()?;
        parse(&text)
            .inspect_err(|e| {
                tracing::warn!(file = %self.path.display(), "controls file has a mistake, the controls from before stay: {e}")
            })
            .ok()
    }
}

/// The bindings at start: the file's (written with the defaults if there is
/// none), and its watch.
pub(super) fn load() -> (Bindings, Option<Watch>) {
    let Some(path) = file() else {
        tracing::info!(
            "no controls file (neither VICTORY_INPUT nor LOCALAPPDATA): default controls"
        );
        return (Bindings::default(), None);
    };
    match ensure_file(&path) {
        Ok(true) => tracing::info!(file = %path.display(), "default controls file written"),
        Ok(false) => {}
        Err(e) => tracing::warn!(file = %path.display(), error = %e, "controls file not written"),
    }
    let mut watch = Watch {
        path,
        stamp: None,
        next: Instant::now() + Duration::from_secs(1),
    };
    watch.stamp = watch.stamp();
    let bindings = watch.read().unwrap_or_default();
    let m = &bindings.mouse;
    tracing::info!(
        file = %watch.path.display(),
        look = m.look,
        sensitivity = m.sensitivity,
        toggle = %m.toggle.map_or("none".to_owned(), |k| k.to_string()),
        "controls"
    );
    (bindings, Some(watch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(vks: &[u8]) -> Vec<KeyState> {
        vks.iter()
            .map(|&vk| KeyState {
                virtual_key: vk,
                ..Default::default()
            })
            .collect()
    }

    fn front() -> MouseInput {
        MouseInput {
            front: true,
            ..Default::default()
        }
    }

    #[test]
    fn the_default_file_reads_and_sets_everything() {
        let b = Bindings::default();
        assert_eq!(
            b.mouse,
            Mouse::default(),
            "Mouse::default and DEFAULT_FILE differ"
        );
        assert_eq!(b.walk_amount, 0.5);
        let table: toml::Table = toml::from_str(DEFAULT_FILE).unwrap();
        let listed = table.get("controls").and_then(|c| c.as_table()).unwrap();
        for (name, _) in CONTROLS {
            assert!(
                listed.contains_key(name),
                "{name} is not in the default file"
            );
        }
        // Every name the file's list gives is a key.
        let names = DEFAULT_FILE.split("# Key names").nth(1).unwrap();
        for word in [
            "Space",
            "PageDown",
            "LeftAlt",
            "NumpadDecimal",
            "Backquote",
            "Mouse5",
            "WheelDown",
        ] {
            assert!(names.contains(word) && Key::named(word).is_some(), "{word}");
        }
    }

    #[test]
    fn key_names_read_in_any_case() {
        assert_eq!(Key::named("w"), Some(Key::Vk(b'W')));
        assert_eq!(Key::named("7"), Some(Key::Vk(b'7')));
        assert_eq!(Key::named("f4"), Some(Key::Vk(0x73)));
        assert_eq!(Key::named("F24"), Some(Key::Vk(0x87)));
        assert_eq!(Key::named("numpad3"), Some(Key::Vk(0x63)));
        assert_eq!(Key::named(" mouseLEFT "), Some(Key::Vk(0x01)));
        assert_eq!(Key::named("shift"), Some(Key::Either(0xA0, 0xA1)));
        assert_eq!(Key::named("wheelup"), Some(Key::WheelUp));
        for bad in ["", "F0", "F25", "Numpad10", "Shft", "WW"] {
            assert_eq!(Key::named(bad), None, "{bad}");
        }
        for name in [
            "W",
            "F4",
            "Numpad3",
            "LeftCtrl",
            "MouseMiddle",
            "WheelUp",
            "Space",
        ] {
            assert_eq!(Key::named(name).unwrap().to_string(), name);
        }
    }

    #[test]
    fn a_file_changes_only_what_it_names() {
        let b = parse(
            "[mouse]\nsensitivity = 2\ninvert_y = true\n[controls]\na = \"Space\"\nwalk = [\"LeftShift\"]\nx = []\n",
        )
        .unwrap();
        assert_eq!(b.mouse.sensitivity, 2.0);
        assert!(b.mouse.invert_y);
        assert_eq!(b.mouse.deadzone, Mouse::default().deadzone);
        let mut c = Controls::new(b);
        let pad = c.pad(&keys(&[0x20, 0xA0, b'W', b'X', b'Y']), &front(), 0);
        assert_eq!(
            pad.buttons,
            A | Y,
            "Space is A, X has no key, Y keeps its own"
        );
        assert_eq!(pad.left_y, 0.5, "walking");
        // An empty file is the defaults.
        assert_eq!(parse("").unwrap(), Bindings::default());
    }

    #[test]
    fn mistakes_are_named() {
        let error = |text: &str| parse(text).unwrap_err();
        assert!(
            error("[controls]\njump = \"Space\"")
                .contains("controls.jump: there is no such control")
        );
        assert!(error("[controls]\na = \"Spacebar\"").contains("\"Spacebar\" is no key name"));
        assert!(
            error("[mouse]\nsensitivity = 0").contains("mouse.sensitivity = 0: it must be from")
        );
        assert!(error("[mouse]\ndeadzone = 1.5").contains("mouse.deadzone"));
        assert!(error("[mouse]\ntoggle = \"MouseLeft\"").contains("a key of the keyboard"));
        assert!(error("[mouse]\nspeed = 2").contains("speed"));
        assert!(error("[controls]\na = 3").contains("a"));
        assert!(error("[mouse\n").contains("line 1"));
        assert_eq!(parse("[mouse]\ntoggle = \"\"").unwrap().mouse.toggle, None);
    }

    #[test]
    fn the_stock_keys_and_the_mouse_buttons() {
        let mut c = Controls::new(Bindings::default());
        let mouse = MouseInput {
            front: true,
            buttons: vec![0x01, 0x02],
            ..Default::default()
        };
        // Buttons held as the mouse becomes the title's are left out until let go.
        let pad = c.pad(&keys(&[b'W', b'D', 0x0D, b'L']), &mouse, 0);
        assert_eq!((pad.left_x, pad.left_y, pad.right_x), (1.0, 1.0, 1.0));
        assert_eq!(
            (pad.buttons, pad.left_trigger, pad.right_trigger),
            (A, 0.0, 0.0)
        );
        let pad = c.pad(&[], &front(), 10_000);
        assert_eq!(pad, PadState::default());
        let pad = c.pad(&[], &mouse, 20_000);
        assert_eq!((pad.left_trigger, pad.right_trigger), (1.0, 1.0));
        // Opposite keys cancel; without the window in front the mouse is not the title's.
        let pad = c.pad(
            &keys(b"WS"),
            &MouseInput {
                front: false,
                ..mouse
            },
            30_000,
        );
        assert_eq!((pad.left_y, pad.right_trigger), (0.0, 0.0));
    }

    #[test]
    fn the_toggle_key_lets_the_mouse_go_and_catches_it() {
        let mut c = Controls::new(Bindings::default());
        let moved = MouseInput { dx: 50, ..front() };
        assert!(c.capture());
        assert_ne!(c.pad(&[], &moved, 0).right_x, 0.0);
        c.pad(&keys(&[0x73]), &front(), 10_000);
        assert!(!c.capture());
        // Held, it toggles once.
        c.pad(&keys(&[0x73]), &front(), 20_000);
        assert!(!c.capture());
        assert_eq!(c.pad(&[], &moved, 100_000).right_x, 0.0);
        c.pad(&keys(&[0x73]), &front(), 110_000);
        assert!(c.capture());
        assert!(!Controls::new(parse("[mouse]\nlook = false").unwrap()).capture());
    }

    #[test]
    fn mouse_speed_moves_the_right_stick() {
        let m = Mouse::default();
        let mut look = Look::default();
        assert_eq!(look.stick(0, 0, 0, &m), (0.0, 0.0));
        // 40 counts right in a 40 ms window: 1 count/ms, a tenth of the
        // stick, past the dead zone.
        let (x, y) = look.stick(0, 40, 0, &m);
        assert!((x - (0.2 + 0.8 * 0.1)).abs() < 1e-5 && y == 0.0, "{x} {y}");
        // Held for the window, then gone.
        assert_eq!(look.stick(39_000, 0, 0, &m), (x, 0.0));
        assert_eq!(look.stick(40_000, 0, 0, &m), (0.0, 0.0));
        // Down is stick down; fast is full stick; inverted is up.
        let (x, y) = look.stick(50_000, 0, 4000, &m);
        assert_eq!((x, y), (0.0, -1.0));
        let inverted = Mouse {
            invert_y: true,
            ..m.clone()
        };
        assert_eq!(Look::default().stick(0, 0, 4000, &inverted), (0.0, 1.0));
        // A diagonal keeps its direction.
        let (x, y) = Look::default().stick(0, 100, -100, &m);
        assert!((x - y.abs()).abs() < 1e-6 && x > 0.0 && y > 0.0);
        // Sensitivity and the curve.
        let slow = Mouse {
            sensitivity: 0.5,
            deadzone: 0.0,
            ..m.clone()
        };
        assert!((Look::default().stick(0, 40, 0, &slow).0 - 0.05).abs() < 1e-6);
        let curved = Mouse {
            curve: 2.0,
            deadzone: 0.0,
            ..m.clone()
        };
        assert!((Look::default().stick(0, 40, 0, &curved).0 - 0.1_f32.sqrt()).abs() < 1e-6);
    }

    #[test]
    fn mouse_look_joins_the_keys_on_the_right_stick() {
        let mut c = Controls::new(Bindings::default());
        let pad = c.pad(&keys(b"J"), &MouseInput { dx: 40, ..front() }, 0);
        assert_eq!(pad.right_x, -1.0, "the key pushes further");
        let pad = c.pad(&[], &front(), 10_000);
        assert!(pad.right_x > 0.0);
    }

    #[test]
    fn wheel_notches_press_and_release_in_turn() {
        let b = parse("[controls]\ndpad_left = \"WheelUp\"\ndpad_right = \"WheelDown\"").unwrap();
        let mut c = Controls::new(b);
        let at = |c: &mut Controls, t: u64, wheel: i32| {
            c.pad(&[], &MouseInput { wheel, ..front() }, t * 1000)
                .buttons
        };
        assert_eq!(at(&mut c, 0, 2), LEFT);
        assert_eq!(at(&mut c, 59, 0), LEFT);
        assert_eq!(at(&mut c, 60, 0), 0, "released between notches");
        assert_eq!(at(&mut c, 119, 0), 0);
        assert_eq!(at(&mut c, 120, 0), LEFT, "the second notch");
        assert_eq!(at(&mut c, 180, 0), 0);
        assert_eq!(at(&mut c, 240, -1), RIGHT);
        assert_eq!(at(&mut c, 400, 0), 0);
    }

    #[test]
    fn a_saved_change_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input.toml");
        ensure_file(&path).unwrap();
        let mut watch = Watch {
            path: path.clone(),
            stamp: None,
            next: Instant::now(),
        };
        watch.stamp = watch.stamp();
        assert!(watch.changed().is_none(), "unchanged");
        std::fs::write(&path, "[mouse]\nsensitivity = 3\n").unwrap();
        assert!(watch.changed().is_none(), "looked at once a second");
        watch.next = Instant::now();
        assert_eq!(watch.changed().unwrap().mouse.sensitivity, 3.0);
        // A mistake changes nothing.
        std::fs::write(&path, "[mouse]\nsensitivity = \"fast\"\n").unwrap();
        watch.next = Instant::now();
        assert!(watch.changed().is_none());
    }

    #[test]
    fn the_file_is_written_once_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("input.toml");
        assert!(ensure_file(&path).unwrap());
        assert!(!ensure_file(&path).unwrap());
        let summary = check(&path).unwrap();
        assert!(
            summary.contains("mouse look: on")
                && summary.contains("right_trigger      C, MouseLeft"),
            "{summary}"
        );
        std::fs::write(&path, "[controls]\nfly = \"F\"").unwrap();
        assert!(check(&path).unwrap_err().contains("fly"));
    }
}
