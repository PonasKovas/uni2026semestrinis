//! USB mass storage: the analyzer shows up as a small read-only drive with the last sweep on
//! it (see `drive.rs`). Bulk-Only Transport with the handful of SCSI commands that Windows,
//! Linux and macOS use.
//!
//! While a sweep runs the drive reports "no medium"; after it, "medium changed", so the PC
//! drops its cached copy and reads the new files, like a card reader with a new card in.

use defmt::info;
use embassy_futures::join::join;
use embassy_stm32::{
    Peri,
    peripherals::{PA11, PA12, USB},
    usb::Driver,
};
use embassy_usb::{
    Builder, Handler,
    control::{InResponse, OutResponse, Recipient, Request, RequestType},
    driver::{EndpointError, EndpointIn, EndpointOut},
};
use static_cell::{ConstStaticCell, StaticCell};

use crate::{
    Irqs,
    drive::{self, Layout, SECTOR, SECTORS},
    state,
};

const PACKET: u16 = 64;

struct Control;

impl Handler for Control {
    fn configured(&mut self, configured: bool) {
        if configured {
            info!("[usb] connected to a PC");
        }
    }

    // Bulk-Only Reset: nothing to reset, every command stands alone
    fn control_out(&mut self, req: Request, _data: &[u8]) -> Option<OutResponse> {
        (req.request_type == RequestType::Class
            && req.recipient == Recipient::Interface
            && req.request == 0xFF)
            .then_some(OutResponse::Accepted)
    }

    // Get Max LUN: one drive
    fn control_in<'a>(&'a mut self, req: Request, buf: &'a mut [u8]) -> Option<InResponse<'a>> {
        if req.request_type == RequestType::Class
            && req.recipient == Recipient::Interface
            && req.request == 0xFE
        {
            buf[0] = 0;
            return Some(InResponse::Accepted(&buf[..1]));
        }
        None
    }
}

#[embassy_executor::task]
pub async fn usb_task(usb: Peri<'static, USB>, dp: Peri<'static, PA12>, dm: Peri<'static, PA11>) {
    let driver = Driver::new(usb, Irqs, dp, dm);

    let mut config = embassy_usb::Config::new(0xc0de, 0xcafe);
    config.manufacturer = Some("semestrinis");
    config.product = Some("Impedanso analizatorius");
    config.serial_number = Some("0001");
    config.max_power = 100;
    config.max_packet_size_0 = 64;

    // the builder ties every buffer to the driver lifetime, so they all have to be static
    static CONFIG_DESCRIPTOR: ConstStaticCell<[u8; 128]> = ConstStaticCell::new([0; 128]);
    static BOS_DESCRIPTOR: ConstStaticCell<[u8; 64]> = ConstStaticCell::new([0; 64]);
    static CONTROL_BUF: ConstStaticCell<[u8; 64]> = ConstStaticCell::new([0; 64]);
    static HANDLER: StaticCell<Control> = StaticCell::new();

    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESCRIPTOR.take(),
        BOS_DESCRIPTOR.take(),
        &mut [],
        CONTROL_BUF.take(),
    );
    builder.handler(HANDLER.init(Control));
    // mass storage, SCSI transparent command set, Bulk-Only Transport
    let mut function = builder.function(0x08, 0x06, 0x50);
    let mut interface = function.interface();
    let mut alt = interface.alt_setting(0x08, 0x06, 0x50, None);
    let ep_out = alt.endpoint_bulk_out(None, PACKET);
    let ep_in = alt.endpoint_bulk_in(None, PACKET);
    drop(function);
    let mut usb = builder.build();

    join(usb.run(), storage(ep_in, ep_out)).await;
}

/// SCSI sense data for the next REQUEST SENSE: (key, additional sense code).
#[derive(Clone, Copy)]
struct Sense(u8, u8);

const NO_SENSE: Sense = Sense(0, 0);
const NOT_READY: Sense = Sense(0x02, 0x3A); // medium not present
const CHANGED: Sense = Sense(0x06, 0x28); // unit attention: medium may have changed
const WRITE_PROTECTED: Sense = Sense(0x07, 0x27);
const BAD_COMMAND: Sense = Sense(0x05, 0x20);

