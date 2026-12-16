use std::{
    ffi::OsString,
    fs,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr,
};
use windows::{
    Win32::{
        Foundation::*,
        Security::{Authorization::ConvertSidToStringSidW, *},
        System::{Com::*, Registry::*, TaskScheduler::*, Threading::*, Variant::VARIANT},
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWMINNOACTIVE},
    },
    core::{BSTR, Error, HSTRING, Interface, Owned, PWSTR, Result, w},
};

const RUN: windows::core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
pub const ARGUMENT: &str = "--komet-startup";
// Keep the executable path out of cmd syntax. The adjacent Shell link handles
// Unicode, spaces and characters such as '%' in the installation directory.
const BACKUP: &str = concat!(
    "@echo off\r\n",
    "rem PixelPerch-Komet sign-in backup. Give the primary startup entry time to run.\r\n",
    "\"%SystemRoot%\\System32\\timeout.exe\" /t 6 /nobreak >nul\r\n",
    "if exist \"%~dp0PixelPerch-Komet.lnk\" start \"\" \"%~dp0PixelPerch-Komet.lnk\"\r\n",
);

fn startup_link() -> Result<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DONT_VERIFY, None)?;
        let path = OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(PathBuf::from(path).join("PixelPerch-Komet.lnk"))
    }
}

fn save_link(path: &Path, exe: &Path, script_icon: Option<&Path>) -> Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        // SetPath expands strings such as %PATH% even in a literal file name.
        let mut item = ptr::null_mut();
        SHParseDisplayName(&HSTRING::from(exe.as_os_str()), None, &mut item, 0, None)?;
        let result = link.SetIDList(item);
        CoTaskMemFree(Some(item.cast()));
        result?;
        if let Some(icon) = script_icon {
            link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
            link.SetShowCmd(SW_SHOWMINNOACTIVE)?;
            link.SetDescription(w!("Komet - Start with Windows"))?;
        } else {
            link.SetArguments(&HSTRING::from(ARGUMENT))?;
        }
        if let Some(parent) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(parent.as_os_str()))?;
        }
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(path.as_os_str()), true)
    }
}

fn read_link(path: &Path) -> Result<(PathBuf, OsString)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?
            .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        let mut target = [0; 32768];
        link.GetPath(&mut target, ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let mut args = [0; 128];
        link.GetArguments(&mut args)?;
        let decode = |value: &[u16]| {
            OsString::from_wide(value.split(|&n| n == 0).next().unwrap_or_default())
        };
        Ok((PathBuf::from(decode(&target)), decode(&args)))
    }
}

fn install_link(path: &Path, exe: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    save_link(path, exe, None)?;
    let (target, args) = read_link(path)?;
    if target != exe || args != ARGUMENT {
        return Err(Error::from_hresult(E_FAIL));
    }
    Ok(())
}

struct Backup {
    startup: PathBuf,
    script: PathBuf,
    target: PathBuf,
}

impl Backup {
    fn new(startup: PathBuf, root: &Path) -> Self {
        let dir = root.join("Startup");
        Self {
            startup,
            script: dir.join("PixelPerch-Komet.cmd"),
            target: dir.join("PixelPerch-Komet.lnk"),
        }
    }

    fn matches(&self, exe: &Path) -> bool {
        read_link(&self.startup).is_ok_and(|(p, args)| p == self.script && args.is_empty())
            && read_link(&self.target).is_ok_and(|(p, args)| p == exe && args == ARGUMENT)
            && fs::read(&self.script).is_ok_and(|bytes| bytes == BACKUP.as_bytes())
    }

    fn install(&self, exe: &Path) -> Result<()> {
        if self.matches(exe) {
            return Ok(());
        }
        install_link(&self.target, exe)?;
        fs::write(&self.script, BACKUP)?;
        if let Some(parent) = self.startup.parent() {
            fs::create_dir_all(parent)?;
        }
        save_link(&self.startup, &self.script, Some(exe))?;
        if !self.matches(exe) {
            return Err(Error::from_hresult(E_FAIL));
        }
        Ok(())
    }

    fn remove(&self) -> Result<()> {
        let target = clear_file(&self.target);
        let script = clear_file(&self.script);
        clear_file(&self.startup).and(target).and(script)
    }
}

fn run_command(exe: &Path) -> Vec<u16> {
    let mut command = OsString::from("\"");
    command.push(exe);
    command.push(format!("\" {ARGUMENT}"));
    command.encode_wide().chain([0]).collect()
}

fn save_run(exe: &Path) -> Result<()> {
    let value = run_command(exe);
    if value.len() > 260 {
        return Err(Error::from_hresult(E_FAIL));
    }
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            w!("PixelPerch-Komet"),
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            (value.len() * 2) as u32,
        )
        .ok()
    }
}

fn current_run() -> Option<Vec<u16>> {
    let mut data = vec![0u16; 32768];
    let mut size = (data.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            w!("PixelPerch-Komet"),
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    data.truncate(size as usize / 2);
    Some(data)
}

fn clear_run() -> Result<()> {
    unsafe {
        match RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("PixelPerch-Komet")) {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
            error => error.ok(),
        }
    }
}

