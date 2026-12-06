//! Wi-Fi, sound and Bluetooth state (MB-27, MB-29), read on a background thread so a slow
//! driver never blocks the menu bar (MB-42). The UI thread only reads the cached snapshot.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Devices::Bluetooth::{
    BluetoothFindFirstRadio, BluetoothFindRadioClose, BLUETOOTH_FIND_RADIO_PARAMS,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    PKEY_AudioEndpoint_FormFactor,
};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::NetworkManagement::WiFi::{
    wlan_interface_state_connected, wlan_intf_opcode_current_connection, WlanCloseHandle,
    WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST,
};
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};

/// Wi-Fi state (MB-27).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wifi {
    /// No wireless adapter, or wired and Wi-Fi not connected: not shown.
    Hidden,
    Disconnected,
    /// Connected; the name is `None` when it cannot be read (24H2 location permission).
    Connected {
        name: Option<String>,
        /// Signal 0–3 bars.
        bars: u8,
    },
}

/// Sound state (MB-29).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound {
    pub percent: u8,
    pub muted: bool,
    pub headphones: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub wifi: Wifi,
    pub sound: Option<Sound>,
    pub bluetooth: bool,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            wifi: Wifi::Hidden,
            sound: None,
            bluetooth: false,
        }
    }
}

static STATE: OnceLock<Mutex<Snapshot>> = OnceLock::new();

fn state() -> &'static Mutex<Snapshot> {
    STATE.get_or_init(|| Mutex::new(Snapshot::default()))
}

/// The latest snapshot.
pub fn snapshot() -> Snapshot {
    state().lock().map(|s| s.clone()).unwrap_or_default()
}

