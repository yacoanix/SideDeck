//! Output devices through Core Audio, on their own COM thread with a timeout.

use super::super::sound::{self, AudioDevice, SoundCommand};
use super::{device_id, policy};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ,
};
use windows::core::GUID;

/// How long a request may wait for the audio thread.
const TIMEOUT: Duration = Duration::from_secs(3);

/// `PKEY_Device_FriendlyName`.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

type Job = Box<dyn FnOnce(bool) + Send>;

/// Runs `job` on the audio thread, where COM is initialized once.
fn on_audio_thread<T: Send + 'static>(
    job: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    static THREAD: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let sender = THREAD.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::spawn(move || {
            // SAFETY: balanced by the thread ending with the process.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            for job in rx {
                job(com.is_ok());
            }
        });
        Mutex::new(tx)
    });
    let (reply, answer) = channel();
    sender
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .send(Box::new(move |ready| {
            let _ = reply.send(if ready { job() } else { None });
        }))
        .ok()?;
    answer.recv_timeout(TIMEOUT).ok().flatten()
}

fn enumerator() -> Option<IMMDeviceEnumerator> {
    // SAFETY: called on the audio thread, where COM is initialized.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
}

/// The output devices that can be used now.
fn active_outputs(enumerator: &IMMDeviceEnumerator) -> Option<Vec<IMMDevice>> {
    // SAFETY: valid interface; the collection and its devices are released on drop.
    unsafe {
        let collection = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .ok()?;
        let count = collection.GetCount().ok()?;
        Some((0..count).filter_map(|i| collection.Item(i).ok()).collect())
    }
}

fn default_output(enumerator: &IMMDeviceEnumerator) -> Option<IMMDevice> {
    // SAFETY: valid interface.
    unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok() }
}

/// The friendly name, cut to what the config accepts.
fn name_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: valid interfaces; the property value frees itself on drop.
    let name = unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        store.GetValue(&FRIENDLY_NAME).ok()?.to_string()
    };
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(sound::MAX_NAME_CHARS)
        .collect();
    (!name.is_empty()).then_some(name)
}

/// Sets the volume of the default output. A level above zero also unmutes it.
fn set_volume(level: u8) -> Option<()> {
    let device = default_output(&enumerator()?)?;
    // SAFETY: valid interfaces, released on drop.
    unsafe {
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        let scalar = f32::from(level) / f32::from(sound::MAX_LEVEL);
        volume
            .SetMasterVolumeLevelScalar(scalar, std::ptr::null())
            .ok()?;
        if level > 0 {
            volume.SetMute(false, std::ptr::null()).ok()?;
        }
    }
    Some(())
}

fn switch_output(devices: &[AudioDevice]) -> Option<()> {
    let enumerator = enumerator()?;
    let active: Vec<String> = active_outputs(&enumerator)?
        .iter()
        .filter_map(device_id)
        .collect();
    let current = default_output(&enumerator).as_ref().and_then(device_id);
    let wanted = sound::next_output(devices, current.as_deref(), &active)?;
    policy::set_default(wanted)
}

pub(super) fn run(command: SoundCommand<'_>) -> Option<()> {
    match command {
        SoundCommand::Volume(level) => on_audio_thread(move || set_volume(level)),
        SoundCommand::Output(devices) => {
            let devices = devices.to_vec();
            on_audio_thread(move || switch_output(&devices))
        }
    }
}

/// The active output devices, for the editor; `None` when they cannot be listed.
pub(super) fn list_outputs() -> Option<Vec<AudioDevice>> {
    on_audio_thread(|| {
        let devices = active_outputs(&enumerator()?)?;
        Some(
            devices
                .iter()
                .filter_map(|device| {
                    let id = device_id(device)?;
                    let name = name_of(device)
                        .unwrap_or_else(|| id.chars().take(sound::MAX_NAME_CHARS).collect());
                    Some(AudioDevice { id, name })
                })
                .collect(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read only.
    #[test]
    #[ignore = "needs a Windows with an audio stack"]
    fn the_listed_outputs_can_be_saved_in_a_button() {
        let devices = list_outputs().unwrap();
        println!("{devices:#?}");
        for device in devices {
            assert!(sound::valid_devices(&[device]));
        }
    }
}