fn token_info<T: Default>(class: TOKEN_INFORMATION_CLASS) -> Result<T> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        let mut data = T::default();
        GetTokenInformation(
            *token,
            class,
            Some(ptr::from_mut(&mut data).cast()),
            size_of::<T>() as u32,
            &mut 0,
        )?;
        Ok(data)
    }
}

pub fn can_elevate() -> bool {
    token_info::<TOKEN_ELEVATION_TYPE>(TokenElevationType)
        .is_ok_and(|elevation| elevation == TokenElevationTypeLimited)
}

fn user_sid() -> Result<String> {
    #[repr(C)]
    struct User {
        token: TOKEN_USER,
        sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        let mut user = User {
            token: TOKEN_USER::default(),
            sid: [0; SECURITY_MAX_SID_SIZE as usize],
        };
        GetTokenInformation(
            *token,
            TokenUser,
            Some(ptr::from_mut(&mut user).cast()),
            size_of::<User>() as u32,
            &mut 0,
        )?;
        let mut sid = PWSTR::null();
        ConvertSidToStringSidW(user.token.User.Sid, &mut sid)?;
        let text = sid.to_string();
        let _ = LocalFree(Some(HLOCAL(sid.0.cast())));
        Ok(text?)
    }
}

struct Tasks {
    service: ITaskService,
    folder: ITaskFolder,
    user: BSTR,
    name: BSTR,
}

fn scheduler() -> Result<ITaskService> {
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let empty = VARIANT::default();
        service.Connect(&empty, &empty, &empty, &empty)?;
        Ok(service)
    }
}

impl Tasks {
    fn connect() -> Result<Self> {
        let sid = user_sid()?;
        unsafe {
            let service = scheduler()?;
            Ok(Self {
                folder: service.GetFolder(&BSTR::from("\\"))?,
                service,
                user: BSTR::from(sid.as_str()),
                name: BSTR::from(format!("PixelPerch-Komet-{sid}").as_str()),
            })
        }
    }

    fn task(&self, name: &BSTR) -> Result<Option<IRegisteredTask>> {
        match unsafe { self.folder.GetTask(name) } {
            Ok(task) => Ok(Some(task)),
            Err(error)
                if [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]
                    .into_iter()
                    .any(|code| error.code() == code.to_hresult()) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn register(&self, exe: &Path) -> Result<()> {
        let definition = task_definition(&self.service, &self.user, exe)?;
        let empty = VARIANT::default();
        unsafe {
            self.folder.RegisterTaskDefinition(
                &self.name,
                &definition,
                TASK_CREATE_OR_UPDATE.0,
                &VARIANT::from(self.user.clone()),
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )?;
        }
        Ok(())
    }

    fn targets(&self, exe: &Path) -> Result<bool> {
        let Some(task) = self.task(&self.name)? else {
            return Ok(false);
        };
        unsafe {
            let action: IExecAction = task.Definition()?.Actions()?.get_Item(1)?.cast()?;
            let mut path = BSTR::new();
            let mut args = BSTR::new();
            action.Path(&mut path)?;
            action.Arguments(&mut args)?;
            Ok(PathBuf::from(OsString::from_wide(&path)) == exe
                && String::from_utf16_lossy(&args) == ARGUMENT)
        }
    }

    fn remove(&self) -> Result<()> {
        if self.task(&self.name)?.is_some() {
            unsafe { self.folder.DeleteTask(&self.name, 0)? };
        }
        Ok(())
    }

    fn enabled(&self) -> bool {
        self.task(&self.name)
            .ok()
            .flatten()
            .is_some_and(|task| unsafe { task.Enabled() }.is_ok_and(|on| on == VARIANT_TRUE))
    }
}

fn task_definition(service: &ITaskService, user: &BSTR, exe: &Path) -> Result<ITaskDefinition> {
    unsafe {
        let task = service.NewTask(0)?;
        let principal = task.Principal()?;
        principal.SetUserId(user)?;
        principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
        principal.SetRunLevel(TASK_RUNLEVEL_HIGHEST)?;
        let trigger = task
            .Triggers()?
            .Create(TASK_TRIGGER_LOGON)?
            .cast::<ILogonTrigger>()?;
        trigger.SetUserId(user)?;
        let settings = task.Settings()?;
        settings.SetStartWhenAvailable(VARIANT_TRUE)?;
        settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
        settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
        settings.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
        let action = task
            .Actions()?
            .Create(TASK_ACTION_EXEC)?
            .cast::<IExecAction>()?;
        let executable: Vec<_> = exe.as_os_str().encode_wide().collect();
        action.SetPath(&BSTR::from_wide(&executable))?;
        action.SetArguments(&BSTR::from(ARGUMENT))?;
        Ok(task)
    }
}

fn clear_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => Ok(other?),
    }
}

