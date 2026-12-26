//! Windows implementation of [`Executor`]: `ShellExecuteExW`, `SendInput` and Core Audio.
//! All `unsafe` of the action code lives here. No shell, no admin rights, no drivers.

#![allow(unsafe_code)]

mod audio;
mod policy;
mod system;

use super::keys::{KeyEvent, TextStroke};
use super::launch::join_args;
use super::sound::{AudioDevice, SoundCommand};
use super::typing::{Keyboard, RoundTrip, Sink, WindowKind, window_kind};
use super::{ActionError, Executor, MicMode, SystemCommand};
use crate::sensors::{process_name, process_path, windows_dir};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications, eConsole,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED,
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, IsWindow,
    SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, SW_SHOWNORMAL, SendMessageTimeoutW, WM_NULL,
};
use windows::core::{PCWSTR, w};

/// How long a mic request may wait for the audio thread.
const MIC_TIMEOUT: Duration = Duration::from_secs(3);

struct MicRequest {
    /// `None` only reads the state.
    mode: Option<MicMode>,
    reply: Sender<Option<bool>>,
}

/// Sends the events as one uninterrupted batch. If Windows takes only part of it, every key of
/// the batch is released again so that none stays held down.
fn send_inputs(inputs: &[INPUT]) -> Result<(), ActionError> {
    let size = size_of::<INPUT>() as i32;
    // SAFETY: `inputs` is a valid slice of fully initialized INPUT structs.
    let sent = unsafe { SendInput(inputs, size) } as usize;
    if sent == inputs.len() {
        return Ok(());
    }
    let releases: Vec<INPUT> = inputs[..sent]
        .iter()
        // SAFETY: every entry is a keyboard input, so `ki` is the live field.
        .filter(|i| unsafe { i.Anonymous.ki.dwFlags & KEYEVENTF_KEYUP == KEYBD_EVENT_FLAGS(0) })
        .map(|i| {
            let mut release = *i;
            // SAFETY: as above.
            unsafe { release.Anonymous.ki.dwFlags |= KEYEVENTF_KEYUP };
            release
        })
        .collect();
    if !releases.is_empty() {
        // SAFETY: as above, a valid slice.
        unsafe { SendInput(&releases, size) };
    }
    Err(ActionError::Failed)
}

/// The real executor.
#[derive(Default)]
pub struct WinExecutor {
    mic: OnceLock<Mutex<Sender<MicRequest>>>,
    keyboard: Keyboard,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl Executor for WinExecutor {
    fn launch(&self, target: &str, args: &[String], cwd: Option<&str>) -> Result<(), ActionError> {
        let file = wide(target);
        let params = (!args.is_empty()).then(|| wide(&join_args(args)));
        let dir = cwd.map(wide);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("open"),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: params
                .as_ref()
                .map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
            lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: `info` and the wide strings it points to outlive the call. The shell wants an
        // apartment-threaded COM thread; initialization is balanced below.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let result = ShellExecuteExW(&mut info);
            if com.is_ok() {
                CoUninitialize();
            }
            result.map_err(|_| ActionError::Failed)
        }
    }

    fn send_keys(&self, events: &[KeyEvent]) -> Result<(), ActionError> {
        let inputs: Vec<INPUT> = events
            .iter()
            .map(|e| {
                let mut flags = KEYBD_EVENT_FLAGS(0);
                if e.extended {
                    flags |= KEYEVENTF_EXTENDEDKEY;
                }
                if e.up {
                    flags |= KEYEVENTF_KEYUP;
                }
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(e.vk),
                            // SAFETY: plain table lookup.
                            wScan: unsafe { MapVirtualKeyW(u32::from(e.vk), MAPVK_VK_TO_VSC) }
                                as u16,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                }
            })
            .collect();
        self.keyboard.keys(|| send_inputs(&inputs))
    }

    fn send_text(&self, strokes: &[TextStroke]) -> Result<(), ActionError> {
        self.keyboard.text(&Desktop, strokes)
    }

    fn system(&self, command: SystemCommand) -> Result<(), ActionError> {
        system::run(command)
    }

    fn mic(&self, mode: MicMode) -> Result<bool, ActionError> {
        self.mic_request(Some(mode)).ok_or(ActionError::Failed)
    }

    fn mic_muted(&self) -> Option<bool> {
        self.mic_request(None)
    }

    fn sound(&self, command: SoundCommand<'_>) -> Result<(), ActionError> {
        audio::run(command).ok_or(ActionError::Failed)
    }
}

/// The real keyboard and foreground window, for typing.
struct Desktop;

