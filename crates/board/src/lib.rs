//! Talks to the laser's controller board.
//!
//! `Query` asks the board who it is. `red` moves the mirrors with the red light on.
//! Neither has a command that fires the engraving beam. `fire` does: it engraves.
//! Nothing here accepts an arbitrary command from outside.

pub mod fire;
pub mod lens;
pub mod red;
pub mod rotary;

use nusb::transfer::{Bulk, In, Out};
use nusb::MaybeFuture;
use std::time::Duration;

pub const VENDOR: u16 = 0x9588;
pub const BOARD: u16 = 0x9899;
/// Same vendor, but the board is waiting for its firmware to be loaded over USB.
pub const BOARD_WITHOUT_FIRMWARE: u16 = 0x9980;

const TO_BOARD: u8 = 0x02;
const FROM_BOARD: u8 = 0x88;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Query {
    Version = 0x0007,
    SerialNumber = 0x0009,
    ListStatus = 0x000A,
}

impl Query {
    pub const ALL: [Query; 3] = [Query::Version, Query::SerialNumber, Query::ListStatus];

    /// Six little-endian words: the query, then five zeros.
    pub fn packet(self) -> [u8; 12] {
        let mut p = [0; 12];
        p[..2].copy_from_slice(&(self as u16).to_le_bytes());
        p
    }
}

#[derive(Debug, Clone)]
pub struct Found {
    pub vendor: u16,
    pub product: u16,
    pub release: u16,
    pub manufacturer: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug)]
pub struct Answer {
    pub query: Query,
    pub words: Result<[u16; 4], String>,
}

/// List matching devices without opening them.
pub fn find() -> Result<Vec<Found>, String> {
    Ok(devices()?.iter().map(describe).collect())
}

/// Whether there is one board that `open` would accept. Sends nothing to it.
pub fn connected() -> bool {
    devices().is_ok_and(|d| d.iter().filter(|d| d.product_id() == BOARD).count() == 1)
}

fn devices() -> Result<Vec<nusb::DeviceInfo>, String> {
    let all = nusb::list_devices().wait().map_err(|e| format!("could not list USB devices: {e}"))?;
    Ok(all.filter(|d| d.vendor_id() == VENDOR).collect())
}

fn describe(d: &nusb::DeviceInfo) -> Found {
    Found {
        vendor: d.vendor_id(),
        product: d.product_id(),
        release: d.device_version(),
        manufacturer: d.manufacturer_string().map(Into::into),
        name: d.product_string().map(Into::into),
    }
}

/// Open the one connected board and send the three queries.
pub fn ask() -> Result<(Found, Vec<Answer>), String> {
    let (found, mut link) = open()?;
    let mut answers = vec![];
    for query in Query::ALL {
        let words = link.send(&query.packet()).and_then(|_| link.receive());
        let failed = words.is_err();
        answers.push(Answer { query, words });
        if failed {
            break; // A late reply would be mistaken for the next answer.
        }
    }
    Ok((found, answers))
}

/// Raw bytes to and from the board. Only this crate can create one, so everything
/// that reaches the hardware is built by `Query` or by `red`.
pub(crate) trait Link {
    fn send(&mut self, bytes: &[u8]) -> Result<(), String>;
    fn receive(&mut self) -> Result<[u16; 4], String>;
}

struct Usb {
    tx: nusb::Endpoint<Bulk, Out>,
    rx: nusb::Endpoint<Bulk, In>,
    /// A reply did not come in time and may still turn up.
    behind: bool,
}

const WAIT: Duration = Duration::from_millis(500);

fn open() -> Result<(Found, Usb), String> {
    let list = devices()?;
    let boards: Vec<_> = list.iter().filter(|d| d.product_id() == BOARD).collect();
    let info = match boards[..] {
        [one] => one,
        [] => return Err("no board with the expected USB ID is connected".into()),
        _ => return Err("more than one board is connected; unplug all but one".into()),
    };
    let busy = "Quit LightBurn if it is open, then try again.";
    let dev = info.open().wait().map_err(|e| format!("could not open the board: {e}. {busy}"))?;
    let port = dev.claim_interface(0).wait().map_err(|e| format!("could not claim the board: {e}. {busy}"))?;
    let tx = port.endpoint(TO_BOARD).map_err(|e| format!("unexpected USB layout: {e}"))?;
    let rx = port.endpoint(FROM_BOARD).map_err(|e| format!("unexpected USB layout: {e}"))?;
    Ok((describe(info), Usb { tx, rx, behind: false }))
}

impl Link for Usb {
    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.behind {
            // Throw late replies away, or each would be taken for the answer to the next command.
            for _ in 0..16 {
                let room = self.rx.max_packet_size();
                let late = self.rx.transfer_blocking(nusb::transfer::Buffer::new(room), Duration::from_millis(20));
                if late.status.is_err() {
                    break;
                }
            }
            self.behind = false;
        }
        let done = self.tx.transfer_blocking(bytes.to_vec().into(), WAIT);
        done.status.map_err(|e| format!("send failed: {e}"))?;
        if done.actual_len != bytes.len() {
            return Err(format!("the board took {} of {} bytes", done.actual_len, bytes.len()));
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<[u16; 4], String> {
        let room = self.rx.max_packet_size();
        let got = self.rx.transfer_blocking(nusb::transfer::Buffer::new(room), WAIT);
        self.behind = got.status.is_err();
        got.status.map_err(|e| format!("no reply: {e}"))?;
        decode(&got.buffer)
    }
}

fn decode(b: &[u8]) -> Result<[u16; 4], String> {
    if b.len() != 8 {
        return Err(format!("expected 8 bytes, got {}", b.len()));
    }
    Ok(std::array::from_fn(|i| u16::from_le_bytes([b[i * 2], b[i * 2 + 1]])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_carry_a_query_and_nothing_else() {
        assert_eq!(Query::Version.packet(), [7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        for q in Query::ALL {
            assert!(q.packet()[2..].iter().all(|b| *b == 0));
        }
    }

    #[test]
    fn replies_are_four_words() {
        assert_eq!(decode(&[1, 0, 2, 0, 0, 1, 0x20, 0]), Ok([1, 2, 256, 32]));
        assert!(decode(&[1, 2, 3]).is_err());
    }
}
