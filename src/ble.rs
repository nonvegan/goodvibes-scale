//! Finds the scale, keeps a connection while it is awake, and feeds the recorder.

use crate::db::Db;
use crate::link::{Log, Phase, Recorder, Shared, hex};
use crate::protocol::stored_query;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::Devices::Bluetooth::Advertisement::*;
use windows::Devices::Bluetooth::GenericAttributeProfile::*;
use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, DataWriter, IBuffer};
use windows::core::{GUID, RuntimeType};
use windows_future::IAsyncOperation;

type Res<T> = Result<T, String>;

const CONNECT_FOR: Duration = Duration::from_secs(45);
/// Nothing heard for this long: the scale is going back to sleep.
const IDLE: Duration = Duration::from_secs(20);
/// Ask for stored readings this long after the weigh-in, or without one, so it is not disturbed.
const QUERY_AFTER_FINAL: Duration = Duration::from_millis(1500);
const QUERY_WITHOUT_FINAL: Duration = Duration::from_secs(12);

enum Msg {
    Frame(Vec<u8>),
    Disconnected,
}

fn err(e: windows::core::Error) -> String {
    format!("{} ({:#010x})", e.message(), e.code().0)
}

const fn uuid16(n: u32) -> GUID {
    GUID::from_u128(((n as u128) << 96) | 0x0000_0000_0000_1000_8000_0080_5f9b_34fb)
}

/// Windows can leave an operation hanging for good when the signal drops.
fn wait<T: RuntimeType + Send + 'static>(op: windows::core::Result<IAsyncOperation<T>>, what: &str) -> Res<T> {
    let op = op.map_err(err)?;
    let (tx, rx) = channel();
    op.when(move |r| {
        let _ = tx.send(r);
    })
    .map_err(err)?;
    match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(r) => r.map_err(|e| format!("{what}: {}", err(e))),
        Err(_) => {
            let _ = op.Cancel();
            Err(format!("{what}: timed out"))
        }
    }
}

fn read(b: &IBuffer) -> windows::core::Result<Vec<u8>> {
    let mut v = vec![0; b.Length()? as usize];
    DataReader::FromBuffer(b)?.ReadBytes(&mut v)?;
    Ok(v)
}

fn buffer(d: &[u8]) -> windows::core::Result<IBuffer> {
    let w = DataWriter::new()?;
    w.WriteBytes(d)?;
    w.DetachBuffer()
}

pub fn run(db_path: &Path, shared: &Shared, log: &Log) {
    let db = match Db::open(db_path) {
        Ok(db) => db,
        Err(e) => {
            log.line(&format!("database: {e}"));
            return;
        }
    };
    loop {
        shared.update(|s| {
            s.live_kg = None;
            if s.phase != Phase::NoBluetooth {
                s.phase = Phase::Searching;
            }
        });
        let (address, rssi) = match find_scale(shared) {
            Ok(found) => found,
            Err(e) => {
                log.line(&format!("scan: {e}"));
                shared.update(|s| s.phase = Phase::NoBluetooth);
                sleep(Duration::from_secs(10));
                continue;
            }
        };
        log.line(&format!("found the scale, signal {rssi} dBm"));
        shared.update(|s| s.phase = Phase::Connecting);
        match talk(address, &db, shared, log) {
            Ok(why) => log.line(&format!("session over: {why}")),
            Err(e) => log.line(&format!("connection failed: {e}")),
        }
        sleep(Duration::from_secs(1));
    }
}

/// Scan until the scale shows up. An error means Bluetooth is off or missing.
fn find_scale(shared: &Shared) -> Res<(u64, i16)> {
    let watcher = BluetoothLEAdvertisementWatcher::new().map_err(err)?;
    watcher.SetScanningMode(BluetoothLEScanningMode::Active).map_err(err)?;
    let (tx, rx) = channel();
    watcher
        .Received(&TypedEventHandler::<_, BluetoothLEAdvertisementReceivedEventArgs>::new(move |_, args| {
            if let Some(a) = args.as_ref()
                && is_scale(a)?
            {
                let _ = tx.send((a.BluetoothAddress()?, a.RawSignalStrengthInDBm()?));
            }
            Ok(())
        }))
        .map_err(err)?;
    watcher.Start().map_err(err)?;
    let mut confirmed = false;
    loop {
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(found) => {
                let _ = watcher.Stop();
                return Ok(found);
            }
            Err(_) => match watcher.Status().map_err(err)? {
                BluetoothLEAdvertisementWatcherStatus::Started if !confirmed => {
                    confirmed = true;
                    shared.update(|s| s.phase = Phase::Searching);
                }
                BluetoothLEAdvertisementWatcherStatus::Started | BluetoothLEAdvertisementWatcherStatus::Created => {}
                other => return Err(format!("scanning stopped by Windows (status {})", other.0)),
            },
        }
    }
}

