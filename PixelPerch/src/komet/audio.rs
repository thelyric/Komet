use std::{
    collections::{HashMap, HashSet},
    path::Path,
    ptr,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, S_OK},
        Media::Audio::{Endpoints::IAudioMeterInformation, *},
        Storage::{
            FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
            Packaging::Appx::GetApplicationUserModelId,
        },
        System::{
            Com::*,
            Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    },
    core::{HSTRING, Interface, Owned, PWSTR, Result, w},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppVolume {
    pub id: u64,
    pub name: Option<String>,
    pub aumid: Option<String>,
    pub path: Option<String>,
    pub pid: u32,
    pub system: bool,
    pub level: u32,
    pub muted: bool,
}

struct Group {
    app: AppVolume,
    sessions: Vec<ISimpleAudioVolume>,
    playback: Playback,
}

#[derive(Clone, Copy, Default)]
struct Playback {
    last_sound: Option<Instant>,
}

impl Playback {
    fn observe(&mut self, now: Instant, peak: f32, level: u32, muted: bool) {
        // Ignore the noise floor of nominally silent streams (-80 dBFS).
        if !muted && level > 0 && peak > 0.0001 {
            self.last_sound = Some(now);
        }
    }

    fn visible(&self, now: Instant, level: u32, muted: bool, system: bool) -> bool {
        // Use the current Windows session state so reopening the mixer still
        // gives the user a way to restore sound, even after restarting Komet.
        if system || muted || level == 0 {
            return true;
        }
        // Keep speech pauses from continuously rearranging the controls.
        self.last_sound
            .is_some_and(|time| now.duration_since(time) < Duration::from_millis(700))
    }
}

#[derive(Default)]
struct ProcessApp {
    handle: Option<Owned<HANDLE>>,
    path: Option<String>,
    name: Option<String>,
    aumid: Option<String>,
}

#[derive(Default)]
pub struct Mixer {
    enumerator: Option<IMMDeviceEnumerator>,
    processes: HashMap<u32, ProcessApp>,
    groups: HashMap<String, Group>,
    next_id: u64,
}