impl Sink for Desktop {
    fn send(&self, strokes: &[TextStroke]) -> Result<(), ActionError> {
        let inputs: Vec<INPUT> = strokes
            .iter()
            .map(|s| {
                let mut flags = KEYBD_EVENT_FLAGS(0);
                if s.unicode {
                    flags |= KEYEVENTF_UNICODE;
                }
                if s.up {
                    flags |= KEYEVENTF_KEYUP;
                }
                let (vk, scan) = if s.unicode {
                    (0, s.code)
                } else {
                    // SAFETY: plain table lookup.
                    let scan = unsafe { MapVirtualKeyW(u32::from(s.code), MAPVK_VK_TO_VSC) };
                    (s.code, scan as u16)
                };
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(vk),
                            wScan: scan,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                }
            })
            .collect();
        send_inputs(&inputs)
    }

    fn foreground(&self) -> usize {
        // SAFETY: plain query; the handle is only compared, never dereferenced.
        unsafe { GetForegroundWindow() }.0 as usize
    }

    fn focus(&self) -> usize {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` carries its size; thread 0 is the foreground one.
        let read = unsafe { GetGUIThreadInfo(0, &mut info) };
        match read {
            Ok(()) if !info.hwndFocus.0.is_null() => info.hwndFocus.0 as usize,
            _ => self.foreground(),
        }
    }

    fn round_trip(&self, window: usize, timeout: Duration) -> RoundTrip {
        let window = HWND(window as *mut _);
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: `WM_NULL` carries no pointers, and a stale handle only makes the call fail.
        let answered = unsafe {
            SendMessageTimeoutW(
                window,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                millis,
                None,
            )
        };
        if answered.0 != 0 {
            RoundTrip::Answered
        // SAFETY: a plain query.
        } else if unsafe { IsWindow(Some(window)) }.as_bool() {
            RoundTrip::NoAnswer
        } else {
            RoundTrip::Gone
        }
    }

    fn kind(&self, window: usize) -> WindowKind {
        let mut pid = 0u32;
        // SAFETY: a plain query with a valid out pointer; a window that is gone leaves it 0.
        unsafe { GetWindowThreadProcessId(HWND(window as *mut _), Some(&mut pid)) };
        // Only a process with one of the two names is opened, so that games never are.
        let shell = pid != 0
            && process_name(pid).is_some_and(|name| {
                ["StartMenuExperienceHost.exe", "SearchHost.exe"]
                    .iter()
                    .any(|wanted| name.eq_ignore_ascii_case(wanted))
            });
        let image = shell.then(|| process_path(pid)).flatten();
        match (image, windows_dir()) {
            (Some(image), Some(windows)) => window_kind(&image, &windows),
            _ => WindowKind::Other,
        }
    }

    fn pause(&self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// The active output devices, for the editor; `None` when they cannot be listed. Blocks.
pub fn list_audio_outputs() -> Option<Vec<AudioDevice>> {
    audio::list_outputs()
}

impl WinExecutor {
    fn mic_request(&self, mode: Option<MicMode>) -> Option<bool> {
        let sender = self.mic.get_or_init(|| {
            let (tx, rx) = channel::<MicRequest>();
            // Core Audio runs on its own thread with COM initialized once.
            std::thread::spawn(move || {
                // SAFETY: balanced by the thread ending with the process.
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                for request in rx {
                    let result = if com.is_ok() {
                        mic_apply(request.mode)
                    } else {
                        None
                    };
                    let _ = request.reply.send(result);
                }
            });
            Mutex::new(tx)
        });
        let (reply, answer) = channel();
        sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send(MicRequest { mode, reply })
            .ok()?;
        answer.recv_timeout(MIC_TIMEOUT).ok().flatten()
    }
}

fn device_id(device: &IMMDevice) -> Option<String> {
    // SAFETY: GetId returns a CoTaskMem string that is freed right after copying it.
    unsafe {
        let id = device.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.as_ptr().cast()));
        text
    }
}

/// Default capture endpoints (communications first, then console), deduplicated by id.
fn default_capture_volumes() -> Option<Vec<IAudioEndpointVolume>> {
    // SAFETY: COM calls on a thread where COM is initialized; all interfaces are released on drop.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let mut ids = Vec::new();
        let mut volumes = Vec::new();
        for role in [eCommunications, eConsole] {
            let Ok(device) = enumerator.GetDefaultAudioEndpoint(eCapture, role) else {
                continue;
            };
            let Some(id) = device_id(&device) else {
                continue;
            };
            if ids.contains(&id) {
                continue;
            }
            if let Ok(volume) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                ids.push(id);
                volumes.push(volume);
            }
        }
        (!volumes.is_empty()).then_some(volumes)
    }
}

/// Reads the mute state of the primary endpoint and, when a mode is given, applies it to all.
fn mic_apply(mode: Option<MicMode>) -> Option<bool> {
    let volumes = default_capture_volumes()?;
    // SAFETY: valid interface pointers obtained above.
    unsafe {
        let current = volumes[0].GetMute().ok()?.as_bool();
        let Some(mode) = mode else {
            return Some(current);
        };
        let wanted = mode.target(current);
        let mut all_ok = true;
        for volume in &volumes {
            all_ok &= volume.SetMute(wanted, std::ptr::null()).is_ok();
        }
        all_ok.then_some(wanted)
    }
}