fn is_scale(a: &BluetoothLEAdvertisementReceivedEventArgs) -> windows::core::Result<bool> {
    let adv = a.Advertisement()?;
    if adv.LocalName()?.to_string_lossy().to_lowercase().contains("seb-scale") {
        return Ok(true);
    }
    // The name is not in every packet, but the scale repeats its own address, low byte first.
    let own = &a.BluetoothAddress()?.to_le_bytes()[..6];
    for m in adv.ManufacturerData()? {
        if m.CompanyId()? == 0xffff && read(&m.Data()?)?.get(5..11) == Some(own) {
            return Ok(true);
        }
    }
    Ok(false)
}

struct Channels {
    notify: GattCharacteristic,
    config: GattCharacteristic,
    clock: GattCharacteristic,
}

/// Everything that must be closed for Windows to let go of the scale.
struct Connection {
    device: BluetoothLEDevice,
    session: Option<GattSession>,
    services: Vec<GattDeviceService>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close_services();
        if let Some(s) = &self.session {
            let _ = s.SetMaintainConnection(false);
            let _ = s.Close();
        }
        let _ = self.device.Close();
    }
}

impl Connection {
    fn close_services(&mut self) {
        for s in self.services.drain(..) {
            let _ = s.Close();
        }
    }

    /// Lists every service: asking Windows for just the scale's own came back empty.
    fn discover(&mut self, cache: BluetoothCacheMode) -> Res<Channels> {
        self.close_services();
        let found = wait(self.device.GetGattServicesWithCacheModeAsync(cache), "listing services")?;
        let status = found.Status().map_err(err)?;
        if status != GattCommunicationStatus::Success {
            return Err(format!("listing services: status {}", status.0));
        }
        self.services = found.Services().map_err(err)?.into_iter().collect();
        for s in &self.services {
            let id = s.Uuid().map_err(err)?;
            let [notify, config, clock] = match id {
                _ if id == uuid16(0xfff0) => [0xfff1, 0xfff2, 0xfff2],
                _ if id == uuid16(0xffe0) => [0xffe1, 0xffe3, 0xffe4],
                _ => continue,
            };
            let chars = wait(s.GetCharacteristicsWithCacheModeAsync(cache), "listing characteristics")?;
            let chars: Vec<_> = chars.Characteristics().map_err(err)?.into_iter().collect();
            let pick = |n| chars.iter().find(|c| c.Uuid().is_ok_and(|u| u == uuid16(n))).cloned();
            if let (Some(notify), Some(config), Some(clock)) = (pick(notify), pick(config), pick(clock)) {
                return Ok(Channels { notify, config, clock });
            }
        }
        Err(format!("the scale's channels are not among {} services", self.services.len()))
    }
}

fn talk(address: u64, db: &Db, shared: &Shared, log: &Log) -> Res<&'static str> {
    let device = wait(BluetoothLEDevice::FromBluetoothAddressAsync(address), "opening the scale")?;
    let mut c = Connection { device, session: None, services: Vec::new() };
    let id = c.device.BluetoothDeviceId().map_err(err)?;
    let session = wait(GattSession::FromDeviceIdAsync(&id), "opening a session")?;
    session.SetMaintainConnection(true).map_err(err)?;
    c.session = Some(session);

    // A weak link drops during discovery. Windows reconnects by itself, so keep asking.
    let start = Instant::now();
    let mut tries = 0;
    let ch = loop {
        let cache = if tries % 2 == 0 { BluetoothCacheMode::Cached } else { BluetoothCacheMode::Uncached };
        let result = c.discover(cache).and_then(|ch| {
            let (tx, rx) = channel();
            subscribe(&ch, tx).map(|token| (ch, rx, token))
        });
        match result {
            Ok(ready) => break ready,
            Err(e) => {
                log.line(&e);
                if start.elapsed() > CONNECT_FOR {
                    return Err("gave up".into());
                }
                tries += 1;
                sleep(Duration::from_millis(500));
            }
        }
    };
    let (ch, rx, token) = ch;
    log.line(&format!("connected after {:.1} s", start.elapsed().as_secs_f32()));
    shared.update(|s| s.phase = Phase::Connected);

    let (tx, gone) = channel();
    let status_token = c
        .device
        .ConnectionStatusChanged(&TypedEventHandler::new(move |d: windows::core::Ref<BluetoothLEDevice>, _| {
            if let Some(d) = d.as_ref()
                && d.ConnectionStatus()? == BluetoothConnectionStatus::Disconnected
            {
                let _ = tx.send(Msg::Disconnected);
            }
            Ok(())
        }))
        .map_err(err)?;
    let mut rec = Recorder::new(db, shared, log);
    let outcome = listen(&ch, &rx, &gone, &mut rec, log);
    rec.finish();
    announce(&mut rec, log);
    let _ = ch.notify.RemoveValueChanged(token);
    let _ = c.device.RemoveConnectionStatusChanged(status_token);
    outcome
}