/// Start the probe thread. `changed` runs on that thread after a value changes; it must only
/// post a message.
pub fn start(changed: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("status-probe".into())
        .spawn(move || {
            // SAFETY: first COM call on this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut audio = Audio::default();
            let mut last_wifi = Instant::now() - Duration::from_secs(60);
            let mut last_bt = last_wifi;
            loop {
                let mut s = snapshot();
                let before = s.clone();
                // Sound every second (MB-29).
                s.sound = audio.read();
                // Wi-Fi every 5 s (MB-27).
                if last_wifi.elapsed() >= Duration::from_secs(5) {
                    s.wifi = read_wifi();
                    last_wifi = Instant::now();
                }
                // Bluetooth radio every 10 s (MB-29).
                if last_bt.elapsed() >= Duration::from_secs(10) {
                    s.bluetooth = has_bluetooth_radio();
                    last_bt = Instant::now();
                }
                if s != before {
                    if let Ok(mut g) = state().lock() {
                        *g = s;
                    }
                    changed();
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
}

// ---- Wi-Fi ----------------------------------------------------------------------------------

/// Map a 0–100 signal quality to 0–3 bars.
pub fn signal_bars(quality: u32) -> u8 {
    match quality {
        0..=24 => 0,
        25..=49 => 1,
        50..=74 => 2,
        _ => 3,
    }
}

/// SSID bytes as text: UTF-8 when valid (MB-27: accented and Chinese names), else Latin-1.
pub fn ssid_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// Whether an Ethernet adapter is up with a gateway.
fn wired_with_gateway() -> bool {
    const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
    let mut size: u32 = 16 * 1024;
    for _ in 0..3 {
        let mut buf = vec![0u8; size as usize];
        let p = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        // SAFETY: buffer of `size` bytes; the list lives inside it.
        let rc = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                GAA_FLAG_INCLUDE_GATEWAYS,
                None,
                Some(p),
                &mut size,
            )
        };
        if rc == 111 {
            // ERROR_BUFFER_OVERFLOW: `size` now holds what is needed.
            continue;
        }
        if rc != 0 {
            return false;
        }
        let mut cur = p;
        while !cur.is_null() {
            // SAFETY: nodes are inside `buf`.
            let a = unsafe { &*cur };
            if a.IfType == IF_TYPE_ETHERNET_CSMACD
                && a.OperStatus == IfOperStatusUp
                && !a.FirstGatewayAddress.is_null()
            {
                return true;
            }
            cur = a.Next;
        }
        return false;
    }
    false
}

fn read_wifi() -> Wifi {
    let mut version = 0u32;
    let mut h = HANDLE::default();
    // SAFETY: handles and WLAN memory are released below.
    unsafe {
        if WlanOpenHandle(2, None, &mut version, &mut h) != 0 {
            return Wifi::Hidden;
        }
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        let mut out = Wifi::Hidden;
        if WlanEnumInterfaces(h, None, &mut list) == 0 && !list.is_null() {
            let n = (*list).dwNumberOfItems as usize;
            let items = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n);
            if !items.is_empty() {
                out = Wifi::Disconnected;
            }
            for it in items {
                if it.isState != wlan_interface_state_connected {
                    continue;
                }
                // Connected by the adapter's own state; the name is a bonus (MB-27).
                let mut size = 0u32;
                let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
                let rc = WlanQueryInterface(
                    h,
                    &it.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    None,
                    &mut size,
                    &mut data,
                    None,
                );
                let (name, bars) = if rc == 0 && !data.is_null() {
                    let attr = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
                    let ssid = &attr.wlanAssociationAttributes.dot11Ssid;
                    let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
                    let name = ssid_text(&ssid.ucSSID[..len]);
                    let bars = signal_bars(attr.wlanAssociationAttributes.wlanSignalQuality);
                    WlanFreeMemory(data);
                    ((!name.is_empty()).then_some(name), bars)
                } else {
                    (None, 3)
                };
                out = Wifi::Connected { name, bars };
                break;
            }
            WlanFreeMemory(list as *const _);
        }
        WlanCloseHandle(h, None);
        if out == Wifi::Disconnected && wired_with_gateway() {
            return Wifi::Hidden;
        }
        out
    }
}

// ---- Sound ----------------------------------------------------------------------------------

/// Reuses one endpoint volume object until the default device changes (MB-29).
#[derive(Default)]
struct Audio {
    id: String,
    volume: Option<IAudioEndpointVolume>,
    headphones: bool,
}

fn device_id(d: &IMMDevice) -> String {
    // SAFETY: the returned string is freed after copying.
    unsafe {
        match d.GetId() {
            Ok(p) => {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            }
            Err(_) => String::new(),
        }
    }
}

fn is_headphones(d: &IMMDevice) -> bool {
    // Form factors: 3 = headphones, 5 = headset.
    // SAFETY: plain property read.
    unsafe {
        d.OpenPropertyStore(STGM_READ)
            .and_then(|s| s.GetValue(&PKEY_AudioEndpoint_FormFactor))
            .ok()
            .and_then(|v| u32::try_from(&v).ok())
            .is_some_and(|f| f == 3 || f == 5)
    }
}

fn default_render_device() -> Option<IMMDevice> {
    // SAFETY: plain COM calls.
    unsafe {
        let e: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        e.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()
    }
}

impl Audio {
    fn read(&mut self) -> Option<Sound> {
        let Some(dev) = default_render_device() else {
            self.volume = None;
            self.id.clear();
            return None;
        };
        let id = device_id(&dev);
        if id != self.id || self.volume.is_none() {
            // SAFETY: plain activation.
            self.volume = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }.ok();
            self.headphones = is_headphones(&dev);
            self.id = id;
        }
        let v = self.volume.as_ref()?;
        // SAFETY: plain reads.
        unsafe {
            let level = v.GetMasterVolumeLevelScalar().ok()?;
            let muted = v.GetMute().ok()?.as_bool();
            Some(Sound {
                percent: (level * 100.0).round().clamp(0.0, 100.0) as u8,
                muted,
                headphones: self.headphones,
            })
        }
    }
}

/// Set the default output's volume (0–100) and mute. Runs on the caller's thread; COM must
/// be initialized there.
pub fn set_volume(percent: Option<u8>, mute: Option<bool>) {
    let Some(dev) = default_render_device() else {
        return;
    };
    // SAFETY: plain COM calls.
    unsafe {
        let Ok(v) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return;
        };
        if let Some(p) = percent {
            let _ = v.SetMasterVolumeLevelScalar(p as f32 / 100.0, std::ptr::null());
        }
        if let Some(m) = mute {
            let _ = v.SetMute(m, std::ptr::null());
        }
    }
}

// ---- Bluetooth ------------------------------------------------------------------------------

fn has_bluetooth_radio() -> bool {
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut radio = HANDLE::default();
    // SAFETY: handles are closed below.
    unsafe {
        match BluetoothFindFirstRadio(&params, &mut radio) {
            Ok(find) => {
                let _ = CloseHandle(radio);
                let _ = BluetoothFindRadioClose(find);
                true
            }
            Err(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars() {
        assert_eq!(signal_bars(0), 0);
        assert_eq!(signal_bars(30), 1);
        assert_eq!(signal_bars(60), 2);
        assert_eq!(signal_bars(100), 3);
    }

    // MB-27: names are UTF-8.
    #[test]
    fn ssid_utf8() {
        assert_eq!(ssid_text("咖啡馆".as_bytes()), "咖啡馆");
        assert_eq!(ssid_text(&[0x43, 0x61, 0x66, 0xE9]), "Café");
    }
}