async fn storage(mut ep_in: impl EndpointIn, mut ep_out: impl EndpointOut) {
    let mut sense = NO_SENSE;
    // the sweep the PC has seen; a newer one means "medium changed"
    let mut seen = state::with(|s| s.version);
    let mut layout = Layout::new();
    let mut sector = [0u8; SECTOR];
    let mut cbw = [0u8; 64];
    loop {
        ep_out.wait_enabled().await;
        loop {
            let n = match ep_out.read(&mut cbw).await {
                Ok(n) => n,
                Err(EndpointError::Disabled) => break,
                Err(_) => continue,
            };
            // command block wrapper: "USBC", tag, data length, flags, LUN, command length, command
            if n != 31 || &cbw[..4] != b"USBC" {
                continue;
            }
            let tag = [cbw[4], cbw[5], cbw[6], cbw[7]];
            let expected = u32::from_le_bytes([cbw[8], cbw[9], cbw[10], cbw[11]]) as usize;
            let device_to_host = cbw[12] & 0x80 != 0;
            let cmd = &cbw[15..31];

            // what the medium looks like right now
            let (busy, version) = state::with(|s| (s.busy, s.version));
            let medium = if busy {
                Some(NOT_READY)
            } else if version != seen {
                seen = version;
                layout = Layout::new();
                Some(CHANGED)
            } else {
                None
            };

            let mut reply = [0u8; 36];
            let mut sent = 0;
            let mut ok = true;
            let data: &[u8] = match cmd[0] {
                // TEST UNIT READY
                0x00 => {
                    if let Some(s) = medium {
                        sense = s;
                        ok = false;
                    }
                    &[]
                }
                // REQUEST SENSE
                0x03 => {
                    reply[..18].copy_from_slice(&[
                        0x70, 0, sense.0, 0, 0, 0, 0, 10, 0, 0, 0, 0, sense.1, 0, 0, 0, 0, 0,
                    ]);
                    sense = NO_SENSE;
                    &reply[..18]
                }
                // INQUIRY: removable direct-access device
                0x12 => {
                    reply[..8].copy_from_slice(&[0x00, 0x80, 0x04, 0x02, 31, 0, 0, 0]);
                    reply[8..16].copy_from_slice(b"VU      ");
                    reply[16..32].copy_from_slice(b"Impedansas      ");
                    reply[32..36].copy_from_slice(b"1.0 ");
                    &reply[..36]
                }
                // MODE SENSE (6) / (10): write protected
                0x1A => {
                    reply[..4].copy_from_slice(&[3, 0, 0x80, 0]);
                    &reply[..4]
                }
                0x5A => {
                    reply[..8].copy_from_slice(&[0, 6, 0, 0x80, 0, 0, 0, 0]);
                    &reply[..8]
                }
                // READ CAPACITY (10)
                0x25 => {
                    reply[..4].copy_from_slice(&(SECTORS - 1).to_be_bytes());
                    reply[4..8].copy_from_slice(&(SECTOR as u32).to_be_bytes());
                    &reply[..8]
                }
                // READ FORMAT CAPACITIES (Windows asks)
                0x23 => {
                    reply[..4].copy_from_slice(&[0, 0, 0, 8]);
                    reply[4..8].copy_from_slice(&SECTORS.to_be_bytes());
                    reply[8..12].copy_from_slice(&[0x02, 0, (SECTOR >> 8) as u8, 0]);
                    &reply[..12]
                }
                // PREVENT/ALLOW MEDIUM REMOVAL, START STOP UNIT, VERIFY, SYNCHRONIZE CACHE
                0x1E | 0x1B | 0x2F | 0x35 => &[],
                // READ (10): sectors straight to the PC, made as they go
                0x28 if medium.is_none() => {
                    let lba = u32::from_be_bytes([cmd[2], cmd[3], cmd[4], cmd[5]]);
                    let count = u16::from_be_bytes([cmd[7], cmd[8]]) as u32;
                    for i in 0..count {
                        drive::read(lba + i, &layout, &mut sector);
                        if ep_in.write_transfer(&sector, false).await.is_err() {
                            break;
                        }
                        sent += SECTOR;
                    }
                    &[]
                }
                0x28 => {
                    sense = medium.unwrap_or(NOT_READY);
                    ok = false;
                    &[]
                }
                // anything else, writes too: refused (the PC still gets to send its data)
                other => {
                    sense = if other == 0x2A {
                        WRITE_PROTECTED
                    } else {
                        BAD_COMMAND
                    };
                    ok = false;
                    &[]
                }
            };

            if device_to_host {
                let len = data.len().min(expected);
                if len > 0 || (sent == 0 && expected > 0) {
                    // a short answer ends in a short packet, or a zero-length one if it's whole packets
                    let _ = ep_in
                        .write_transfer(
                            &data[..len],
                            len < expected && len.is_multiple_of(PACKET as usize),
                        )
                        .await;
                }
                sent += len;
            } else {
                // swallow whatever the PC wants to write
                let mut left = expected;
                let mut junk = [0u8; 64];
                while left > 0 {
                    match ep_out.read(&mut junk).await {
                        Ok(n) => left = left.saturating_sub(n.max(1)),
                        Err(_) => break,
                    }
                }
                sent = expected;
            }

            // command status wrapper: "USBS", tag, residue, status
            let mut csw = [0u8; 13];
            csw[..4].copy_from_slice(b"USBS");
            csw[4..8].copy_from_slice(&tag);
            csw[8..12].copy_from_slice(&(expected.saturating_sub(sent) as u32).to_le_bytes());
            csw[12] = !ok as u8;
            if ep_in.write(&csw).await.is_err() {
                break;
            }
        }
    }
}
