//! Wahoo's Direct Connect ("WFTNP"): Bluetooth services carried over TCP. Here only the side of
//! the device, with [`crate::obc::SERVICE`] as its one service.
//!
//! A message is `[1, id, sequence, response code, length (big endian u16)]` and a body that starts
//! with a UUID; an answer repeats the id and the sequence. The format follows
//! qdomyos-zwift (<https://github.com/cagnulein/qdomyos-zwift>, GPL-3.0).

use crate::obc::{self, AppInfo, Reader};
use uuid::Uuid;

const HEADER: usize = 6;
const DISCOVER_SERVICES: u8 = 0x01;
const DISCOVER_CHARACTERISTICS: u8 = 0x02;
const READ: u8 = 0x03;
const WRITE: u8 = 0x04;
const ENABLE_NOTIFICATIONS: u8 = 0x05;
const NOTIFICATION: u8 = 0x06;
/// Sent by some apps; an empty answer is expected.
const KEEP_ALIVE: u8 = 0x07;

const OK: u8 = 0;
const UNKNOWN_MESSAGE: u8 = 1;
const UNEXPECTED: u8 = 2;
const NO_SERVICE: u8 = 3;
const NO_CHARACTERISTIC: u8 = 4;
const NOT_SUPPORTED: u8 = 5;

const PROP_READ: u8 = 1;
const PROP_WRITE: u8 = 2;
const PROP_NOTIFY: u8 = 4;

const CHARACTERISTICS: [(Uuid, u8); 3] =
    [(obc::BUTTON_STATE, PROP_READ | PROP_NOTIFY), (obc::HAPTIC, PROP_WRITE), (obc::APP_INFO, PROP_WRITE)];

fn message(id: u8, seq: u8, code: u8, body: &[u8]) -> Vec<u8> {
    let mut m = vec![1, id, seq, code];
    m.extend((body.len() as u16).to_be_bytes());
    m.extend(body);
    m
}

/// A button message as a notification.
pub fn notification(value: &[u8]) -> Vec<u8> {
    message(NOTIFICATION, 0, OK, &[obc::BUTTON_STATE.as_bytes(), value].concat())
}

/// One connected app.
#[derive(Default, Debug)]
pub struct Session {
    buf: Vec<u8>,
    info: Reader,
    /// It asked for the buttons.
    pub listening: bool,
}

impl Session {
    /// Feed received bytes. Returns the bytes to answer with, and the app's information if it came.
    pub fn feed(&mut self, bytes: &[u8]) -> (Vec<u8>, Option<AppInfo>) {
        self.buf.extend_from_slice(bytes);
        let (mut out, mut app) = (vec![], None);
        while self.buf.len() >= HEADER {
            let end = HEADER + u16::from_be_bytes([self.buf[4], self.buf[5]]) as usize;
            if self.buf.len() < end {
                break;
            }
            let m: Vec<u8> = self.buf.drain(..end).collect();
            let (code, body) = match self.answer(m[1], &m[HEADER..], &mut app) {
                Ok(body) => (OK, body),
                Err(code) => (code, vec![]),
            };
            out.extend(message(m[1], m[2], code, &body));
        }
        (out, app)
    }

    fn answer(&mut self, id: u8, body: &[u8], app: &mut Option<AppInfo>) -> Result<Vec<u8>, u8> {
        match id {
            DISCOVER_SERVICES => return Ok(obc::SERVICE.as_bytes().to_vec()),
            KEEP_ALIVE => return Ok(vec![]),
            DISCOVER_CHARACTERISTICS | READ | WRITE | ENABLE_NOTIFICATIONS => {}
            _ => return Err(UNKNOWN_MESSAGE),
        }
        let (uuid, value) = body.split_at_checked(16).ok_or(UNEXPECTED)?;
        let mut reply = uuid.to_vec();
        if id == DISCOVER_CHARACTERISTICS {
            if uuid != obc::SERVICE.as_bytes() {
                return Err(NO_SERVICE);
            }
            reply.extend(CHARACTERISTICS.iter().flat_map(|(u, props)| u.as_bytes().iter().chain([props])));
            return Ok(reply);
        }
        let (uuid, props) = CHARACTERISTICS.into_iter().find(|(u, _)| u.as_bytes() == uuid).ok_or(NO_CHARACTERISTIC)?;
        let (needs, extra) = match id {
            READ => (PROP_READ, obc::buttons_message(&[])),
            WRITE => (PROP_WRITE, vec![]),
            _ => (PROP_NOTIFY, vec![]),
        };
        if props & needs == 0 {
            return Err(NOT_SUPPORTED);
        }
        if id == WRITE && uuid == obc::APP_INFO {
            *app = self.info.feed(value).or(app.take());
        }
        if id == ENABLE_NOTIFICATIONS {
            self.listening = value.first().is_some_and(|v| *v != 0);
        }
        reply.extend(extra);
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: u8, seq: u8, uuid: Uuid, value: &[u8]) -> Vec<u8> {
        message(id, seq, 0, &[uuid.as_bytes(), value].concat())
    }

