//! OpenBikeControl: controller buttons for a training app, over Bluetooth or the network.
//!
//! Follows the open specification (<https://openbikecontrol.org>, protocol version 1): the same
//! messages go through a plain TCP socket and through the characteristics of [`SERVICE`], which
//! [`crate::dircon`] carries over the network for apps that expect Wahoo's Direct Connect.

use crate::zwift::{Button, Buttons};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

pub const SERVICE: Uuid = Uuid::from_u128(0xd273f680_d548_419d_b9d1_fa0472345229);
/// Read, notify: [`buttons_message`].
pub const BUTTON_STATE: Uuid = Uuid::from_u128(0xd273f681_d548_419d_b9d1_fa0472345229);
/// Write: vibrate. Accepted and ignored, the Zwift controllers can't.
pub const HAPTIC: Uuid = Uuid::from_u128(0xd273f682_d548_419d_b9d1_fa0472345229);
/// Write: which app is connected ([`AppInfo`]).
pub const APP_INFO: Uuid = Uuid::from_u128(0xd273f683_d548_419d_b9d1_fa0472345229);

const MSG_BUTTONS: u8 = 0x01;
const MSG_STATUS: u8 = 0x02;
const MSG_HAPTIC: u8 = 0x03;
const MSG_APP_INFO: u8 = 0x04;
/// Longer than any app information; past it the stream is broken.
const MAX_BUFFER: usize = 1024;

/// What a button can do in the other app (the protocol's button ids).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum AppAction {
    ShiftUp = 0x01,
    ShiftDown = 0x02,
    Up = 0x10,
    Down = 0x11,
    Left = 0x12,
    Right = 0x13,
    Select = 0x14,
    Back = 0x15,
    Menu = 0x16,
    Home = 0x17,
    SteerLeft = 0x18,
    SteerRight = 0x19,
    Harder = 0x30,
    Easier = 0x31,
    SkipInterval = 0x32,
    Pause = 0x33,
    Resume = 0x34,
    Lap = 0x35,
    PreviousInterval = 0x36,
    UTurn = 0x37,
    ChangeMode = 0x38,
    Camera = 0x40,
    Hud = 0x44,
    Map = 0x45,
}

impl AppAction {
    const ALL: [AppAction; 24] = {
        use AppAction::*;
        [
            ShiftUp, ShiftDown, Up, Down, Left, Right, Select, Back, Menu, Home, SteerLeft, SteerRight, Harder, Easier,
            SkipInterval, Pause, Resume, Lap, PreviousInterval, UTurn, ChangeMode, Camera, Hud, Map,
        ]
    };

    fn from_id(id: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|a| *a as u8 == id)
    }
}

/// Which action each button sends; a button without one sends nothing.
pub type ButtonTable = BTreeMap<Button, AppAction>;

/// Turns the buttons held on the controller into messages. An action given to two buttons is
/// down while either is.
#[derive(Default, Debug)]
pub struct Sender {
    down: Vec<AppAction>,
}

impl Sender {
    /// The message for what changed, or `None` when nothing did for the app.
    pub fn update(&mut self, held: Buttons, table: &ButtonTable) -> Option<Vec<u8>> {
        let mut now: Vec<AppAction> = held.iter().filter_map(|b| table.get(&b).copied()).collect();
        now.sort();
        now.dedup();
        let released = self.down.iter().filter(|a| !now.contains(a)).map(|a| (*a, false));
        let pressed = now.iter().filter(|a| !self.down.contains(a)).map(|a| (*a, true));
        let changes: Vec<_> = released.chain(pressed).collect();
        self.down = now;
        (!changes.is_empty()).then(|| buttons_message(&changes))
    }
}

/// Button states: `[0x01, id, 0 or 1, …]`. Without any it changes nothing, but tells a waiting
/// app that the controller is there.
pub fn buttons_message(changes: &[(AppAction, bool)]) -> Vec<u8> {
    let mut m = vec![MSG_BUTTONS];
    m.extend(changes.iter().flat_map(|(a, down)| [*a as u8, u8::from(*down)]));
    m
}

/// "Connected and ready", battery unknown.
pub fn ready_message() -> Vec<u8> {
    vec![MSG_STATUS, 0xff, 1]
}

/// What a connected app says about itself.
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub id: String,
    pub version: String,
    /// The actions it uses, among those we know. Empty = it didn't say.
    pub actions: Vec<AppAction>,
}