impl Mixer {
    pub fn read(&mut self) -> Result<Vec<AppVolume>> {
        let enumerator = match &self.enumerator {
            Some(enumerator) => enumerator,
            None => self.enumerator.insert(unsafe {
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?
            }),
        };
        let devices = unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)? };
        let now = Instant::now();
        let mut groups = HashMap::new();
        let mut pids = HashSet::new();
        for i in 0..unsafe { devices.GetCount()? } {
            let Ok(endpoint) = (unsafe { devices.Item(i) }) else {
                continue;
            };
            let Ok(manager) =
                (unsafe { endpoint.Activate::<IAudioSessionManager2>(CLSCTX_INPROC_SERVER, None) })
            else {
                continue;
            };
            let Ok(sessions) = (unsafe { manager.GetSessionEnumerator() }) else {
                continue;
            };
            let Ok(count) = (unsafe { sessions.GetCount() }) else {
                continue;
            };
            for i in 0..count {
                if let Ok(session) = unsafe { sessions.GetSession(i) }
                    && let Some(pid) = self.add_session(&mut groups, &session, now)
                {
                    pids.insert(pid);
                }
            }
        }
        self.processes.retain(|pid, _| pids.contains(pid));
        self.groups = groups;
        Ok(self
            .groups
            .values()
            .map(|group| group.app.clone())
            .collect())
    }

    fn add_session(
        &mut self,
        groups: &mut HashMap<String, Group>,
        session: &IAudioSessionControl,
        now: Instant,
    ) -> Option<u32> {
        unsafe {
            let state = session.GetState().ok()?;
            if state == AudioSessionStateExpired {
                return None;
            }
            let identity: IAudioSessionControl2 = session.cast().ok()?;
            let control: ISimpleAudioVolume = session.cast().ok()?;
            let level = (control.GetMasterVolume().ok()?.clamp(0.0, 1.0) * 100.0).round() as u32;
            let muted = control.GetMute().ok()?.as_bool();
            let system = identity.IsSystemSoundsSession() == S_OK;
            let active = state == AudioSessionStateActive;
            if !active && !system && !muted && level > 0 {
                return None;
            }
            let pid = identity.GetProcessId().unwrap_or_default();
            let process = self
                .processes
                .entry(pid)
                .or_insert_with(|| process_app(pid));
            // A paused player can keep a live session. Windows may also retain
            // inactive sessions after their process exits.
            if let Some(handle) = &process.handle {
                let mut code = 0;
                if GetExitCodeProcess(**handle, &mut code).is_ok() && code != 259 {
                    self.processes.remove(&pid);
                    return None;
                }
            } else if state != AudioSessionStateActive && !system {
                return None;
            }
            let key = if system {
                "system".to_owned()
            } else if let Some(aumid) = &process.aumid {
                format!("app:{}", aumid.to_lowercase())
            } else if let Some(path) = &process.path {
                format!("exe:{}", path.to_lowercase())
            } else if pid != 0 {
                format!("pid:{pid}")
            } else {
                format!(
                    "session:{}",
                    session_string(identity.GetSessionIdentifier().ok()?)?
                )
            };
            let previous = self.groups.get(&key);
            let mut playback = previous.map(|group| group.playback).unwrap_or_default();
            if !system && !muted && level > 0 {
                let peak = session
                    .cast::<IAudioMeterInformation>()
                    .and_then(|meter| meter.GetPeakValue())
                    .unwrap_or_default();
                playback.observe(now, peak, level, muted);
            }
            if !playback.visible(now, level, muted, system) {
                return Some(pid);
            }
            let group = groups.entry(key).or_insert_with(|| {
                let id = previous.map_or_else(
                    || {
                        self.next_id += 1;
                        self.next_id
                    },
                    |group| group.app.id,
                );
                let title = session
                    .GetDisplayName()
                    .ok()
                    .and_then(|name| session_string(name));
                let name = title
                    .filter(|name| !name.starts_with('@'))
                    .or_else(|| process.name.clone());
                Group {
                    app: AppVolume {
                        id,
                        name,
                        aumid: process.aumid.clone(),
                        path: process.path.clone(),
                        pid,
                        system,
                        level,
                        muted,
                    },
                    sessions: Vec::new(),
                    playback,
                }
            });
            group.playback.last_sound = group.playback.last_sound.max(playback.last_sound);
            group.app.level = group.app.level.max(level);
            group.app.muted &= muted;
            group.sessions.push(control);
            Some(pid)
        }
    }

    pub fn set(&self, id: u64, level: Option<u32>, mute: Option<bool>) {
        if let Some(group) = self.groups.values().find(|group| group.app.id == id) {
            for session in &group.sessions {
                unsafe {
                    if let Some(level) = level {
                        let _ = session.SetMasterVolume(level.min(100) as f32 / 100.0, ptr::null());
                    }
                    if let Some(mute) = mute {
                        let _ = session.SetMute(mute, ptr::null());
                    }
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.groups.clear();
        self.processes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_streams_stay_hidden_and_short_gaps_do_not_flicker() {
        let mut playback = Playback::default();
        let start = Instant::now();
        playback.observe(start, 0.0, 80, false);
        playback.observe(start, 0.00001, 80, false);
        playback.observe(start, 0.5, 0, false);
        playback.observe(start, 0.5, 80, true);
        assert!(!playback.visible(start, 80, false, false));
        playback.observe(start, 0.005, 80, false);
        playback.observe(start, 0.0, 80, false);
        assert!(playback.visible(start + Duration::from_millis(400), 80, false, false));
        assert!(!playback.visible(start + Duration::from_millis(800), 80, false, false));
    }

    #[test]
    fn reopening_keeps_system_sounds_and_controls_for_restoring_audio() {
        let now = Instant::now();
        let playback = Playback::default();
        assert!(playback.visible(now, 50, false, true));
        assert!(playback.visible(now, 50, true, false));
        assert!(playback.visible(now, 0, false, false));
        assert!(!playback.visible(now, 50, false, false));
    }
}

unsafe fn session_string(value: PWSTR) -> Option<String> {
    if value.is_null() {
        return None;
    }
    let text = unsafe { value.to_string().ok() };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    text.filter(|text| !text.trim().is_empty())
}

fn process_app(pid: u32) -> ProcessApp {
    if pid == 0 {
        return ProcessApp::default();
    }
    unsafe {
        let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(process) => Owned::new(process),
            Err(_) => return ProcessApp::default(),
        };
        let path = process_path(*process);
        let name = path.as_deref().and_then(|path| {
            file_description(path).or_else(|| {
                Path::new(path)
                    .file_stem()
                    .map(|name| name.to_string_lossy().into_owned())
            })
        });
        let mut len = 0;
        let aumid =
            if GetApplicationUserModelId(*process, &mut len, None) == ERROR_INSUFFICIENT_BUFFER {
                let mut id = vec![0; len as usize];
                (GetApplicationUserModelId(*process, &mut len, Some(PWSTR(id.as_mut_ptr())))
                    == ERROR_SUCCESS)
                    .then(|| String::from_utf16_lossy(&id[..len.saturating_sub(1) as usize]))
            } else {
                None
            };
        ProcessApp {
            handle: Some(process),
            path,
            name,
            aumid,
        }
    }
}

fn process_path(process: HANDLE) -> Option<String> {
    let mut path = vec![0; 1024];
    let mut len = path.len() as u32;
    unsafe {
        if let Err(error) = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        ) {
            if error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult() {
                return None;
            }
            path.resize(32768, 0);
            len = path.len() as u32;
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut len,
            )
            .ok()?;
        }
    }
    Some(String::from_utf16_lossy(&path[..len as usize]))
}

fn file_description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    unsafe {
        let len = GetFileVersionInfoSizeW(&path, None);
        if len == 0 {
            return None;
        }
        let mut data = vec![0u8; len as usize];
        GetFileVersionInfoW(&path, None, len, data.as_mut_ptr().cast()).ok()?;
        let mut value = ptr::null_mut();
        let mut size = 0;
        let block = data.as_ptr().cast();
        let mut translation = (0x0409, 0x04b0);
        if VerQueryValueW(
            block,
            w!("\\VarFileInfo\\Translation"),
            &mut value,
            &mut size,
        )
        .as_bool()
            && size >= 4
        {
            let entry = value.cast::<u16>();
            translation = (entry.read_unaligned(), entry.add(1).read_unaligned());
        }
        let (language, codepage) = translation;
        let field = HSTRING::from(format!(
            "\\StringFileInfo\\{language:04x}{codepage:04x}\\FileDescription"
        ));
        if !VerQueryValueW(block, &field, &mut value, &mut size).as_bool() || size <= 1 {
            return None;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(
            value.cast::<u16>(),
            size as usize - 1,
        ));
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}