fn announce(rec: &mut Recorder, log: &Log) {
    for n in rec.notices.drain(..) {
        if let Err(e) = crate::notify::show(&n) {
            log.line(&e);
        }
    }
}

fn subscribe(ch: &Channels, tx: Sender<Msg>) -> Res<i64> {
    let token = ch
        .notify
        .ValueChanged(&TypedEventHandler::<_, GattValueChangedEventArgs>::new(move |_, args| {
            if let Some(a) = args.as_ref() {
                let _ = tx.send(Msg::Frame(read(&a.CharacteristicValue()?)?));
            }
            Ok(())
        }))
        .map_err(err)?;
    let on = GattClientCharacteristicConfigurationDescriptorValue::Notify;
    let result = wait(ch.notify.WriteClientCharacteristicConfigurationDescriptorAsync(on), "subscribing");
    match result {
        Ok(GattCommunicationStatus::Success) => Ok(token),
        other => {
            let _ = ch.notify.RemoveValueChanged(token);
            Err(other.map_or_else(|e| e, |s| format!("subscribing: status {}", s.0)))
        }
    }
}

fn send(to: &GattCharacteristic, d: &[u8], log: &Log) -> Res<()> {
    let props = to.CharacteristicProperties().map_err(err)?;
    let option = if props.contains(GattCharacteristicProperties::Write) {
        GattWriteOption::WriteWithResponse
    } else {
        GattWriteOption::WriteWithoutResponse
    };
    log.line(&format!("-> {}", hex(d)));
    let b = buffer(d).map_err(err)?;
    match wait(to.WriteValueWithOptionAsync(&b, option), "writing")? {
        GattCommunicationStatus::Success => Ok(()),
        s => Err(format!("writing: status {}", s.0)),
    }
}

/// Until the scale hangs up or goes quiet, so several people can weigh themselves in a row.
fn listen(ch: &Channels, rx: &Receiver<Msg>, gone: &Receiver<Msg>, rec: &mut Recorder, log: &Log) -> Res<&'static str> {
    let start = Instant::now();
    let mut heard = start;
    let mut answered: Option<Instant> = None;
    let mut finished: Option<Instant> = None;
    let mut asked = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Msg::Frame(d)) => {
                heard = Instant::now();
                // Hellos queue up while the first one is being answered.
                if d.first() == Some(&0x12) && answered.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                    continue;
                }
                let writes = rec.on_frame(&d, chrono::Utc::now().timestamp());
                announce(rec, log);
                for w in writes {
                    // The clock command is the only one starting with 0x02.
                    send(if w[0] == 0x02 { &ch.clock } else { &ch.config }, &w, log)?;
                }
                if d.first() == Some(&0x12) {
                    answered = Some(Instant::now());
                }
                if rec.got_final && finished.is_none() {
                    finished = Some(Instant::now());
                }
            }
            Ok(Msg::Disconnected) | Err(RecvTimeoutError::Disconnected) => {
                return Ok("disconnected");
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if gone.try_recv().is_ok() {
            return Ok("the scale hung up");
        }
        if heard.elapsed() > IDLE {
            return Ok("the scale went quiet");
        }
        let due = finished.map_or(start.elapsed() > QUERY_WITHOUT_FINAL, |t| t.elapsed() > QUERY_AFTER_FINAL);
        if let Some(proto) = rec.proto
            && due
            && !asked
        {
            asked = true;
            if let Err(e) = send(&ch.config, &stored_query(proto), log) {
                log.line(&format!("stored readings: {e}"));
            }
        }
    }
}