impl AppInfo {
    /// `[0x04, format, id length, id, version length, version, count, button ids…]`, and the
    /// bytes it takes. `None` while it is incomplete.
    fn parse(m: &[u8]) -> Option<(Self, usize)> {
        let text = |at: usize| -> Option<(String, usize)> {
            let end = at + 1 + *m.get(at)? as usize;
            Some((String::from_utf8_lossy(m.get(at + 1..end)?).into_owned(), end))
        };
        let (id, at) = text(2)?;
        let (version, at) = text(at)?;
        let end = at + 1 + *m.get(at)? as usize;
        let actions = m.get(at + 1..end)?.iter().filter_map(|b| AppAction::from_id(*b)).collect();
        Some((AppInfo { id, version, actions }, end))
    }
}

/// Reads what an app writes, which may arrive in pieces.
#[derive(Default, Debug)]
pub struct Reader {
    buf: Vec<u8>,
}

impl Reader {
    /// Feed bytes; returns the app's information once it is complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Option<AppInfo> {
        self.buf.extend_from_slice(bytes);
        let mut found = None;
        while let Some(&kind) = self.buf.first() {
            let used = match kind {
                MSG_APP_INFO => AppInfo::parse(&self.buf).map(|(info, used)| {
                    found = Some(info);
                    used
                }),
                MSG_HAPTIC => (self.buf.len() >= 4).then_some(4),
                _ => Some(self.buf.len()),
            };
            match used {
                Some(n) => drop(self.buf.drain(..n)),
                None if self.buf.len() > MAX_BUFFER => self.buf.clear(),
                None => break,
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(b: &[Button]) -> Buttons {
        Buttons(b.iter().map(|b| b.bit()).sum())
    }

    #[test]
    fn a_press_and_its_release() {
        let table = ButtonTable::from([(Button::ShiftUp, AppAction::ShiftUp), (Button::Up, AppAction::Up)]);
        let mut s = Sender::default();
        assert_eq!(s.update(held(&[Button::ShiftUp]), &table), Some(vec![1, 1, 1]));
        assert_eq!(s.update(held(&[Button::ShiftUp]), &table), None, "still held");
        assert_eq!(s.update(held(&[Button::Up]), &table), Some(vec![1, 1, 0, 0x10, 1]));
        assert_eq!(s.update(held(&[Button::Up, Button::A]), &table), None, "A sends nothing");
        assert_eq!(s.update(Buttons::default(), &table), Some(vec![1, 0x10, 0]));
    }

    #[test]
    fn two_buttons_with_one_action() {
        let table = ButtonTable::from([(Button::A, AppAction::Select), (Button::B, AppAction::Select)]);
        let mut s = Sender::default();
        assert_eq!(s.update(held(&[Button::A]), &table), Some(vec![1, 0x14, 1]));
        assert_eq!(s.update(held(&[Button::A, Button::B]), &table), None);
        assert_eq!(s.update(held(&[Button::B]), &table), None, "still down on the other");
        assert_eq!(s.update(held(&[]), &table), Some(vec![1, 0x14, 0]));
    }

    #[test]
    fn a_table_from_the_settings() {
        let t: ButtonTable = serde_json::from_str(r#"{"shiftUp":"shiftUp","a":"uTurn"}"#).unwrap();
        assert_eq!(t[&Button::A], AppAction::UTurn);
        for a in AppAction::ALL {
            assert_eq!(AppAction::from_id(a as u8), Some(a));
        }
    }

    #[test]
    fn app_information_in_pieces() {
        let mut m = vec![4, 1, 3];
        m.extend(b"tpv");
        m.push(5);
        m.extend(b"1.2.3");
        m.extend([3, 0x01, 0x02, 0x99]);
        let want = AppInfo { id: "tpv".into(), version: "1.2.3".into(), actions: vec![AppAction::ShiftUp, AppAction::ShiftDown] };
        let mut r = Reader::default();
        assert_eq!(r.feed(&m), Some(want.clone()));
        assert_eq!(r.feed(&m[..5]), None);
        assert_eq!(r.feed(&m[5..9]), None);
        assert_eq!(r.feed(&m[9..]), Some(want.clone()));
        // a vibration before it, and noise, are skipped
        assert_eq!(r.feed(&[3, 1, 0, 0]), None);
        assert_eq!(r.feed(&[0x77, 1, 2]), None);
        assert_eq!(r.feed(&[&[3, 1, 0, 0], &m[..]].concat()), Some(want));
    }

    #[test]
    fn endless_app_information_is_dropped() {
        let mut r = Reader::default();
        // three lengths of 255 make at most 771 bytes, so nothing stays incomplete past the limit
        for _ in 0..50 {
            r.feed(&[4; 100]);
            assert!(r.buf.len() <= MAX_BUFFER + 100);
        }
    }
}