pub fn update(change: Option<bool>, admin: bool) -> (bool, bool) {
    // Temporary verification profiles never modify the signed-in account.
    if std::env::var_os("KOMET_DATA").is_some() || std::env::var_os("NEXO_DATA").is_some() {
        return (false, change.is_some());
    }
    let tasks = Tasks::connect();
    let backup = startup_link().map(|path| Backup::new(path, &crate::komet::data::root()));
    let enabled = || {
        current_run().is_some()
            || backup.as_ref().is_ok_and(|b| b.startup.is_file())
            || tasks.as_ref().is_ok_and(Tasks::enabled)
    };
    let on = change.unwrap_or_else(enabled);
    if change.is_none() && !on {
        return (false, false);
    }
    // The normal-permission fallback must leave an elevated logon task intact.
    if change.is_none() && admin && !crate::komet::platform::elevated() {
        return (on, false);
    }

    // Always attempt both paths. A scheduler failure must not prevent setting
    // up the per-user fallback, or removing it when the user switches off.
    let result = (|| -> Result<()> {
        let exe = std::env::current_exe()?;
        let fallback = backup
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|b| if on { b.install(&exe) } else { b.remove() });
        let primary = if !on {
            let run = clear_run();
            let task = match &tasks {
                Ok(tasks) => tasks.remove(),
                Err(error) if admin => Err(error.clone()),
                Err(_) => Ok(()),
            };
            run.and(task)
        } else if admin {
            let tasks = tasks.as_ref().map_err(Clone::clone)?;
            if change.is_some() || !tasks.targets(&exe)? {
                tasks.register(&exe)?;
            }
            clear_run()
        } else {
            if current_run().as_deref() != Some(&run_command(&exe)) {
                save_run(&exe)?;
            }
            if let Ok(tasks) = &tasks {
                tasks.remove()?;
            }
            Ok(())
        };
        primary.and(fallback)
    })();
    if let Err(error) = &result {
        crate::log::debug(&format!("Komet startup registration: {error:?}"));
    }
    let registered = enabled();
    (registered, result.is_err() || registered != on)
}

pub fn remove(root: &Path) {
    let _ = clear_run();
    if let Ok(path) = startup_link() {
        let _ = Backup::new(path, root).remove();
    }
    if let Ok(tasks) = Tasks::connect() {
        let _ = tasks.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_uses_verified_links_and_cleans_up_after_renames() -> Result<()> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let root =
            std::env::temp_dir().join(format!("PixelPerch-Komet backup {}", std::process::id()));
        let backup = Backup::new(root.join("login").join("PixelPerch-Komet.lnk"), &root);
        let result = (|| {
            fs::create_dir_all(&root)?;
            let exe = root.join("PixelPerch-Komet thử %PATH% & a.exe");
            let renamed = root.join("PixelPerch-Komet b.exe");
            fs::write(&exe, [])?;
            backup.install(&exe)?;
            assert!(backup.matches(&exe));
            fs::rename(&exe, &renamed)?;
            backup.install(&renamed)?;
            assert!(backup.matches(&renamed));
            assert!(!backup.matches(&exe));
            fs::write(&backup.script, [])?;
            backup.install(&renamed)?;
            assert!(backup.matches(&renamed));
            backup.remove()?;
            backup.remove()?;
            assert!(!backup.target.exists() && !backup.script.exists() && !backup.startup.exists());
            fs::remove_file(renamed)?;
            fs::remove_dir(root.join("Startup"))?;
            fs::remove_dir(root.join("login"))?;
            fs::remove_dir(&root)?;
            Ok(())
        })();
        unsafe { CoUninitialize() };
        result
    }

    #[test]
    fn startup_link_keeps_the_unicode_target_and_startup_argument() -> Result<()> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let base =
            std::env::temp_dir().join(format!("PixelPerch-Komet kiểm tra {}", std::process::id()));
        let exe = base.with_extension("exe");
        let path = base.with_extension("lnk");
        let result = (|| {
            fs::write(&exe, [])?;
            install_link(&path, &exe)?;
            Ok(())
        })();
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(exe);
        unsafe { CoUninitialize() };
        result
    }

    #[test]
    #[ignore = "requires access to the local Windows Task Scheduler service"]
    fn elevated_task_definition_allows_battery_and_uses_the_interactive_user() -> Result<()> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let result = (|| unsafe {
            let service = scheduler()?;
            let user = BSTR::from(user_sid()?.as_str());
            let exe = std::env::current_exe()?;
            let task = task_definition(&service, &user, &exe)?;
            let mut xml = BSTR::new();
            task.XmlText(&mut xml)?;
            let xml = String::from_utf16_lossy(&xml);
            let user = String::from_utf16_lossy(&user);
            assert_eq!(xml.matches(&format!("<UserId>{user}</UserId>")).count(), 2);
            for expected in [
                "<LogonType>InteractiveToken</LogonType>",
                "<RunLevel>HighestAvailable</RunLevel>",
                "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
                "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
                "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
                "<Arguments>--komet-startup</Arguments>",
            ] {
                assert!(xml.contains(expected), "{expected}\n{xml}");
            }
            Ok(())
        })();
        unsafe { CoUninitialize() };
        result
    }
}