    #[test]
    fn finds_the_service_and_its_characteristics() {
        let mut s = Session::default();
        let (r, _) = s.feed(&[1, 1, 7, 0, 0, 0]);
        assert_eq!(r[..6], [1, 1, 7, 0, 0, 16]);
        assert_eq!(&r[6..], obc::SERVICE.as_bytes());

        let (r, _) = s.feed(&ask(DISCOVER_CHARACTERISTICS, 8, obc::SERVICE, &[]));
        assert_eq!(r[..6], [1, 2, 8, 0, 0, 16 + 3 * 17]);
        assert_eq!(&r[22..38], obc::BUTTON_STATE.as_bytes());
        assert_eq!((r[38], r[55], r[72]), (5, 2, 2));
    }

    #[test]
    fn subscribes_and_says_who_it_is() {
        let mut s = Session::default();
        let (r, _) = s.feed(&ask(ENABLE_NOTIFICATIONS, 1, obc::BUTTON_STATE, &[1]));
        assert_eq!(r, ask(ENABLE_NOTIFICATIONS, 1, obc::BUTTON_STATE, &[]));
        assert!(s.listening);
        // the information split over two writes, themselves cut in the middle by TCP
        let a = ask(WRITE, 2, obc::APP_INFO, &[4, 1, 1, b'x']);
        let b = ask(WRITE, 3, obc::APP_INFO, &[1, b'2', 1, 0x01]);
        let all = [a, b].concat();
        let (r1, app1) = s.feed(&all[..10]);
        assert_eq!((r1.len(), app1), (0, None));
        let (r2, app2) = s.feed(&all[10..]);
        assert_eq!(r2.len(), 2 * 22);
        assert_eq!(app2.unwrap().id, "x");
        s.feed(&ask(ENABLE_NOTIFICATIONS, 4, obc::BUTTON_STATE, &[0]));
        assert!(!s.listening);
    }

    #[test]
    fn refuses_what_it_does_not_have() {
        let mut s = Session::default();
        let mut code = |m: Vec<u8>| s.feed(&m).0[..6].to_vec();
        assert_eq!(code(ask(DISCOVER_CHARACTERISTICS, 1, crate::ftms::SERVICE, &[])), [1, 2, 1, 3, 0, 0]);
        assert_eq!(code(ask(READ, 2, crate::ftms::SERVICE, &[])), [1, 3, 2, 4, 0, 0]);
        assert_eq!(code(ask(READ, 3, obc::HAPTIC, &[])), [1, 3, 3, 5, 0, 0]);
        assert_eq!(code(vec![1, 3, 4, 0, 0, 1, 9]), [1, 3, 4, 2, 0, 0]);
        assert_eq!(code(vec![1, 0x42, 5, 0, 0, 0]), [1, 0x42, 5, 1, 0, 0]);
        assert_eq!(code(vec![1, 7, 6, 0, 0, 0]), [1, 7, 6, 0, 0, 0]);
    }

    #[test]
    fn a_notification_carries_the_message() {
        let n = notification(&[1, 1, 1]);
        assert_eq!(n[..6], [1, 6, 0, 0, 0, 19]);
        assert_eq!(n[22..], [1, 1, 1]);
    }
}
