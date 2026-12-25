//! Records what an audio interface plays on macOS, through a Core Audio tap.
//!
//! cpal does this itself for a device that only plays. For one that also
//! records, such as a USB interface, `build_input_stream` opens its inputs
//! instead, so the system track would hold the user's own voice. Here the tap
//! gets a device of its own that only has the tap's audio to record.
#![allow(unsafe_code, reason = "Core Audio's taps are a C and Objective-C API")]

use std::ffi::CStr;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use cpal::DeviceId;
use cpal::traits::HostTrait;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_audio::{
    AudioHardwareCreateAggregateDevice, AudioHardwareCreateProcessTap,
    AudioHardwareDestroyAggregateDevice, AudioHardwareDestroyProcessTap, AudioObjectID,
    CATapDescription, CATapMuteBehavior, kAudioAggregateDeviceIsPrivateKey,
    kAudioAggregateDeviceNameKey, kAudioAggregateDeviceTapAutoStartKey,
    kAudioAggregateDeviceTapListKey, kAudioAggregateDeviceUIDKey, kAudioSubTapDriftCompensationKey,
    kAudioSubTapUIDKey,
};
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

/// Starts the id of every device made here.
const UID_PREFIX: &str = "app.stenna.tap.";
/// Starts the id of every device cpal makes for the same purpose.
const CPAL_UID_PREFIX: &str = "com.cpal.LoopbackRecordAggregateDevice.";

/// A new device can take a moment to show up in Core Audio's list.
const LISTED_WITHIN: Duration = Duration::from_secs(1);

/// Whether `uid` is a device that exists only to record a tap, which this
/// process sees in its list of microphones while it records.
pub fn is_tap(uid: &str) -> bool {
    uid.starts_with(UID_PREFIX) || uid.starts_with(CPAL_UID_PREFIX)
}

/// What one output device plays, as an input device. Gone when dropped, so
/// it must outlive the stream that records it.
pub struct OutputTap {
    tap: AudioObjectID,
    device: AudioObjectID,
    uid: String,
}

impl OutputTap {
    /// Taps everything that plays on the output with the Core Audio id `uid`.
    pub fn new(uid: &str) -> Result<Self, String> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let device_uid = format!(
            "{UID_PREFIX}{}.{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        );
        // SAFETY: the arguments are live objects of the types it asks for.
        let description = unsafe {
            CATapDescription::initWithProcesses_andDeviceUID_withStream(
                CATapDescription::alloc(),
                &NSArray::new(),
                &NSString::from_str(uid),
                0,
            )
        };
        // SAFETY: plain setters on an object no one else has.
        unsafe {
            description.setName(&NSString::from_str("Stenna"));
            description.setPrivate(true);
            // The list of processes, here empty, is the ones left out.
            description.setExclusive(true);
            description.setMuteBehavior(CATapMuteBehavior::Unmuted);
        }
        let mut tap = 0;
        // SAFETY: both pointers are valid for the call.
        check("tap the output", unsafe {
            AudioHardwareCreateProcessTap(Some(&description), &raw mut tap)
        })?;
        // From here on, dropping this takes the tap away again.
        let mut made = Self {
            tap,
            device: 0,
            uid: device_uid,
        };
        // SAFETY: a plain getter.
        let tap_uid = unsafe { description.UUID() }.UUIDString();
        let properties = device_properties(&made.uid, &tap_uid);
        // SAFETY: a dictionary is the same object to Foundation and to Core
        // Foundation, and the pointers are valid for the call.
        check("record the output's tap", unsafe {
            let properties = &*Retained::as_ptr(&properties).cast::<CFDictionary>();
            AudioHardwareCreateAggregateDevice(properties, NonNull::from(&mut made.device))
        })?;
        Ok(made)
    }

    /// The device to record.
    pub fn device(&self, host: &cpal::Host) -> Result<cpal::Device, String> {
        let id = DeviceId::new(host.id(), &self.uid);
        let give_up = Instant::now() + LISTED_WITHIN;
        loop {
            if let Some(device) = host.device_by_id(&id) {
                return Ok(device);
            }
            if Instant::now() >= give_up {
                return Err("macOS does not list the output's tap".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for OutputTap {
    fn drop(&mut self) {
        // SAFETY: both ids came from Core Audio and are given back once.
        unsafe {
            if self.device != 0 {
                AudioHardwareDestroyAggregateDevice(self.device);
            }
            AudioHardwareDestroyProcessTap(self.tap);
        }
    }
}

/// A device with nothing in it but the tap, which other apps do not see.
fn device_properties(uid: &str, tap_uid: &NSString) -> Retained<NSDictionary<NSString, AnyObject>> {
    let yes = NSNumber::new_bool(true);
    let tap = dictionary(&[
        (kAudioSubTapUIDKey, tap_uid),
        (kAudioSubTapDriftCompensationKey, &yes),
    ]);
    dictionary(&[
        (kAudioAggregateDeviceUIDKey, &NSString::from_str(uid)),
        (kAudioAggregateDeviceNameKey, &NSString::from_str("Stenna")),
        (
            kAudioAggregateDeviceTapListKey,
            &NSArray::from_retained_slice(&[tap]),
        ),
        (kAudioAggregateDeviceTapAutoStartKey, &yes),
        (kAudioAggregateDeviceIsPrivateKey, &yes),
    ])
}

fn dictionary(entries: &[(&CStr, &AnyObject)]) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<_> = entries
        .iter()
        .map(|(key, _)| NSString::from_str(&key.to_string_lossy()))
        .collect();
    let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let values: Vec<&AnyObject> = entries.iter().map(|&(_, value)| value).collect();
    NSDictionary::from_slices(&keys, &values)
}

fn check(what: &str, status: i32) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("macOS could not {what} (error {status})"))
    }
}
